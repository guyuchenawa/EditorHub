//! Command-pattern deterministic Undo/Redo stack and timeline editing operations.

use thiserror::Error;

use crate::model::{
    AudioTrackMixerState, BezierMaskData, Clip, ClipId, ClipKind, FailedPlaceholderData,
    HslSecondaryParams, MediaClipData, Project, ProxyMediaState, SmartMatteParams, TrackId,
    Vst3PluginSlot,
};
use crate::subtitles::SubtitleCue;
use crate::time::TimeTicks;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CoreError {
    #[error("track not found: {0}")]
    TrackNotFound(TrackId),
    #[error("clip not found: {0}")]
    ClipNotFound(ClipId),
    #[error("track is locked: {0}")]
    TrackLocked(TrackId),
    #[error("invalid clip duration: {0}")]
    InvalidDuration(TimeTicks),
    #[error("invalid split point {split_pts} for clip [{start}, {end})")]
    InvalidSplitPoint {
        split_pts: TimeTicks,
        start: TimeTicks,
        end: TimeTicks,
    },
    #[error("track kind mismatch when moving clip")]
    TrackKindMismatch,
    #[error("clip is not in pending placeholder state: {0}")]
    NotPendingPlaceholder(ClipId),
    #[error("clip cannot be split in its current state: {0}")]
    UnsplittableClip(ClipId),
    #[error("insufficient media handle for clip: {0}")]
    InsufficientMediaHandle(ClipId),
    #[error("adjacent clip not found for clip: {0}")]
    AdjacentClipNotFound(ClipId),
    #[error("trim operation would overlap clip: {clip_id}")]
    TrimOverlap { clip_id: ClipId },
    #[error("invalid trim delta: {0}")]
    InvalidTrimDelta(TimeTicks),
    #[error("clip cannot be trimmed in its current state: {0}")]
    UntrimmableClip(ClipId),
}

pub trait EditCommand: Send + Sync {
    fn description(&self) -> &str;
    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError>;
    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError>;
}

/// Bounded Command-pattern Undo/Redo history stack.
pub struct UndoStack {
    undo_list: Vec<Box<dyn EditCommand>>,
    redo_list: Vec<Box<dyn EditCommand>>,
    max_depth: usize,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self::new(200)
    }
}

impl UndoStack {
    pub fn new(max_depth: usize) -> Self {
        Self {
            undo_list: Vec::new(),
            redo_list: Vec::new(),
            max_depth: max_depth.max(1),
        }
    }

    pub fn execute(
        &mut self,
        project: &mut Project,
        mut cmd: Box<dyn EditCommand>,
    ) -> Result<(), CoreError> {
        cmd.execute(project)?;
        self.redo_list.clear();
        self.undo_list.push(cmd);
        if self.undo_list.len() > self.max_depth {
            self.undo_list.remove(0);
        }
        Ok(())
    }

    pub fn undo(&mut self, project: &mut Project) -> Result<bool, CoreError> {
        let Some(mut cmd) = self.undo_list.pop() else {
            return Ok(false);
        };
        cmd.undo(project)?;
        self.redo_list.push(cmd);
        Ok(true)
    }

    pub fn redo(&mut self, project: &mut Project) -> Result<bool, CoreError> {
        let Some(mut cmd) = self.redo_list.pop() else {
            return Ok(false);
        };
        cmd.execute(project)?;
        self.undo_list.push(cmd);
        Ok(true)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_list.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_list.is_empty()
    }

    pub fn undo_description(&self) -> Option<&str> {
        self.undo_list.last().map(|c| c.description())
    }

    pub fn redo_description(&self) -> Option<&str> {
        self.redo_list.last().map(|c| c.description())
    }

    pub fn len(&self) -> usize {
        self.undo_list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.undo_list.is_empty()
    }
}

/// Inserts a clip (Media, Placeholder, Title, or Adjustment) onto a target track.
pub struct AddClipCommand {
    track_id: TrackId,
    clip: Clip,
    label: String,
}

impl AddClipCommand {
    pub fn new(track_id: TrackId, clip: Clip) -> Self {
        let label = if clip.is_placeholder() {
            format!("Insert AI Placeholder '{}'", clip.name)
        } else {
            format!("Add Clip '{}'", clip.name)
        };
        Self {
            track_id,
            clip,
            label,
        }
    }

