use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::commands::{CoreError, EditCommand};
use crate::model::{Clip, ClipKind, NestedSequenceData, Project, Sequence, Track, TrackKind};
use crate::time::TimeTicks;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FrameBlendMode {
    #[default]
    FrameSampling,
    FrameBlending,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeedRampPoint {
    pub norm_t: f32, // 0.0 .. 1.0
    pub speed: f32,  // 0.1 .. 8.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SpeedRampCurve {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub points: Vec<SpeedRampPoint>,
}

impl SpeedRampCurve {
    pub fn evaluate_speed(&self, norm_t: f32) -> f32 {
        if !self.enabled || self.points.is_empty() {
            return 1.0;
        }
        let t = norm_t.clamp(0.0, 1.0);
        if t <= self.points[0].norm_t {
            return self.points[0].speed.clamp(0.1, 8.0);
        }
        for w in self.points.windows(2) {
            if t >= w[0].norm_t && t <= w[1].norm_t {
                let span = (w[1].norm_t - w[0].norm_t).max(1e-5);
                let u = (t - w[0].norm_t) / span;
                return (w[0].speed + (w[1].speed - w[0].speed) * u).clamp(0.1, 8.0);
            }
        }
        self.points.last().map(|p| p.speed.clamp(0.1, 8.0)).unwrap_or(1.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TitleTemplateKind {
    #[default]
    LowerThird,
    Centered,
    CaptionBar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TitleAnimKind {
    #[default]
    None,
    Fade,
    SlideUp,
    Typewriter,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TitleStyleConfig {
    #[serde(default)]
    pub template: TitleTemplateKind,
    #[serde(default)]
    pub animation: TitleAnimKind,
    #[serde(default = "default_box_alpha")]
    pub box_alpha: f32,
    #[serde(default = "default_font_size")]
    pub font_size: f32,
}

fn default_box_alpha() -> f32 {
    0.78
}
fn default_font_size() -> f32 {
    36.0
}

impl Default for TitleStyleConfig {
    fn default() -> Self {
        Self {
            template: TitleTemplateKind::LowerThird,
            animation: TitleAnimKind::Fade,
            box_alpha: 0.78,
            font_size: 36.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StabilizationConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_smooth")]
    pub smoothness: f32,
    #[serde(default = "default_max_zoom")]
    pub max_zoom_pct: f32,
    #[serde(default = "default_one")]
    pub recommended_scale: f32,
}

fn default_smooth() -> f32 {
    0.5
}
fn default_max_zoom() -> f32 {
    12.0
}
fn default_one() -> f32 {
    1.0
}

impl Default for StabilizationConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            smoothness: 0.5,
            max_zoom_pct: 12.0,
            recommended_scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AutoReframePreset {
    #[default]
    Landscape16x9,
    Portrait9x16,
    Square1x1,
    Social4x5,
}

impl AutoReframePreset {
    pub fn aspect_ratio(self) -> f32 {
        match self {
            Self::Landscape16x9 => 16.0 / 9.0,
            Self::Portrait9x16 => 9.0 / 16.0,
            Self::Square1x1 => 1.0,
            Self::Social4x5 => 4.0 / 5.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineMarker {
    pub id: Uuid,
    pub position: TimeTicks,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub color_idx: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SafeGuideConfig {
    #[serde(default)]
    pub show_title_action_safe: bool,
    #[serde(default)]
    pub show_rule_of_thirds: bool,
}

#[derive(Debug)]
pub struct ToggleClipLinkCommand {
    pub clip_id: Uuid,
    prev_group: Option<Uuid>,
    new_group: Option<Uuid>,
}

impl ToggleClipLinkCommand {
    pub fn new(clip_id: Uuid) -> Self {
        Self {
            clip_id,
            prev_group: None,
            new_group: None,
        }
    }
}

impl EditCommand for ToggleClipLinkCommand {
    fn description(&self) -> &str {
        "Toggle Clip Link"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        self.prev_group = clip.link_group_id;
        let next = if clip.link_group_id.is_some() {
            None
        } else {
            Some(Uuid::new_v4())
        };
        clip.link_group_id = next;
        self.new_group = next;
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        clip.link_group_id = self.prev_group;
        Ok(())
    }
}

#[derive(Debug)]
pub struct JlCutTrimCommand {
    pub clip_id: Uuid,
    pub delta_audio_offset: TimeTicks,
    prev_offset: TimeTicks,
}

impl JlCutTrimCommand {
    pub fn new(clip_id: Uuid, delta_audio_offset: TimeTicks) -> Self {
        Self {
            clip_id,
            delta_audio_offset,
            prev_offset: 0,
        }
    }
}

impl EditCommand for JlCutTrimCommand {
    fn description(&self) -> &str {
        "J/L-Cut Audio Offset"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        self.prev_offset = clip.audio_offset_ticks;
        clip.audio_offset_ticks += self.delta_audio_offset;
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        clip.audio_offset_ticks = self.prev_offset;
        Ok(())
    }
}

#[derive(Debug)]
pub struct CreateCompoundClipCommand {
    pub clip_ids: Vec<Uuid>,
    pub name: String,
    created_seq_id: Option<Uuid>,
    created_clip_id: Option<Uuid>,
    removed_clips: Vec<(Uuid, usize, Clip)>,
}

impl CreateCompoundClipCommand {
    pub fn new(clip_ids: Vec<Uuid>, name: impl Into<String>) -> Self {
        Self {
            clip_ids,
            name: name.into(),
            created_seq_id: None,
            created_clip_id: None,
            removed_clips: Vec::new(),
        }
    }
}

impl EditCommand for CreateCompoundClipCommand {
    fn description(&self) -> &str {
        "Create Compound Clip"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if self.clip_ids.is_empty() {
            return Err(CoreError::InvalidDuration(0));
        }
        self.removed_clips.clear();
        let mut min_start = TimeTicks::MAX;
        let mut max_end = 0;
        let mut first_track_id = None;

        {
            let seq = project.active_sequence_mut();
            for track in &mut seq.tracks {
                let mut idx = 0;
                while idx < track.clips.len() {
                    if self.clip_ids.contains(&track.clips[idx].id) {
                        let c = track.clips.remove(idx);
                        min_start = min_start.min(c.timeline_start);
                        max_end = max_end.max(c.timeline_start + c.duration);
                        if first_track_id.is_none() {
                            first_track_id = Some(track.id);
                        }
                        self.removed_clips.push((track.id, idx, c));
                    } else {
                        idx += 1;
                    }
                }
            }
        }

        if self.removed_clips.is_empty() {
            return Err(CoreError::InvalidDuration(0));
        }

        let cur_seq = project.active_sequence();
        let mut sub_seq = Sequence {
            id: Uuid::new_v4(),
            name: self.name.clone(),
            width: cur_seq.width,
            height: cur_seq.height,
            fps: cur_seq.fps,
            playhead: 0,
            tracks: Vec::new(),
            subtitles: Default::default(),
            tempo_map: cur_seq.tempo_map.clone(),
            markers: Vec::new(),
        };
        let mut t = Track::new("Compound V1", TrackKind::Video);
        for (_, _, mut c) in self.removed_clips.iter().cloned() {
            c.timeline_start -= min_start;
            t.clips.push(c);
        }
        sub_seq.tracks.push(t);
        let sub_id = sub_seq.id;
        self.created_seq_id = Some(sub_id);
        project.sequences.push(sub_seq);

        let dur = (max_end - min_start).max(1);
        let mut compound = Clip::new_media(self.name.clone(), "", min_start, dur);
        compound.kind = ClipKind::NestedSequence(NestedSequenceData {
            sequence_id: sub_id,
            source_in: 0,
        });
        let comp_id = compound.id;
        self.created_clip_id = Some(comp_id);

        if let Some(tid) = first_track_id {
            if let Some(tr) = project.active_sequence_mut().tracks.iter_mut().find(|t| t.id == tid) {
                tr.clips.push(compound);
            }
        }
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(cid) = self.created_clip_id {
            for t in &mut project.active_sequence_mut().tracks {
                t.clips.retain(|c| c.id != cid);
            }
        }
        if let Some(sid) = self.created_seq_id {
            project.sequences.retain(|s| s.id != sid);
        }
        for (tid, _, clip) in self.removed_clips.iter().cloned() {
            if let Some(t) = project.active_sequence_mut().tracks.iter_mut().find(|t| t.id == tid) {
                t.clips.push(clip);
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct AddMarkerCommand {
    pub marker: TimelineMarker,
}

impl EditCommand for AddMarkerCommand {
    fn description(&self) -> &str {
        "Add Marker"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        project.active_sequence_mut().markers.push(self.marker.clone());
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let id = self.marker.id;
        project.active_sequence_mut().markers.retain(|m| m.id != id);
        Ok(())
    }
}

#[derive(Debug)]
pub struct DeleteMarkerCommand {
    pub marker_id: Uuid,
    removed: Option<TimelineMarker>,
}

impl DeleteMarkerCommand {
    pub fn new(marker_id: Uuid) -> Self {
        Self {
            marker_id,
            removed: None,
        }
    }
}

impl EditCommand for DeleteMarkerCommand {
    fn description(&self) -> &str {
        "Delete Marker"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let markers = &mut project.active_sequence_mut().markers;
        if let Some(pos) = markers.iter().position(|m| m.id == self.marker_id) {
            self.removed = Some(markers.remove(pos));
            Ok(())
        } else {
            Err(CoreError::ClipNotFound(self.marker_id))
        }
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(m) = self.removed.take() {
            project.active_sequence_mut().markers.push(m);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::UndoStack;

    #[test]
    fn video_pro_compound_link_jl_cut_markers_and_speed_ramp_undo_redo() {
        let mut proj = Project::new("Video Pro Test");
        let c1 = Clip::new_media("Shot A", "a.mp4", 0, 600_000);
        let cid = c1.id;
        proj.active_sequence_mut().tracks[0].clips.push(c1);

        let mut stack = UndoStack::default();
        stack
            .execute(&mut proj, Box::new(ToggleClipLinkCommand::new(cid)))
            .unwrap();
        assert!(proj.active_sequence().find_clip(cid).unwrap().1.link_group_id.is_some());

        stack
            .execute(&mut proj, Box::new(JlCutTrimCommand::new(cid, 120_000)))
            .unwrap();
        assert_eq!(proj.active_sequence().find_clip(cid).unwrap().1.audio_offset_ticks, 120_000);
        stack.undo(&mut proj).unwrap();
        assert_eq!(proj.active_sequence().find_clip(cid).unwrap().1.audio_offset_ticks, 0);

        let m = TimelineMarker {
            id: Uuid::new_v4(),
            position: 300_000,
            label: "Beat".into(),
            color_idx: 0,
        };
        let mid = m.id;
        stack.execute(&mut proj, Box::new(AddMarkerCommand { marker: m })).unwrap();
        assert_eq!(proj.active_sequence().markers.len(), 1);
        stack.execute(&mut proj, Box::new(DeleteMarkerCommand::new(mid))).unwrap();
        assert_eq!(proj.active_sequence().markers.len(), 0);
        stack.undo(&mut proj).unwrap();
        assert_eq!(proj.active_sequence().markers.len(), 1);

        stack
            .execute(&mut proj, Box::new(CreateCompoundClipCommand::new(vec![cid], "Comp")))
            .unwrap();
        assert_eq!(proj.sequences.len(), 2);
        stack.undo(&mut proj).unwrap();
        assert_eq!(proj.sequences.len(), 1);
        assert!(proj.active_sequence().find_clip(cid).is_some());

        let ramp = SpeedRampCurve {
            enabled: true,
            points: vec![
                SpeedRampPoint { norm_t: 0.0, speed: 1.0 },
                SpeedRampPoint { norm_t: 1.0, speed: 3.0 },
            ],
        };
        assert!((ramp.evaluate_speed(0.5) - 2.0).abs() < 1e-4);
    }
}
