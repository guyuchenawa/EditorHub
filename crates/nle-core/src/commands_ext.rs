use std::collections::BTreeMap;

use uuid::Uuid;

use crate::commands::{CoreError, EditCommand};
use crate::fx::{ClipAttributesClipboard, ClipSpeedParams, ClipTransition, EffectInstance};
use crate::model::{
    ClipId, ColorGradeParams, InterpolationMode, Keyframe, KeyframeTrack, Project, Sequence, Track,
    TrackId, TrackKind, Transform2D,
};
use crate::time::TimeTicks;

/// Executes a sequence of `EditCommand`s as a single atomic Undo/Redo step.
/// If any inner command fails, previously executed commands are rolled back in reverse order.
pub struct CompositeCommand {
    pub description: String,
    pub commands: Vec<Box<dyn EditCommand>>,
    executed_count: usize,
}

impl CompositeCommand {
    pub fn new(description: impl Into<String>, commands: Vec<Box<dyn EditCommand>>) -> Self {
        Self {
            description: description.into(),
            commands,
            executed_count: 0,
        }
    }
}

impl EditCommand for CompositeCommand {
    fn description(&self) -> &str {
        &self.description
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        self.executed_count = 0;
        for i in 0..self.commands.len() {
            if let Err(err) = self.commands[i].execute(project) {
                for j in (0..i).rev() {
                    let _ = self.commands[j].undo(project);
                }
                return Err(err);
            }
            self.executed_count = i + 1;
        }
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        for i in (0..self.executed_count).rev() {
            self.commands[i].undo(project)?;
        }
        self.executed_count = 0;
        Ok(())
    }
}

/// Inserts a new track of `kind` at `index` (clamped to `tracks.len()`).
pub struct InsertTrackAtCommand {
    pub index: usize,
    pub name: String,
    pub kind: TrackKind,
    pub created_id: TrackId,
    prev_sequence: Option<Sequence>,
}

impl InsertTrackAtCommand {
    pub fn new(index: usize, name: impl Into<String>, kind: TrackKind) -> Self {
        Self {
            index,
            name: name.into(),
            kind,
            created_id: Uuid::new_v4(),
            prev_sequence: None,
        }
    }
}

impl EditCommand for InsertTrackAtCommand {
    fn description(&self) -> &str {
        "Insert Track"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        if self.prev_sequence.is_none() {
            self.prev_sequence = Some(seq.clone());
        }
        let mut track = Track::new(self.name.clone(), self.kind);
        track.id = self.created_id;
        let idx = self.index.min(seq.tracks.len());
        seq.tracks.insert(idx, track);
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev_sequence.clone() {
            *project.active_sequence_mut() = prev;
        }
        Ok(())
    }
}

/// Batch-adds `count` tracks of `kind`.
pub struct BatchAddTracksCommand {
    pub kind: TrackKind,
    pub count: usize,
    pub base_name: String,
    prev_sequence: Option<Sequence>,
}

impl BatchAddTracksCommand {
    pub fn new(kind: TrackKind, count: usize, base_name: impl Into<String>) -> Self {
        Self {
            kind,
            count: count.clamp(1, 16),
            base_name: base_name.into(),
            prev_sequence: None,
        }
    }
}

