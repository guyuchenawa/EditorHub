//! Phase 2 timeline trim commands: Ripple, Roll, Slip, and Slide with deterministic Undo/Redo.

use serde::{Deserialize, Serialize};

use crate::commands::{CoreError, EditCommand};
use crate::model::{Clip, ClipId, ClipKind, Project, TrackId};
use crate::time::TimeTicks;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrimEdge {
    In,
    Out,
}

fn clip_source_in(clip: &Clip) -> Option<TimeTicks> {
    match &clip.kind {
        ClipKind::Media(m) => Some(m.source_in),
        ClipKind::NestedSequence(n) => Some(n.source_in),
        _ => None,
    }
}

fn set_clip_source_in(clip: &mut Clip, source_in: TimeTicks) {
    match &mut clip.kind {
        ClipKind::Media(m) => m.source_in = source_in,
        ClipKind::NestedSequence(n) => n.source_in = source_in,
        _ => {}
    }
}

/// Trims a clip's In or Out edge and ripples all downstream clips on the target track
/// (or across all unlocked tracks when `ripple_all_unlocked_tracks` is `true`).
pub struct RippleTrimCommand {
    clip_id: ClipId,
    edge: TrimEdge,
    delta: TimeTicks,
    ripple_all_unlocked_tracks: bool,
    snapshot: Option<Vec<(TrackId, Vec<Clip>)>>,
}

impl RippleTrimCommand {
    pub fn new(
        clip_id: ClipId,
        edge: TrimEdge,
        delta: TimeTicks,
        ripple_all_unlocked_tracks: bool,
    ) -> Self {
        Self {
            clip_id,
            edge,
            delta,
            ripple_all_unlocked_tracks,
            snapshot: None,
        }
    }
}

impl EditCommand for RippleTrimCommand {
    fn description(&self) -> &str {
        match self.edge {
            TrimEdge::In => "Ripple Trim In",
            TrimEdge::Out => "Ripple Trim Out",
        }
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        let (target_track_idx, clip_idx) = seq
            .tracks
            .iter()
            .enumerate()
            .find_map(|(ti, t)| {
                t.clips
                    .iter()
                    .position(|c| c.id == self.clip_id)
                    .map(|ci| (ti, ci))
            })
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;

        let target_track = &seq.tracks[target_track_idx];
        if target_track.locked {
            return Err(CoreError::TrackLocked(target_track.id));
        }

        let target_clip = &target_track.clips[clip_idx];
        if target_clip.is_placeholder() {
            return Err(CoreError::UntrimmableClip(self.clip_id));
        }

        let old_dur = target_clip.duration;
        let old_end = target_clip.timeline_end();

        let (new_dur, new_source_in, shift) = match self.edge {
            TrimEdge::Out => {
                let new_dur = old_dur
                    .checked_add(self.delta)
                    .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
                if new_dur <= 0 {
                    return Err(CoreError::InvalidDuration(new_dur));
                }
                (new_dur, None, self.delta)
            }
            TrimEdge::In => {
                let new_dur = old_dur
                    .checked_sub(self.delta)
                    .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
                if new_dur <= 0 {
                    return Err(CoreError::InvalidDuration(new_dur));
                }
                let new_source_in = if let Some(cur_in) = clip_source_in(target_clip) {
                    let cand = cur_in
                        .checked_add(self.delta)
                        .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
                    if cand < 0 {
                        return Err(CoreError::InsufficientMediaHandle(self.clip_id));
                    }
                    Some(cand)
                } else {
                    None
                };
                let shift = self
                    .delta
                    .checked_neg()
                    .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
                (new_dur, new_source_in, shift)
            }
        };

        let affected_indices: Vec<usize> = seq
            .tracks
            .iter()
            .enumerate()
            .filter_map(|(ti, t)| {
                if ti == target_track_idx || (self.ripple_all_unlocked_tracks && !t.locked) {
                    Some(ti)
                } else {
                    None
                }
            })
            .collect();

        // Validate all downstream shifts before mutating any track.
        for &ti in &affected_indices {
            let track = &seq.tracks[ti];
            for c in &track.clips {
                if c.id != self.clip_id && c.timeline_start >= old_end {
                    let new_start = c
                        .timeline_start
                        .checked_add(shift)
                        .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
                    if new_start < 0 {
                        return Err(CoreError::InvalidTrimDelta(self.delta));
                    }
                    if shift < 0 {
                        let new_end = new_start
                            .checked_add(c.duration)
                            .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
                        for s in &track.clips {
                            if s.id != self.clip_id
                                && s.timeline_start < old_end
                                && s.timeline_start < new_end
                                && s.timeline_end() > new_start
                            {
                                return Err(CoreError::TrimOverlap { clip_id: c.id });
                            }
                        }
                    }
                }
            }
        }

        // Snapshot affected tracks for exact Undo restoration.
        let mut snap = Vec::with_capacity(affected_indices.len());
        for &ti in &affected_indices {
            snap.push((seq.tracks[ti].id, seq.tracks[ti].clips.clone()));
        }
        self.snapshot = Some(snap);

        // Apply mutations.
        {
            let clip_mut = &mut seq.tracks[target_track_idx].clips[clip_idx];
            clip_mut.duration = new_dur;
            if let Some(src_in) = new_source_in {
                set_clip_source_in(clip_mut, src_in);
            }
        }
        for &ti in &affected_indices {
            let track = &mut seq.tracks[ti];
            for c in &mut track.clips {
                if c.id != self.clip_id && c.timeline_start >= old_end {
                    c.timeline_start += shift;
                }
            }
            track.sort_clips();
        }

        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(snap) = self.snapshot.take() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let seq = project.active_sequence_mut();
        for (track_id, clips) in snap {
            let track = seq
                .track_mut(track_id)
                .ok_or(CoreError::TrackNotFound(track_id))?;
            track.clips = clips;
        }
        Ok(())
    }
}

