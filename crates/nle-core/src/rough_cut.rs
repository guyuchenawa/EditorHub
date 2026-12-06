use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::commands::{CoreError, EditCommand};
use crate::model::{Clip, ClipKind, Project, Sequence, TrackId, TrackKind};
use crate::subtitles::SubtitleCue;
use crate::time::TimeTicks;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BeatSyncInterval {
    #[default]
    Every1Beat,
    Every2Beats,
    Every4Beats,
    DownbeatsOnly,
}

fn merge_ranges(mut ranges: Vec<(TimeTicks, TimeTicks)>) -> Vec<(TimeTicks, TimeTicks)> {
    ranges.retain(|(s, e)| *e > *s);
    if ranges.is_empty() {
        return ranges;
    }
    ranges.sort_by_key(|(s, _)| *s);
    let mut merged = vec![ranges[0]];
    for (s, e) in ranges.into_iter().skip(1) {
        let last = merged.last_mut().unwrap();
        if s <= last.1 {
            last.1 = last.1.max(e);
        } else {
            merged.push((s, e));
        }
    }
    merged
}

fn deleted_before(merged: &[(TimeTicks, TimeTicks)], t: TimeTicks) -> TimeTicks {
    let mut acc = 0;
    for &(s, e) in merged {
        if t >= e {
            acc += e - s;
        } else if t > s {
            acc += t - s;
        }
    }
    acc
}

fn apply_ripple_delete_to_sequence(
    seq: &mut Sequence,
    ranges: &[(TimeTicks, TimeTicks)],
    crossfade_ticks: TimeTicks,
) {
    let merged = merge_ranges(ranges.to_vec());
    if merged.is_empty() {
        return;
    }

    for track in &mut seq.tracks {
        if track.locked {
            continue;
        }
        let mut next_clips: Vec<Clip> = Vec::with_capacity(track.clips.len());
        for clip in &track.clips {
            let c0 = clip.timeline_start;
            let c1 = clip.timeline_end();
            // Collect kept sub-intervals of [c0, c1) after subtracting merged ranges
            let mut cursor = c0;
            let mut pieces: Vec<(TimeTicks, TimeTicks, bool, bool)> = Vec::new();
            for &(r0, r1) in &merged {
                if r1 <= cursor {
                    continue;
                }
                if r0 >= c1 {
                    break;
                }
                if r0 > cursor {
                    pieces.push((cursor, r0.min(c1), cursor > c0, true));
                }
                cursor = cursor.max(r1);
            }
            if cursor < c1 {
                pieces.push((cursor, c1, cursor > c0, false));
            }

            for (idx, (p0, p1, cut_left, cut_right)) in pieces.into_iter().enumerate() {
                let dur = p1 - p0;
                if dur <= 0 {
                    continue;
                }
                let mut part = clip.clone();
                if idx > 0 {
                    part.id = Uuid::new_v4();
                }
                let offset_in_clip = p0 - c0;
                if let ClipKind::Media(ref mut m) = part.kind {
                    m.source_in += offset_in_clip;
                }
                part.timeline_start = p0 - deleted_before(&merged, p0);
                part.duration = dur;
                if cut_left && crossfade_ticks > 0 {
                    part.audio_fade_in_ticks = crossfade_ticks.min(dur / 2);
                }
                if cut_right && crossfade_ticks > 0 {
                    part.audio_fade_out_ticks = crossfade_ticks.min(dur / 2);
                }
                next_clips.push(part);
            }
        }
        track.clips = next_clips;
    }

    // Update subtitle cues consistently
    let mut next_cues: Vec<SubtitleCue> = Vec::with_capacity(seq.subtitles.cues.len());
    for cue in &seq.subtitles.cues {
        let mut cursor = cue.start_ticks;
        let c1 = cue.end_ticks;
        let mut kept: Vec<(TimeTicks, TimeTicks)> = Vec::new();
        for &(r0, r1) in &merged {
            if r1 <= cursor {
                continue;
            }
            if r0 >= c1 {
                break;
            }
            if r0 > cursor {
                kept.push((cursor, r0.min(c1)));
            }
            cursor = cursor.max(r1);
        }
        if cursor < c1 {
            kept.push((cursor, c1));
        }
        if let Some((k0, k1)) = kept.first().copied() {
            let mut c = cue.clone();
            c.start_ticks = k0 - deleted_before(&merged, k0);
            c.end_ticks = k1 - deleted_before(&merged, k1);
            if c.end_ticks > c.start_ticks {
                next_cues.push(c);
            }
        }
    }
    seq.subtitles.cues = next_cues;
    seq.playhead = seq.playhead - deleted_before(&merged, seq.playhead);
}

/// Atomically cuts and ripple-deletes a batch of time ranges across all unlocked tracks
/// with short anti-pop audio crossfades, supporting 1-step Undo/Redo.
pub struct BatchRippleDeleteRangesCommand {
    pub ranges: Vec<(TimeTicks, TimeTicks)>,
    pub crossfade_ticks: TimeTicks,
    prev_sequence: Option<Sequence>,
}