    pub fn clip_id(&self) -> ClipId {
        self.clip.id
    }
}

impl EditCommand for AddClipCommand {
    fn description(&self) -> &str {
        &self.label
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if self.clip.duration <= 0 {
            return Err(CoreError::InvalidDuration(self.clip.duration));
        }
        let seq = project.active_sequence_mut();
        let track = seq
            .track_mut(self.track_id)
            .ok_or(CoreError::TrackNotFound(self.track_id))?;
        if track.locked {
            return Err(CoreError::TrackLocked(self.track_id));
        }
        track.clips.push(self.clip.clone());
        track.sort_clips();
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        let track = seq
            .track_mut(self.track_id)
            .ok_or(CoreError::TrackNotFound(self.track_id))?;
        let before = track.clips.len();
        track.clips.retain(|c| c.id != self.clip.id);
        if track.clips.len() == before {
            return Err(CoreError::ClipNotFound(self.clip.id));
        }
        Ok(())
    }
}

/// Removes a clip by ID and stores it for exact Undo restoration.
pub struct DeleteClipCommand {
    clip_id: ClipId,
    removed: Option<(TrackId, Clip)>,
}

impl DeleteClipCommand {
    pub fn new(clip_id: ClipId) -> Self {
        Self {
            clip_id,
            removed: None,
        }
    }
}

impl EditCommand for DeleteClipCommand {
    fn description(&self) -> &str {
        "Delete Clip"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        for track in &mut seq.tracks {
            if let Some(idx) = track.clips.iter().position(|c| c.id == self.clip_id) {
                if track.locked {
                    return Err(CoreError::TrackLocked(track.id));
                }
                let clip = track.clips.remove(idx);
                self.removed = Some((track.id, clip));
                return Ok(());
            }
        }
        Err(CoreError::ClipNotFound(self.clip_id))
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some((track_id, clip)) = self.removed.take() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let seq = project.active_sequence_mut();
        let track = seq
            .track_mut(track_id)
            .ok_or(CoreError::TrackNotFound(track_id))?;
        track.clips.push(clip);
        track.sort_clips();
        Ok(())
    }
}

/// Moves a clip to a new timeline position and optionally a different track of the same kind.
pub struct MoveClipCommand {
    clip_id: ClipId,
    target_track_id: TrackId,
    new_start: TimeTicks,
    prev_track_id: Option<TrackId>,
    prev_start: Option<TimeTicks>,
}

impl MoveClipCommand {
    pub fn new(clip_id: ClipId, target_track_id: TrackId, new_start: TimeTicks) -> Self {
        Self {
            clip_id,
            target_track_id,
            new_start: new_start.max(0),
            prev_track_id: None,
            prev_start: None,
        }
    }
}