/// Rolls the edit boundary between two adjacent clips on the same unlocked track.
pub struct RollEditCommand {
    left_clip_id: ClipId,
    right_clip_id: ClipId,
    delta: TimeTicks,
    snapshot: Option<(TrackId, Clip, Clip)>,
}

impl RollEditCommand {
    pub fn new(left_clip_id: ClipId, right_clip_id: ClipId, delta: TimeTicks) -> Self {
        Self {
            left_clip_id,
            right_clip_id,
            delta,
            snapshot: None,
        }
    }
}

impl EditCommand for RollEditCommand {
    fn description(&self) -> &str {
        "Roll Edit"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        let (left_track_idx, left_idx) = seq
            .tracks
            .iter()
            .enumerate()
            .find_map(|(ti, t)| {
                t.clips
                    .iter()
                    .position(|c| c.id == self.left_clip_id)
                    .map(|ci| (ti, ci))
            })
            .ok_or(CoreError::ClipNotFound(self.left_clip_id))?;

        let (right_track_idx, right_idx) = seq
            .tracks
            .iter()
            .enumerate()
            .find_map(|(ti, t)| {
                t.clips
                    .iter()
                    .position(|c| c.id == self.right_clip_id)
                    .map(|ci| (ti, ci))
            })
            .ok_or(CoreError::ClipNotFound(self.right_clip_id))?;

        if left_track_idx != right_track_idx || left_idx == right_idx {
            return Err(CoreError::AdjacentClipNotFound(self.left_clip_id));
        }

        let track = &seq.tracks[left_track_idx];
        if track.locked {
            return Err(CoreError::TrackLocked(track.id));
        }

        let left = &track.clips[left_idx];
        let right = &track.clips[right_idx];

        if left.is_placeholder() {
            return Err(CoreError::UntrimmableClip(left.id));
        }
        if right.is_placeholder() {
            return Err(CoreError::UntrimmableClip(right.id));
        }

        if left.timeline_end() != right.timeline_start {
            return Err(CoreError::AdjacentClipNotFound(self.left_clip_id));
        }

        let new_left_dur = left
            .duration
            .checked_add(self.delta)
            .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
        if new_left_dur <= 0 {
            return Err(CoreError::InvalidDuration(new_left_dur));
        }

        let new_right_start = right
            .timeline_start
            .checked_add(self.delta)
            .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
        if new_right_start < 0 {
            return Err(CoreError::InvalidTrimDelta(self.delta));
        }

        let new_right_dur = right
            .duration
            .checked_sub(self.delta)
            .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
        if new_right_dur <= 0 {
            return Err(CoreError::InvalidDuration(new_right_dur));
        }

        let new_right_source_in = if let Some(cur_in) = clip_source_in(right) {
            let cand = cur_in
                .checked_add(self.delta)
                .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
            if cand < 0 {
                return Err(CoreError::InsufficientMediaHandle(self.right_clip_id));
            }
            Some(cand)
        } else {
            None
        };

        self.snapshot = Some((track.id, left.clone(), right.clone()));

        let track_mut = &mut seq.tracks[left_track_idx];
        track_mut.clips[left_idx].duration = new_left_dur;
        track_mut.clips[right_idx].timeline_start = new_right_start;
        track_mut.clips[right_idx].duration = new_right_dur;
        if let Some(src_in) = new_right_source_in {
            set_clip_source_in(&mut track_mut.clips[right_idx], src_in);
        }
        track_mut.sort_clips();

        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some((track_id, orig_left, orig_right)) = self.snapshot.take() else {
            return Err(CoreError::ClipNotFound(self.left_clip_id));
        };
        let seq = project.active_sequence_mut();
        let track = seq
            .track_mut(track_id)
            .ok_or(CoreError::TrackNotFound(track_id))?;
        let left_slot = track
            .clip_mut(orig_left.id)
            .ok_or(CoreError::ClipNotFound(orig_left.id))?;
        *left_slot = orig_left;
        let right_slot = track
            .clip_mut(orig_right.id)
            .ok_or(CoreError::ClipNotFound(orig_right.id))?;
        *right_slot = orig_right;
        track.sort_clips();
        Ok(())
    }
}