impl EditCommand for BatchAddTracksCommand {
    fn description(&self) -> &str {
        "Batch Add Tracks"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        if self.prev_sequence.is_none() {
            self.prev_sequence = Some(seq.clone());
        }
        let existing = seq.tracks.iter().filter(|t| t.kind == self.kind).count();
        for i in 0..self.count {
            seq.tracks.push(Track::new(
                format!("{}{}", self.base_name, existing + i + 1),
                self.kind,
            ));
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

/// Deletes a track (refuses non-empty track unless `force == true`).
pub struct DeleteTrackCommand {
    pub track_id: TrackId,
    pub force: bool,
    prev_sequence: Option<Sequence>,
}

impl DeleteTrackCommand {
    pub fn new(track_id: TrackId, force: bool) -> Self {
        Self {
            track_id,
            force,
            prev_sequence: None,
        }
    }
}

impl EditCommand for DeleteTrackCommand {
    fn description(&self) -> &str {
        "Delete Track"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        if self.prev_sequence.is_none() {
            self.prev_sequence = Some(seq.clone());
        }
        let pos = seq
            .tracks
            .iter()
            .position(|t| t.id == self.track_id)
            .ok_or(CoreError::TrackNotFound(self.track_id))?;
        if seq.tracks[pos].locked && !self.force {
            return Err(CoreError::TrackLocked(self.track_id));
        }
        if !seq.tracks[pos].clips.is_empty() && !self.force {
            return Err(CoreError::TrackLocked(self.track_id));
        }
        seq.tracks.remove(pos);
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev_sequence.clone() {
            *project.active_sequence_mut() = prev;
        }
        Ok(())
    }
}

pub struct RenameTrackCommand {
    pub track_id: TrackId,
    pub new_name: String,
    prev_name: Option<String>,
}

impl RenameTrackCommand {
    pub fn new(track_id: TrackId, new_name: impl Into<String>) -> Self {
        Self {
            track_id,
            new_name: new_name.into(),
            prev_name: None,
        }
    }
}

impl EditCommand for RenameTrackCommand {
    fn description(&self) -> &str {
        "Rename Track"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let t = project
            .active_sequence_mut()
            .track_mut(self.track_id)
            .ok_or(CoreError::TrackNotFound(self.track_id))?;
        if self.prev_name.is_none() {
            self.prev_name = Some(t.name.clone());
        }
        t.name = self.new_name.clone();
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev_name.clone() {
            if let Some(t) = project.active_sequence_mut().track_mut(self.track_id) {
                t.name = prev;
            }
        }
        Ok(())
    }
}

pub struct ReorderTrackCommand {
    pub from_index: usize,
    pub to_index: usize,
    prev_sequence: Option<Sequence>,
}

impl ReorderTrackCommand {
    pub fn new(from_index: usize, to_index: usize) -> Self {
        Self {
            from_index,
            to_index,
            prev_sequence: None,
        }
    }
}

impl EditCommand for ReorderTrackCommand {
    fn description(&self) -> &str {
        "Reorder Track"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        if self.prev_sequence.is_none() {
            self.prev_sequence = Some(seq.clone());
        }
        if self.from_index >= seq.tracks.len() || self.to_index >= seq.tracks.len() {
            return Ok(());
        }
        let item = seq.tracks.remove(self.from_index);
        seq.tracks.insert(self.to_index, item);
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev_sequence.clone() {
            *project.active_sequence_mut() = prev;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct TrackStatePatch {
    pub visible: Option<bool>,
    pub muted: Option<bool>,
    pub solo: Option<bool>,
    pub locked: Option<bool>,
    pub sync_locked: Option<bool>,
    pub patch_target: Option<bool>,
    pub color_tag: Option<[u8; 3]>,
    pub height_px: Option<f32>,
}

pub struct SetTrackStateCommand {
    pub track_id: TrackId,
    pub patch: TrackStatePatch,
    prev_sequence: Option<Sequence>,
}

impl SetTrackStateCommand {
    pub fn new(track_id: TrackId, patch: TrackStatePatch) -> Self {
        Self {
            track_id,
            patch,
            prev_sequence: None,
        }
    }
}

impl EditCommand for SetTrackStateCommand {
    fn description(&self) -> &str {
        "Update Track State"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        if self.prev_sequence.is_none() {
            self.prev_sequence = Some(seq.clone());
        }
        let target_kind = seq
            .tracks
            .iter()
            .find(|t| t.id == self.track_id)
            .map(|t| t.kind)
            .ok_or(CoreError::TrackNotFound(self.track_id))?;

        if self.patch.patch_target == Some(true) {
            for t in &mut seq.tracks {
                if t.kind == target_kind {
                    t.patch_target = t.id == self.track_id;
                }
            }
        }
        let t = seq
            .track_mut(self.track_id)
            .ok_or(CoreError::TrackNotFound(self.track_id))?;
        if let Some(v) = self.patch.visible {
            t.visible = v;
        }
        if let Some(v) = self.patch.muted {
            t.muted = v;
        }
        if let Some(v) = self.patch.solo {
            t.solo = v;
        }
        if let Some(v) = self.patch.locked {
            t.locked = v;
        }
        if let Some(v) = self.patch.sync_locked {
            t.sync_locked = v;
        }
        if let Some(v) = self.patch.color_tag {
            t.color_tag = v;
        }
        if let Some(v) = self.patch.height_px {
            t.height_px = v.clamp(36.0, 180.0);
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

pub struct SetClipTransformFullCommand {
    pub clip_id: ClipId,
    pub next: Transform2D,
    prev: Option<Transform2D>,
}

impl SetClipTransformFullCommand {
    pub fn new(clip_id: ClipId, next: Transform2D) -> Self {
        Self {
            clip_id,
            next,
            prev: None,
        }
    }
}

impl EditCommand for SetClipTransformFullCommand {
    fn description(&self) -> &str {
        "Set Clip Transform"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let clip = project
            .active_sequence_mut()
            .clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if self.prev.is_none() {
            self.prev = Some(clip.transform.clone());
        }
        clip.transform = self.next.clone();
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev.clone() {
            if let Some(clip) = project.active_sequence_mut().clip_mut(self.clip_id) {
                clip.transform = prev;
            }
        }
        Ok(())
    }
}

pub struct SetClipSpeedCommand {
    pub clip_id: ClipId,
    pub speed: ClipSpeedParams,
    prev: Option<ClipSpeedParams>,
}

impl SetClipSpeedCommand {
    pub fn new(clip_id: ClipId, speed: ClipSpeedParams) -> Self {
        Self {
            clip_id,
            speed,
            prev: None,
        }
    }
}

impl EditCommand for SetClipSpeedCommand {
    fn description(&self) -> &str {
        "Set Clip Speed"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let clip = project
            .active_sequence_mut()
            .clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if self.prev.is_none() {
            self.prev = Some(clip.speed);
        }
        let mut s = self.speed;
        s.rate = s.rate.clamp(0.1, 10.0);
        clip.speed = s;
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev {
            if let Some(clip) = project.active_sequence_mut().clip_mut(self.clip_id) {
                clip.speed = prev;
            }
        }
        Ok(())
    }
}

pub struct SetClipColorFullCommand {
    pub clip_id: ClipId,
    pub color: ColorGradeParams,
    prev: Option<ColorGradeParams>,
}

impl SetClipColorFullCommand {
    pub fn new(clip_id: ClipId, color: ColorGradeParams) -> Self {
        Self {
            clip_id,
            color,
            prev: None,
        }
    }
}

impl EditCommand for SetClipColorFullCommand {
    fn description(&self) -> &str {
        "Set Clip Color"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let clip = project
            .active_sequence_mut()
            .clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if self.prev.is_none() {
            self.prev = Some(clip.transform.color_grade.clone());
        }
        clip.transform.color_grade = self.color.clone();
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev.clone() {
            if let Some(clip) = project.active_sequence_mut().clip_mut(self.clip_id) {
                clip.transform.color_grade = prev;
            }
        }
        Ok(())
    }
}

fn keyframe_track_mut<'a>(
    transform: &'a mut Transform2D,
    param_name: &str,
) -> Option<&'a mut KeyframeTrack> {
    match param_name {
        "pos_x" => Some(&mut transform.pos_x_keyframes),
        "pos_y" => Some(&mut transform.pos_y_keyframes),
        "scale_x" => Some(&mut transform.scale_x_keyframes),
        "scale_y" => Some(&mut transform.scale_y_keyframes),
        "rotation_deg" => Some(&mut transform.rotation_keyframes),
        "opacity" => Some(&mut transform.opacity_keyframes),
        "anchor_x" => Some(&mut transform.anchor_x_keyframes),
        "anchor_y" => Some(&mut transform.anchor_y_keyframes),
        "crop_top" => Some(&mut transform.crop_top_keyframes),
        "crop_bottom" => Some(&mut transform.crop_bottom_keyframes),
        "crop_left" => Some(&mut transform.crop_left_keyframes),
        "crop_right" => Some(&mut transform.crop_right_keyframes),
        _ => None,
    }
}

pub struct UpsertClipKeyframeCommand {
    pub clip_id: ClipId,
    pub param_name: String,
    pub time_ticks: TimeTicks,
    pub value: f32,
    pub interpolation: InterpolationMode,
    prev: Option<Transform2D>,
}

impl UpsertClipKeyframeCommand {
    pub fn new(
        clip_id: ClipId,
        param_name: impl Into<String>,
        time_ticks: TimeTicks,
        value: f32,
        interpolation: InterpolationMode,
    ) -> Self {
        Self {
            clip_id,
            param_name: param_name.into(),
            time_ticks,
            value,
            interpolation,
            prev: None,
        }
    }
}

impl EditCommand for UpsertClipKeyframeCommand {
    fn description(&self) -> &str {
        "Upsert Keyframe"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let clip = project
            .active_sequence_mut()
            .clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if self.prev.is_none() {
            self.prev = Some(clip.transform.clone());
        }
        if let Some(kt) = keyframe_track_mut(&mut clip.transform, &self.param_name) {
            kt.keyframes.retain(|k| k.time != self.time_ticks);
            kt.keyframes.push(Keyframe {
                time: self.time_ticks,
                value: self.value,
                interpolation: self.interpolation,
            });
            kt.keyframes.sort_by_key(|k| k.time);
        }
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev.clone() {
            if let Some(clip) = project.active_sequence_mut().clip_mut(self.clip_id) {
                clip.transform = prev;
            }
        }
        Ok(())
    }
}

pub struct RemoveClipKeyframeCommand {
    pub clip_id: ClipId,
    pub param_name: String,
    pub time_ticks: TimeTicks,
    prev: Option<Transform2D>,
}

impl RemoveClipKeyframeCommand {
    pub fn new(clip_id: ClipId, param_name: impl Into<String>, time_ticks: TimeTicks) -> Self {
        Self {
            clip_id,
            param_name: param_name.into(),
            time_ticks,
            prev: None,
        }
    }
}

impl EditCommand for RemoveClipKeyframeCommand {
    fn description(&self) -> &str {
        "Remove Keyframe"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let clip = project
            .active_sequence_mut()
            .clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if self.prev.is_none() {
            self.prev = Some(clip.transform.clone());
        }
        if let Some(kt) = keyframe_track_mut(&mut clip.transform, &self.param_name) {
            kt.keyframes.retain(|k| k.time != self.time_ticks);
        }
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev.clone() {
            if let Some(clip) = project.active_sequence_mut().clip_mut(self.clip_id) {
                clip.transform = prev;
            }
        }
        Ok(())
    }
}

pub struct AddClipEffectCommand {
    pub clip_id: ClipId,
    pub effect: EffectInstance,
    prev: Option<Vec<EffectInstance>>,
}

impl AddClipEffectCommand {
    pub fn new(clip_id: ClipId, effect: EffectInstance) -> Self {
        Self {
            clip_id,
            effect,
            prev: None,
        }
    }
}

impl EditCommand for AddClipEffectCommand {
    fn description(&self) -> &str {
        "Add FX"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let clip = project
            .active_sequence_mut()
            .clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if self.prev.is_none() {
            self.prev = Some(clip.effects.clone());
        }
        clip.effects.push(self.effect.clone());
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev.clone() {
            if let Some(clip) = project.active_sequence_mut().clip_mut(self.clip_id) {
                clip.effects = prev;
            }
        }
        Ok(())
    }
}

pub struct UpdateClipEffectCommand {
    pub clip_id: ClipId,
    pub effect_id: Uuid,
    pub params: BTreeMap<String, f32>,
    prev: Option<Vec<EffectInstance>>,
}

impl UpdateClipEffectCommand {
    pub fn new(clip_id: ClipId, effect_id: Uuid, params: BTreeMap<String, f32>) -> Self {
        Self {
            clip_id,
            effect_id,
            params,
            prev: None,
        }
    }
}

impl EditCommand for UpdateClipEffectCommand {
    fn description(&self) -> &str {
        "Update FX Params"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let clip = project
            .active_sequence_mut()
            .clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if self.prev.is_none() {
            self.prev = Some(clip.effects.clone());
        }
        if let Some(fx) = clip.effects.iter_mut().find(|e| e.id == self.effect_id) {
            fx.params = self.params.clone();
        }
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev.clone() {
            if let Some(clip) = project.active_sequence_mut().clip_mut(self.clip_id) {
                clip.effects = prev;
            }
        }
        Ok(())
    }
}

pub struct RemoveClipEffectCommand {
    pub clip_id: ClipId,
    pub effect_id: Uuid,
    prev: Option<Vec<EffectInstance>>,
}

impl RemoveClipEffectCommand {
    pub fn new(clip_id: ClipId, effect_id: Uuid) -> Self {
        Self {
            clip_id,
            effect_id,
            prev: None,
        }
    }
}

impl EditCommand for RemoveClipEffectCommand {
    fn description(&self) -> &str {
        "Remove FX"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let clip = project
            .active_sequence_mut()
            .clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if self.prev.is_none() {
            self.prev = Some(clip.effects.clone());
        }
        clip.effects.retain(|e| e.id != self.effect_id);
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev.clone() {
            if let Some(clip) = project.active_sequence_mut().clip_mut(self.clip_id) {
                clip.effects = prev;
            }
        }
        Ok(())
    }
}

pub struct ReorderClipEffectCommand {
    pub clip_id: ClipId,
    pub from_index: usize,
    pub to_index: usize,
    prev: Option<Vec<EffectInstance>>,
}

impl ReorderClipEffectCommand {
    pub fn new(clip_id: ClipId, from_index: usize, to_index: usize) -> Self {
        Self {
            clip_id,
            from_index,
            to_index,
            prev: None,
        }
    }
}

impl EditCommand for ReorderClipEffectCommand {
    fn description(&self) -> &str {
        "Reorder FX"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let clip = project
            .active_sequence_mut()
            .clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if self.prev.is_none() {
            self.prev = Some(clip.effects.clone());
        }
        if self.from_index < clip.effects.len() && self.to_index < clip.effects.len() {
            let fx = clip.effects.remove(self.from_index);
            clip.effects.insert(self.to_index, fx);
        }
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev.clone() {
            if let Some(clip) = project.active_sequence_mut().clip_mut(self.clip_id) {
                clip.effects = prev;
            }
        }
        Ok(())
    }
}

pub struct ToggleClipEffectBypassCommand {
    pub clip_id: ClipId,
    pub effect_id: Uuid,
    prev: Option<Vec<EffectInstance>>,
}

impl ToggleClipEffectBypassCommand {
    pub fn new(clip_id: ClipId, effect_id: Uuid) -> Self {
        Self {
            clip_id,
            effect_id,
            prev: None,
        }
    }
}

impl EditCommand for ToggleClipEffectBypassCommand {
    fn description(&self) -> &str {
        "Toggle FX Bypass"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let clip = project
            .active_sequence_mut()
            .clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if self.prev.is_none() {
            self.prev = Some(clip.effects.clone());
        }
        if let Some(fx) = clip.effects.iter_mut().find(|e| e.id == self.effect_id) {
            fx.enabled = !fx.enabled;
        }
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev.clone() {
            if let Some(clip) = project.active_sequence_mut().clip_mut(self.clip_id) {
                clip.effects = prev;
            }
        }
        Ok(())
    }
}

pub struct ResetClipEffectCommand {
    pub clip_id: ClipId,
    pub effect_id: Uuid,
    prev: Option<Vec<EffectInstance>>,
}

impl ResetClipEffectCommand {
    pub fn new(clip_id: ClipId, effect_id: Uuid) -> Self {
        Self {
            clip_id,
            effect_id,
            prev: None,
        }
    }
}

impl EditCommand for ResetClipEffectCommand {
    fn description(&self) -> &str {
        "Reset FX"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let clip = project
            .active_sequence_mut()
            .clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if self.prev.is_none() {
            self.prev = Some(clip.effects.clone());
        }
        if let Some(fx) = clip.effects.iter_mut().find(|e| e.id == self.effect_id) {
            fx.params = fx.kind.default_params();
            fx.param_keyframes.clear();
        }
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev.clone() {
            if let Some(clip) = project.active_sequence_mut().clip_mut(self.clip_id) {
                clip.effects = prev;
            }
        }
        Ok(())
    }
}

pub struct PasteClipAttributesCommand {
    pub clip_id: ClipId,
    pub attrs: ClipAttributesClipboard,
    prev_transform: Option<Transform2D>,
    prev_effects: Option<Vec<EffectInstance>>,
}

impl PasteClipAttributesCommand {
    pub fn new(clip_id: ClipId, attrs: ClipAttributesClipboard) -> Self {
        Self {
            clip_id,
            attrs,
            prev_transform: None,
            prev_effects: None,
        }
    }
}

impl EditCommand for PasteClipAttributesCommand {
    fn description(&self) -> &str {
        "Paste Attributes"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let clip = project
            .active_sequence_mut()
            .clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if self.prev_transform.is_none() {
            self.prev_transform = Some(clip.transform.clone());
            self.prev_effects = Some(clip.effects.clone());
        }
        if let Some(ref t) = self.attrs.transform {
            let prev_cg = clip.transform.color_grade.clone();
            clip.transform = t.clone();
            if self.attrs.color_grade.is_none() {
                clip.transform.color_grade = prev_cg;
            }
        }
        if let Some(ref cg) = self.attrs.color_grade {
            clip.transform.color_grade = cg.clone();
        }
        if let Some(ref fxs) = self.attrs.effects {
            clip.effects = fxs.clone();
        }
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(clip) = project.active_sequence_mut().clip_mut(self.clip_id) {
            if let Some(prev_t) = self.prev_transform.clone() {
                clip.transform = prev_t;
            }
            if let Some(prev_fx) = self.prev_effects.clone() {
                clip.effects = prev_fx;
            }
        }
        Ok(())
    }
}

pub struct SetClipTransitionCommand {
    pub clip_id: ClipId,
    pub is_in: bool,
    pub transition: Option<ClipTransition>,
    prev: Option<Option<ClipTransition>>,
}

impl SetClipTransitionCommand {
    pub fn new(clip_id: ClipId, is_in: bool, transition: Option<ClipTransition>) -> Self {
        Self {
            clip_id,
            is_in,
            transition,
            prev: None,
        }
    }
}

impl EditCommand for SetClipTransitionCommand {
    fn description(&self) -> &str {
        "Set Clip Transition"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let clip = project
            .active_sequence_mut()
            .clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if self.prev.is_none() {
            self.prev = Some(if self.is_in {
                clip.transition_in
            } else {
                clip.transition_out
            });
        }
        let clamped = self.transition.map(|mut tr| {
            tr.duration_ticks = tr.duration_ticks.clamp(30_000, clip.duration / 2);
            tr
        });
        if self.is_in {
            clip.transition_in = clamped;
        } else {
            clip.transition_out = clamped;
        }
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev {
            if let Some(clip) = project.active_sequence_mut().clip_mut(self.clip_id) {
                if self.is_in {
                    clip.transition_in = prev;
                } else {
                    clip.transition_out = prev;
                }
            }
        }
        Ok(())
    }
}