impl BatchRippleDeleteRangesCommand {
    pub fn new(ranges: Vec<(TimeTicks, TimeTicks)>, crossfade_ticks: TimeTicks) -> Self {
        Self {
            ranges,
            crossfade_ticks,
            prev_sequence: None,
        }
    }
}

impl EditCommand for BatchRippleDeleteRangesCommand {
    fn description(&self) -> &str {
        "Batch Ripple Delete Ranges"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        if self.prev_sequence.is_none() {
            self.prev_sequence = Some(seq.clone());
        }
        apply_ripple_delete_to_sequence(seq, &self.ranges, self.crossfade_ticks);
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev_sequence.clone() {
            *project.active_sequence_mut() = prev;
        }
        Ok(())
    }
}

/// Automatically trims and lays out media pool clips onto `target_track_id`
/// aligned to detected musical beat markers.
pub struct AutoBeatSyncAssembleCommand {
    pub target_track_id: TrackId,
    pub beats: Vec<(TimeTicks, bool)>,
    pub interval: BeatSyncInterval,
    /// `(name, asset_path, source_duration_ticks)`
    pub media_pool: Vec<(String, String, TimeTicks)>,
    prev_sequence: Option<Sequence>,
}

impl AutoBeatSyncAssembleCommand {
    pub fn new(
        target_track_id: TrackId,
        beats: Vec<(TimeTicks, bool)>,
        interval: BeatSyncInterval,
        media_pool: Vec<(String, String, TimeTicks)>,
    ) -> Self {
        Self {
            target_track_id,
            beats,
            interval,
            media_pool,
            prev_sequence: None,
        }
    }
}

impl EditCommand for AutoBeatSyncAssembleCommand {
    fn description(&self) -> &str {
        "Auto Beat-Sync Assemble"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        if self.prev_sequence.is_none() {
            self.prev_sequence = Some(seq.clone());
        }
        let track = seq
            .tracks
            .iter_mut()
            .find(|t| t.id == self.target_track_id)
            .ok_or(CoreError::TrackNotFound(self.target_track_id))?;
        if track.locked {
            return Err(CoreError::TrackLocked(self.target_track_id));
        }
        if track.kind != TrackKind::Video {
            return Err(CoreError::TrackKindMismatch);
        }
        if self.media_pool.is_empty() {
            return Ok(());
        }

        let filtered: Vec<TimeTicks> = match self.interval {
            BeatSyncInterval::Every1Beat => self.beats.iter().map(|b| b.0).collect(),
            BeatSyncInterval::Every2Beats => {
                self.beats.iter().step_by(2).map(|b| b.0).collect()
            }
            BeatSyncInterval::Every4Beats => {
                self.beats.iter().step_by(4).map(|b| b.0).collect()
            }
            BeatSyncInterval::DownbeatsOnly => self
                .beats
                .iter()
                .filter(|b| b.1)
                .map(|b| b.0)
                .collect(),
        };

        if filtered.len() < 2 {
            return Ok(());
        }

        track.clips.clear();
        for (idx, win) in filtered.windows(2).enumerate() {
            let t0 = win[0];
            let t1 = win[1];
            let dur = t1 - t0;
            if dur <= 0 {
                continue;
            }
            let (ref name, ref asset_path, _src_dur) = self.media_pool[idx % self.media_pool.len()];
            let clip = Clip::new_media(name.clone(), asset_path.clone(), t0, dur);
            track.clips.push(clip);
        }
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev_sequence.clone() {
            *project.active_sequence_mut() = prev;
        }
        Ok(())
    }
}

/// Deletes selected/filtered subtitle cues, optionally ripple-deleting their time ranges
/// across all unlocked timeline tracks in the same atomic Undo/Redo step.
pub struct DeleteSubtitleCuesCommand {
    pub cue_ids: Vec<Uuid>,
    pub ripple_timeline: bool,
    pub crossfade_ticks: TimeTicks,
    prev_sequence: Option<Sequence>,
}

impl DeleteSubtitleCuesCommand {
    pub fn new(cue_ids: Vec<Uuid>, ripple_timeline: bool, crossfade_ticks: TimeTicks) -> Self {
        Self {
            cue_ids,
            ripple_timeline,
            crossfade_ticks,
            prev_sequence: None,
        }
    }
}

impl EditCommand for DeleteSubtitleCuesCommand {
    fn description(&self) -> &str {
        "Delete Subtitle Cues"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        if self.prev_sequence.is_none() {
            self.prev_sequence = Some(seq.clone());
        }
        let ranges: Vec<(TimeTicks, TimeTicks)> = seq
            .subtitles
            .cues
            .iter()
            .filter(|c| self.cue_ids.contains(&c.id))
            .map(|c| (c.start_ticks, c.end_ticks))
            .collect();
        seq.subtitles.cues.retain(|c| !self.cue_ids.contains(&c.id));
        if self.ripple_timeline && !ranges.is_empty() {
            apply_ripple_delete_to_sequence(seq, &ranges, self.crossfade_ticks);
        }
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev_sequence.clone() {
            *project.active_sequence_mut() = prev;
        }
        Ok(())
    }
}