/// Slips the media `source_in` offset of a `Media` or `NestedSequence` clip without changing its timeline bounds.
pub struct SlipEditCommand {
    clip_id: ClipId,
    delta: TimeTicks,
    prev_source_in: Option<TimeTicks>,
}

impl SlipEditCommand {
    pub fn new(clip_id: ClipId, delta: TimeTicks) -> Self {
        Self {
            clip_id,
            delta,
            prev_source_in: None,
        }
    }
}

impl EditCommand for SlipEditCommand {
    fn description(&self) -> &str {
        "Slip Edit"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        for track in &mut seq.tracks {
            if let Some(clip) = track.clips.iter_mut().find(|c| c.id == self.clip_id) {
                if track.locked {
                    return Err(CoreError::TrackLocked(track.id));
                }
                let Some(old_in) = clip_source_in(clip) else {
                    return Err(CoreError::UntrimmableClip(self.clip_id));
                };
                let new_in = old_in
                    .checked_add(self.delta)
                    .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
                if new_in < 0 {
                    return Err(CoreError::InsufficientMediaHandle(self.clip_id));
                }
                self.prev_source_in = Some(old_in);
                set_clip_source_in(clip, new_in);
                return Ok(());
            }
        }
        Err(CoreError::ClipNotFound(self.clip_id))
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(prev_in) = self.prev_source_in.take() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let seq = project.active_sequence_mut();
        let (_, clip) = seq
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        set_clip_source_in(clip, prev_in);
        Ok(())
    }
}

/// Slides a clip along its unlocked track while adjusting the adjacent previous and next clips
/// to keep the combined 3-clip span invariant.
pub struct SlideEditCommand {
    clip_id: ClipId,
    delta: TimeTicks,
    snapshot: Option<(TrackId, Clip, Clip, Clip)>,
}

impl SlideEditCommand {
    pub fn new(clip_id: ClipId, delta: TimeTicks) -> Self {
        Self {
            clip_id,
            delta,
            snapshot: None,
        }
    }
}