impl EditCommand for MoveClipCommand {
    fn description(&self) -> &str {
        "Move Clip"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        let (src_track_id, src_kind) = seq
            .tracks
            .iter()
            .find_map(|t| {
                t.clips
                    .iter()
                    .any(|c| c.id == self.clip_id)
                    .then_some((t.id, t.kind))
            })
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;

        let dst_track = seq
            .track(self.target_track_id)
            .ok_or(CoreError::TrackNotFound(self.target_track_id))?;
        if dst_track.locked {
            return Err(CoreError::TrackLocked(self.target_track_id));
        }
        if dst_track.kind != src_kind {
            return Err(CoreError::TrackKindMismatch);
        }

        let src_track = seq
            .track_mut(src_track_id)
            .ok_or(CoreError::TrackNotFound(src_track_id))?;
        if src_track.locked {
            return Err(CoreError::TrackLocked(src_track_id));
        }

        let idx = src_track
            .clips
            .iter()
            .position(|c| c.id == self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        let mut clip = src_track.clips.remove(idx);

        self.prev_track_id = Some(src_track_id);
        self.prev_start = Some(clip.timeline_start);
        clip.timeline_start = self.new_start;

        let dst_mut = seq
            .track_mut(self.target_track_id)
            .ok_or(CoreError::TrackNotFound(self.target_track_id))?;
        dst_mut.clips.push(clip);
        dst_mut.sort_clips();
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (Some(prev_track_id), Some(prev_start)) = (self.prev_track_id, self.prev_start) else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let seq = project.active_sequence_mut();
        let cur_track = seq
            .track_mut(self.target_track_id)
            .ok_or(CoreError::TrackNotFound(self.target_track_id))?;
        let idx = cur_track
            .clips
            .iter()
            .position(|c| c.id == self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        let mut clip = cur_track.clips.remove(idx);
        clip.timeline_start = prev_start;

        let orig_track = seq
            .track_mut(prev_track_id)
            .ok_or(CoreError::TrackNotFound(prev_track_id))?;
        orig_track.clips.push(clip);
        orig_track.sort_clips();
        Ok(())
    }
}

/// Razor-splits a clip at `split_pts` into left and right halves (advancing `source_in` on Media clips).
pub struct SplitClipCommand {
    clip_id: ClipId,
    split_pts: TimeTicks,
    right_clip_id: Option<ClipId>,
    original_snapshot: Option<(TrackId, Clip)>,
}

impl SplitClipCommand {
    pub fn new(clip_id: ClipId, split_pts: TimeTicks) -> Self {
        Self {
            clip_id,
            split_pts,
            right_clip_id: None,
            original_snapshot: None,
        }
    }

    pub fn right_clip_id(&self) -> Option<ClipId> {
        self.right_clip_id
    }
}

impl EditCommand for SplitClipCommand {
    fn description(&self) -> &str {
        "Split Clip"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        for track in &mut seq.tracks {
            if let Some(idx) = track.clips.iter().position(|c| c.id == self.clip_id) {
                if track.locked {
                    return Err(CoreError::TrackLocked(track.id));
                }
                let orig = track.clips[idx].clone();
                if orig.is_placeholder() {
                    return Err(CoreError::UnsplittableClip(orig.id));
                }
                let start = orig.timeline_start;
                let end = orig.timeline_end();
                if self.split_pts <= start || self.split_pts >= end {
                    return Err(CoreError::InvalidSplitPoint {
                        split_pts: self.split_pts,
                        start,
                        end,
                    });
                }

                let left_dur = self.split_pts - start;
                let right_dur = end - self.split_pts;

                let mut right = orig.clone();
                right.id = self.right_clip_id.unwrap_or_else(uuid::Uuid::new_v4);
                right.timeline_start = self.split_pts;
                right.duration = right_dur;
                match &mut right.kind {
                    ClipKind::Media(media) => media.source_in += left_dur,
                    ClipKind::NestedSequence(nested) => nested.source_in += left_dur,
                    _ => {}
                }

                track.clips[idx].duration = left_dur;
                self.right_clip_id = Some(right.id);
                self.original_snapshot = Some((track.id, orig));
                track.clips.push(right);
                track.sort_clips();
                return Ok(());
            }
        }
        Err(CoreError::ClipNotFound(self.clip_id))
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (Some((track_id, orig)), Some(right_id)) =
            (self.original_snapshot.clone(), self.right_clip_id)
        else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let seq = project.active_sequence_mut();
        let track = seq
            .track_mut(track_id)
            .ok_or(CoreError::TrackNotFound(track_id))?;
        track.clips.retain(|c| c.id != right_id && c.id != orig.id);
        track.clips.push(orig);
        track.sort_clips();
        Ok(())
    }
}

/// Atomically hot-swaps a `PendingPlaceholder` clip into a standard `Media` clip
/// while preserving `ClipId`, track position, and `AiGenerationMetadata` for regeneration.
pub struct SwapPlaceholderToMediaCommand {
    clip_id: ClipId,
    asset_path: String,
    new_duration: Option<TimeTicks>,
    previous_clip: Option<Clip>,
}

impl SwapPlaceholderToMediaCommand {
    pub fn new(
        clip_id: ClipId,
        asset_path: impl Into<String>,
        new_duration: Option<TimeTicks>,
    ) -> Self {
        Self {
            clip_id,
            asset_path: asset_path.into(),
            new_duration,
            previous_clip: None,
        }
    }
}

impl EditCommand for SwapPlaceholderToMediaCommand {
    fn description(&self) -> &str {
        "Hot-Swap AI Placeholder to Media"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        let (_, clip) = seq
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;

        let ai_meta = match &clip.kind {
            ClipKind::PendingPlaceholder(ph) => ph.ai_metadata.clone(),
            _ => return Err(CoreError::NotPendingPlaceholder(self.clip_id)),
        };

        self.previous_clip = Some(clip.clone());
        if let Some(dur) = self.new_duration {
            if dur <= 0 {
                return Err(CoreError::InvalidDuration(dur));
            }
            clip.duration = dur;
        }
        clip.kind = ClipKind::Media(MediaClipData {
            asset_path: self.asset_path.clone(),
            source_in: 0,
            ai_metadata: Some(ai_meta),
            proxy: ProxyMediaState::default(),
        });
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(prev) = self.previous_clip.clone() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let seq = project.active_sequence_mut();
        let (_, clip) = seq
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        *clip = prev;
        Ok(())
    }
}

/// Transitions a `PendingPlaceholder` into a `FailedPlaceholder` while retaining metadata for retry.
pub struct MarkPlaceholderFailedCommand {
    clip_id: ClipId,
    error_message: String,
    previous_clip: Option<Clip>,
}

impl MarkPlaceholderFailedCommand {
    pub fn new(clip_id: ClipId, error_message: impl Into<String>) -> Self {
        Self {
            clip_id,
            error_message: error_message.into(),
            previous_clip: None,
        }
    }
}

impl EditCommand for MarkPlaceholderFailedCommand {
    fn description(&self) -> &str {
        "Mark AI Placeholder Failed"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        let (_, clip) = seq
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;

        let (job_id, ai_metadata) = match &clip.kind {
            ClipKind::PendingPlaceholder(ph) => (ph.job_id, ph.ai_metadata.clone()),
            _ => return Err(CoreError::NotPendingPlaceholder(self.clip_id)),
        };

        self.previous_clip = Some(clip.clone());
        clip.kind = ClipKind::FailedPlaceholder(FailedPlaceholderData {
            job_id,
            error_message: self.error_message.clone(),
            ai_metadata,
        });
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(prev) = self.previous_clip.clone() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let seq = project.active_sequence_mut();
        let (_, clip) = seq
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        *clip = prev;
        Ok(())
    }
}

/// Undoable update of HSL Secondary color qualification & grading on a clip.
pub struct SetHslSecondaryCommand {
    clip_id: ClipId,
    new_params: HslSecondaryParams,
    prev_params: Option<HslSecondaryParams>,
}

impl SetHslSecondaryCommand {
    pub fn new(clip_id: ClipId, new_params: HslSecondaryParams) -> Self {
        Self {
            clip_id,
            new_params,
            prev_params: None,
        }
    }
}

impl EditCommand for SetHslSecondaryCommand {
    fn description(&self) -> &str {
        "Set HSL Secondary"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        self.prev_params = Some(clip.transform.hsl_secondary);
        clip.transform.hsl_secondary = self.new_params;
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(prev) = self.prev_params else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        clip.transform.hsl_secondary = prev;
        Ok(())
    }
}

/// Undoable update of Bezier mask geometry, feathering, invert, and tracking keyframes.
pub struct SetBezierMaskCommand {
    clip_id: ClipId,
    new_mask: BezierMaskData,
    prev_mask: Option<BezierMaskData>,
}

impl SetBezierMaskCommand {
    pub fn new(clip_id: ClipId, new_mask: BezierMaskData) -> Self {
        Self {
            clip_id,
            new_mask,
            prev_mask: None,
        }
    }
}

impl EditCommand for SetBezierMaskCommand {
    fn description(&self) -> &str {
        "Update Bezier Mask"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        self.prev_mask = Some(clip.transform.bezier_mask.clone());
        clip.transform.bezier_mask = self.new_mask.clone();
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(prev) = self.prev_mask.clone() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        clip.transform.bezier_mask = prev;
        Ok(())
    }
}

/// Undoable update of an audio track's mixer strip & DSP settings.
pub struct SetTrackAudioMixerCommand {
    track_id: TrackId,
    new_mixer: AudioTrackMixerState,
    prev_mixer: Option<AudioTrackMixerState>,
}

impl SetTrackAudioMixerCommand {
    pub fn new(track_id: TrackId, new_mixer: AudioTrackMixerState) -> Self {
        Self {
            track_id,
            new_mixer,
            prev_mixer: None,
        }
    }
}

impl EditCommand for SetTrackAudioMixerCommand {
    fn description(&self) -> &str {
        "Adjust Audio Track Mixer"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let track = project
            .active_sequence_mut()
            .track_mut(self.track_id)
            .ok_or(CoreError::TrackNotFound(self.track_id))?;
        self.prev_mixer = Some(track.mixer);
        track.mixer = self.new_mixer;
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(prev) = self.prev_mixer else {
            return Err(CoreError::TrackNotFound(self.track_id));
        };
        let track = project
            .active_sequence_mut()
            .track_mut(self.track_id)
            .ok_or(CoreError::TrackNotFound(self.track_id))?;
        track.mixer = prev;
        Ok(())
    }
}

/// Undoable replacement of active sequence subtitle cues (e.g. from Whisper / VAD transcription).
pub struct ReplaceSubtitlesCommand {
    new_cues: Vec<SubtitleCue>,
    prev_cues: Option<Vec<SubtitleCue>>,
}

impl ReplaceSubtitlesCommand {
    pub fn new(new_cues: Vec<SubtitleCue>) -> Self {
        Self {
            new_cues,
            prev_cues: None,
        }
    }
}

impl EditCommand for ReplaceSubtitlesCommand {
    fn description(&self) -> &str {
        "Update Subtitles"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let sub = &mut project.active_sequence_mut().subtitles;
        self.prev_cues = Some(sub.cues.clone());
        sub.cues = self.new_cues.clone();
        sub.sort_cues();
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev_cues.clone() {
            project.active_sequence_mut().subtitles.cues = prev;
        }
        Ok(())
    }
}

/// Undoable attachment or update of Proxy media state on a Media clip.
pub struct SetProxyMediaCommand {
    clip_id: ClipId,
    new_proxy: ProxyMediaState,
    prev_proxy: Option<ProxyMediaState>,
}

impl SetProxyMediaCommand {
    pub fn new(clip_id: ClipId, new_proxy: ProxyMediaState) -> Self {
        Self {
            clip_id,
            new_proxy,
            prev_proxy: None,
        }
    }
}

impl EditCommand for SetProxyMediaCommand {
    fn description(&self) -> &str {
        "Set Proxy Media"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        let ClipKind::Media(ref mut media) = clip.kind else {
            return Err(CoreError::UntrimmableClip(self.clip_id));
        };
        self.prev_proxy = Some(media.proxy.clone());
        media.proxy = self.new_proxy.clone();
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(prev) = self.prev_proxy.clone() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if let ClipKind::Media(ref mut media) = clip.kind {
            media.proxy = prev;
        }
        Ok(())
    }
}

/// Undoable update of Smart Matting (ONNX / Chroma) parameters on a clip.
pub struct SetSmartMatteCommand {
    clip_id: ClipId,
    new_params: SmartMatteParams,
    prev_params: Option<SmartMatteParams>,
}

impl SetSmartMatteCommand {
    pub fn new(clip_id: ClipId, new_params: SmartMatteParams) -> Self {
        Self {
            clip_id,
            new_params,
            prev_params: None,
        }
    }
}

impl EditCommand for SetSmartMatteCommand {
    fn description(&self) -> &str {
        "Set Smart Matte"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        self.prev_params = Some(clip.transform.smart_matte.clone());
        clip.transform.smart_matte = self.new_params.clone();
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(prev) = self.prev_params.clone() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        clip.transform.smart_matte = prev;
        Ok(())
    }
}

/// Undoable insertion of a VST3 plugin slot on an audio track.
pub struct AddVst3SlotCommand {
    track_id: TrackId,
    slot: Vst3PluginSlot,
}

impl AddVst3SlotCommand {
    pub fn new(track_id: TrackId, slot: Vst3PluginSlot) -> Self {
        Self { track_id, slot }
    }
}

impl EditCommand for AddVst3SlotCommand {
    fn description(&self) -> &str {
        "Insert VST3 Plugin"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let track = project
            .active_sequence_mut()
            .track_mut(self.track_id)
            .ok_or(CoreError::TrackNotFound(self.track_id))?;
        track.vst3_slots.push(self.slot.clone());
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let track = project
            .active_sequence_mut()
            .track_mut(self.track_id)
            .ok_or(CoreError::TrackNotFound(self.track_id))?;
        track.vst3_slots.retain(|s| s.id != self.slot.id);
        Ok(())
    }
}
