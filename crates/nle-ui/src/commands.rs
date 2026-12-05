//! Non-blocking channel DTOs isolating `nle-ui` from engine crates.

use std::sync::Arc;

use nle_core::{
    AiGenerationMode, AudioTrackMixerState, BezierMaskData, BlendMode, ClipId, ColorGradeParams,
    HslSecondaryParams, Sequence, SmartMatteParams, TimeTicks, TrackId, TrimEdge,
};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineTool {
    Select,
    Razor,
    RippleTrim,
    RollEdit,
    Slip,
    Slide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiFrameSlot {
    First,
    Last,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AudioMeterView {
    pub peak_l: f32,
    pub peak_r: f32,
    pub rms_l: f32,
    pub rms_r: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelEntryView {
    pub id: String,
    pub name: String,
    pub approx_size_mb: u32,
    pub installed: bool,
    pub download_progress: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vst3EntryView {
    pub name: String,
    pub path: String,
    pub is_builtin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptEffectView {
    pub id: String,
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VramPoolView {
    pub allocated_mb: f32,
    pub budget_mb: f32,
    pub reuse_pct: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ParamKindView {
    Select {
        options: Vec<String>,
        allow_custom: bool,
    },
    Text,
    MultilineText,
    SliderInt {
        min: i64,
        max: i64,
    },
    SliderFloat {
        min: f64,
        max: f64,
    },
    IntOptional,
    Bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParamFieldView {
    pub key: String,
    pub label: String,
    pub kind: ParamKindView,
    pub default: Value,
    pub placeholder: Option<String>,
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PluginSummaryView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub default_base_url: String,
    pub has_api_key: bool,
    pub parameters: Vec<ParamFieldView>,
}

/// Decoded RGBA8 preview frame ready for zero-copy upload to `egui::TextureHandle` (`wgpu`).
#[derive(Debug, Clone)]
pub struct PreviewFrame {
    pub width: u32,
    pub height: u32,
    pub pts_ticks: TimeTicks,
    pub rgba: Arc<Vec<u8>>,
}

/// Immutable state snapshot pushed from `nle-app` into `nle-ui` each frame.
#[derive(Debug, Clone)]
pub struct UiSnapshot {
    pub project_name: String,
    pub sequence: Sequence,
    pub is_playing: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub undo_label: Option<String>,
    pub redo_label: Option<String>,
    pub engine_version: (u32, u32, u32),
    pub ffmpeg_enabled: bool,
    pub cache_hits: u64,
    pub lut_enabled: bool,
    pub lut_intensity: f32,
    pub status_banner: String,
    pub plugins: Vec<PluginSummaryView>,
    pub preview_frame: Option<PreviewFrame>,
    pub active_placeholder_overlay: Option<(f32, String, bool)>,
    pub i2v_first_frame_ready: bool,
    pub i2v_last_frame_ready: bool,
    pub audio_meters: AudioMeterView,
    pub whisper_enabled: bool,
    pub active_subtitle: Option<String>,
    pub audio_waveform_peaks: Vec<f32>,
    pub proxy_playback_enabled: bool,
    pub vram_pool: VramPoolView,
    pub onnx_enabled: bool,
    pub models: Vec<ModelEntryView>,
    pub vst3_plugins: Vec<Vst3EntryView>,
    pub script_effects: Vec<ScriptEffectView>,
    pub active_script_effect: Option<String>,
    pub script_effect_mix: f32,
}

/// Commands emitted by `nle-ui` over a non-blocking `crossbeam_channel::Sender`.
#[derive(Debug, Clone)]
pub enum UiCommand {
    TogglePlayback,
    Seek(TimeTicks),
    Undo,
    Redo,
    AddDemoMediaClip {
        track_id: TrackId,
        start: TimeTicks,
        duration: TimeTicks,
        name: String,
        asset_path: String,
    },
    MoveClip {
        clip_id: ClipId,
        target_track_id: TrackId,
        new_start: TimeTicks,
    },
    SplitClip {
        clip_id: ClipId,
        split_pts: TimeTicks,
    },
    DeleteClip {
        clip_id: ClipId,
    },
    ToggleTrackMute(TrackId),
    ToggleTrackLock(TrackId),
    SetLutPreview {
        enabled: bool,
        intensity: f32,
    },
    SaveProjectJson,
    ExportCurrentFramePpm,
    SavePluginApiKey {
        plugin_id: String,
        api_key: String,
    },
    DeletePluginApiKey {
        plugin_id: String,
    },
    TriggerAiGenerate {
        plugin_id: String,
        target_track_id: TrackId,
        start_pts: TimeTicks,
        base_url_override: Option<String>,
        mode: AiGenerationMode,
        params: Map<String, Value>,
        use_mock: bool,
    },
    RegenerateAiClip {
        clip_id: ClipId,
        use_mock: bool,
    },
    RippleTrim {
        clip_id: ClipId,
        edge: TrimEdge,
        delta: TimeTicks,
        ripple_all_unlocked_tracks: bool,
    },
    RollEdit {
        left_clip_id: ClipId,
        right_clip_id: ClipId,
        delta: TimeTicks,
    },
    SlipClip {
        clip_id: ClipId,
        delta: TimeTicks,
    },
    SlideClip {
        clip_id: ClipId,
        delta: TimeTicks,
    },
    SetClipBlendMode {
        clip_id: ClipId,
        blend_mode: BlendMode,
    },
    SetClipColorGrade {
        clip_id: ClipId,
        color_grade: ColorGradeParams,
    },
    CaptureAiReferenceFrame {
        slot: AiFrameSlot,
    },
    SetClipHslSecondary {
        clip_id: ClipId,
        params: HslSecondaryParams,
    },
    SetClipBezierMask {
        clip_id: ClipId,
        mask: BezierMaskData,
    },
    TrackClipMaskForward {
        clip_id: ClipId,
    },
    SetTrackAudioMixer {
        track_id: TrackId,
        mixer: AudioTrackMixerState,
    },
    AutoTranscribeSubtitles,
    ExportSubtitlesSrt,
    ExportSubtitlesAss,
    ToggleSubtitlesEnabled,
    ToggleProxyPlayback,
    GenerateProxyForClip {
        clip_id: ClipId,
    },
    SetClipSmartMatte {
        clip_id: ClipId,
        params: SmartMatteParams,
    },
    DownloadAiModel {
        model_id: String,
        use_mock: bool,
    },
    DeleteAiModel {
        model_id: String,
    },
    ScanVst3Plugins,
    InsertVst3Slot {
        track_id: TrackId,
        plugin_path: String,
        name: String,
    },
    SetActiveScriptEffect {
        effect_id: Option<String>,
        mix: f32,
    },
}