impl EditCommand for SlideEditCommand {
    fn description(&self) -> &str {
        "Slide Edit"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        let (track_idx, clip_idx) = seq
            .tracks
            .iter()
            .enumerate()
            .find_map(|(ti, t)| {
                t.clips
                    .iter()
                    .position(|c| c.id == self.clip_id)
                    .map(|ci| (ti, ci))
            })
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;

        let track = &seq.tracks[track_idx];
        if track.locked {
            return Err(CoreError::TrackLocked(track.id));
        }

        let clip = &track.clips[clip_idx];
        if clip.is_placeholder() {
            return Err(CoreError::UntrimmableClip(self.clip_id));
        }

        let prev_idx = track
            .clips
            .iter()
            .position(|c| c.id != clip.id && c.timeline_end() == clip.timeline_start)
            .ok_or(CoreError::AdjacentClipNotFound(self.clip_id))?;

        let next_idx = track
            .clips
            .iter()
            .position(|c| c.id != clip.id && clip.timeline_end() == c.timeline_start)
            .ok_or(CoreError::AdjacentClipNotFound(self.clip_id))?;

        if prev_idx == next_idx {
            return Err(CoreError::AdjacentClipNotFound(self.clip_id));
        }

        let prev = &track.clips[prev_idx];
        let next = &track.clips[next_idx];

        if prev.is_placeholder() {
            return Err(CoreError::UntrimmableClip(prev.id));
        }
        if next.is_placeholder() {
            return Err(CoreError::UntrimmableClip(next.id));
        }

        let new_clip_start = clip
            .timeline_start
            .checked_add(self.delta)
            .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
        if new_clip_start < 0 {
            return Err(CoreError::InvalidTrimDelta(self.delta));
        }

        let new_prev_dur = prev
            .duration
            .checked_add(self.delta)
            .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
        if new_prev_dur <= 0 {
            return Err(CoreError::InvalidDuration(new_prev_dur));
        }

        let new_next_start = next
            .timeline_start
            .checked_add(self.delta)
            .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
        if new_next_start < 0 {
            return Err(CoreError::InvalidTrimDelta(self.delta));
        }

        let new_next_dur = next
            .duration
            .checked_sub(self.delta)
            .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
        if new_next_dur <= 0 {
            return Err(CoreError::InvalidDuration(new_next_dur));
        }

        let new_next_source_in = if let Some(cur_in) = clip_source_in(next) {
            let cand = cur_in
                .checked_add(self.delta)
                .ok_or(CoreError::InvalidTrimDelta(self.delta))?;
            if cand < 0 {
                return Err(CoreError::InsufficientMediaHandle(next.id));
            }
            Some(cand)
        } else {
            None
        };

        self.snapshot = Some((track.id, prev.clone(), clip.clone(), next.clone()));

        let track_mut = &mut seq.tracks[track_idx];
        track_mut.clips[prev_idx].duration = new_prev_dur;
        track_mut.clips[clip_idx].timeline_start = new_clip_start;
        track_mut.clips[next_idx].timeline_start = new_next_start;
        track_mut.clips[next_idx].duration = new_next_dur;
        if let Some(src_in) = new_next_source_in {
            set_clip_source_in(&mut track_mut.clips[next_idx], src_in);
        }
        track_mut.sort_clips();

        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some((track_id, orig_prev, orig_clip, orig_next)) = self.snapshot.take() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let seq = project.active_sequence_mut();
        let track = seq
            .track_mut(track_id)
            .ok_or(CoreError::TrackNotFound(track_id))?;
        let prev_slot = track
            .clip_mut(orig_prev.id)
            .ok_or(CoreError::ClipNotFound(orig_prev.id))?;
        *prev_slot = orig_prev;
        let clip_slot = track
            .clip_mut(orig_clip.id)
            .ok_or(CoreError::ClipNotFound(orig_clip.id))?;
        *clip_slot = orig_clip;
        let next_slot = track
            .clip_mut(orig_next.id)
            .ok_or(CoreError::ClipNotFound(orig_next.id))?;
        *next_slot = orig_next;
        track.sort_clips();
        Ok(())
    }
}
