//! Core NLE domain structures: Project, Sequence, Track, Clip, AI Placeholders, Keyframes.
//!
//! Security guarantee: No API keys or credentials ever exist in these structs or `.proj` JSON.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::midi::{MidiClipData, TempoMap};
use crate::subtitles::SubtitleTrack;
use crate::time::{FrameRate, TimeTicks, TICKS_PER_SECOND};

pub type ProjectId = Uuid;
pub type SequenceId = Uuid;
pub type TrackId = Uuid;
pub type ClipId = Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WorkspaceMode {
    #[default]
    Video,
    Audio,
    Picture,
    Encoder,
}

impl WorkspaceMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Picture => "Picture",
            Self::Encoder => "Encoder",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileDropRoute {
    Workspace(WorkspaceMode),
    Project,
}

/// Pure file-extension router for Home Hub smart drag-and-drop & file opening.
pub fn route_file_extension(ext: &str) -> Option<FileDropRoute> {
    match ext.trim().trim_start_matches('.').to_ascii_lowercase().as_str() {
        "mp4" | "mov" | "mkv" | "webm" | "xml" | "prproj" | "edl" => {
            Some(FileDropRoute::Workspace(WorkspaceMode::Video))
        }
        "wav" | "mp3" | "flac" | "mid" | "midi" | "sesx" => {
            Some(FileDropRoute::Workspace(WorkspaceMode::Audio))
        }
        "png" | "jpg" | "jpeg" | "webp" | "psd" => {
            Some(FileDropRoute::Workspace(WorkspaceMode::Picture))
        }
        "epr" => Some(FileDropRoute::Workspace(WorkspaceMode::Encoder)),
        "proj" => Some(FileDropRoute::Project),
        _ => None,
    }
}

/// Persisted entry in the user's lightweight Recent Projects JSON file (strictly NO API keys).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProjectEntry {
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub workspace: WorkspaceMode,
    #[serde(default)]
    pub modified_label: String,
}

/// Pure-Rust Recent Projects container with deduplicating MRU ordering and JSON serialization.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProjectsList {
    #[serde(default)]
    pub entries: Vec<RecentProjectEntry>,
}

impl RecentProjectsList {
    pub const MAX_ENTRIES: usize = 12;

    pub fn upsert(&mut self, entry: RecentProjectEntry) {
        self.entries
            .retain(|e| !e.path.eq_ignore_ascii_case(&entry.path));
        self.entries.insert(0, entry);
        if self.entries.len() > Self::MAX_ENTRIES {
            self.entries.truncate(Self::MAX_ENTRIES);
        }
    }

    pub fn remove_path(&mut self, path: &str) {
        self.entries.retain(|e| !e.path.eq_ignore_ascii_case(path));
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackKind {
    Video,
    Adjustment,
    Audio,
    Midi,
    Subtitle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiGenerationMode {
    TextToVideo,
    ImageToVideo,
    FirstLastFrame,
}

/// Persisted metadata for AI-generated clips enabling one-click regeneration.
/// Strictly contains NO secrets or API keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiGenerationMetadata {
    pub plugin_id: String,
    pub model: String,
    pub prompt: String,
    pub params: serde_json::Value,
    pub seed: Option<u64>,
    pub mode: AiGenerationMode,
    pub reference_frames: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ProxyResolution {
    Half,
    #[default]
    Quarter,
    Eighth,
}

impl ProxyResolution {
    pub fn scale_divisor(self) -> u32 {
        match self {
            Self::Half => 2,
            Self::Quarter => 4,
            Self::Eighth => 8,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyMediaState {
    pub enabled: bool,
    pub resolution: ProxyResolution,
    pub proxy_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaClipData {
    pub asset_path: String,
    /// In-point offset within the source media file (in ticks).
    pub source_in: TimeTicks,
    /// Preserved AI generation metadata when created via an AI video plugin.
    pub ai_metadata: Option<AiGenerationMetadata>,
    /// Optional low-resolution proxy media for 4K/8K real-time timeline editing.
    #[serde(default)]
    pub proxy: ProxyMediaState,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaceholderClipData {
    pub job_id: Uuid,
    /// Progress in `[0.0, 1.0]`.
    pub progress: f32,
    pub status_message: String,
    pub ai_metadata: AiGenerationMetadata,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FailedPlaceholderData {
    pub job_id: Uuid,
    pub error_message: String,
    pub ai_metadata: AiGenerationMetadata,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TitleClipData {
    pub text: String,
    pub font_size: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdjustmentClipData {
    pub lut_path: Option<String>,
    pub lut_intensity: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Add,
    SoftLight,
    HardLight,
    Darken,
    Lighten,
    Difference,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorGradeParams {
    pub lift: [f32; 3],
    pub gamma: [f32; 3],
    pub gain: [f32; 3],
    pub saturation: f32,
    pub temperature: f32,
    #[serde(default)]
    pub exposure: f32,
    #[serde(default)]
    pub contrast: f32,
    #[serde(default)]
    pub highlights: f32,
    #[serde(default)]
    pub shadows: f32,
    #[serde(default)]
    pub tint: f32,
    #[serde(default)]
    pub sharpen: f32,
    #[serde(default)]
    pub lut_path: Option<String>,
    #[serde(default)]
    pub lut_intensity: f32,
}

impl Default for ColorGradeParams {
    fn default() -> Self {
        Self {
            lift: [0.0, 0.0, 0.0],
            gamma: [1.0, 1.0, 1.0],
            gain: [1.0, 1.0, 1.0],
            saturation: 1.0,
            temperature: 0.0,
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            tint: 0.0,
            sharpen: 0.0,
            lut_path: None,
            lut_intensity: 1.0,
        }
    }
}

/// HSL Secondary color qualification & selective adjustment parameters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HslSecondaryParams {
    pub enabled: bool,
    pub hue_center_deg: f32,
    pub hue_width_deg: f32,
    pub sat_min: f32,
    pub sat_max: f32,
    pub lum_min: f32,
    pub lum_max: f32,
    pub softness: f32,
    pub hue_shift_deg: f32,
    pub sat_scale: f32,
    pub lum_offset: f32,
    pub show_mask: bool,
}

impl Default for HslSecondaryParams {
    fn default() -> Self {
        Self {
            enabled: false,
            hue_center_deg: 20.0,
            hue_width_deg: 30.0,
            sat_min: 0.15,
            sat_max: 1.0,
            lum_min: 0.1,
            lum_max: 0.9,
            softness: 0.15,
            hue_shift_deg: 0.0,
            sat_scale: 1.0,
            lum_offset: 0.0,
            show_mask: false,
        }
    }
}

/// Normalized cubic Bezier control vertex for masks.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BezierMaskVertex {
    pub anchor: [f32; 2],
    pub handle_in: [f32; 2],
    pub handle_out: [f32; 2],
}

/// Keyframed Bezier mask with feathering, invert, and planar tracking offsets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BezierMaskData {
    pub enabled: bool,
    pub vertices: Vec<BezierMaskVertex>,
    pub feather_px: f32,
    pub invert: bool,
    #[serde(default)]
    pub offset_x_keyframes: KeyframeTrack,
    #[serde(default)]
    pub offset_y_keyframes: KeyframeTrack,
}

impl Default for BezierMaskData {
    fn default() -> Self {
        Self {
            enabled: false,
            vertices: Self::default_ellipse_vertices(),
            feather_px: 4.0,
            invert: false,
            offset_x_keyframes: KeyframeTrack::default(),
            offset_y_keyframes: KeyframeTrack::default(),
        }
    }
}

impl BezierMaskData {
    /// Generates a centered 4-point cubic Bezier oval mask spanning `[0.25, 0.75]`.
    pub fn default_ellipse_vertices() -> Vec<BezierMaskVertex> {
        let k = 0.25 * 0.552_284_8_f32;
        vec![
            BezierMaskVertex {
                anchor: [0.5, 0.25],
                handle_in: [0.5 - k, 0.25],
                handle_out: [0.5 + k, 0.25],
            },
            BezierMaskVertex {
                anchor: [0.75, 0.5],
                handle_in: [0.75, 0.5 - k],
                handle_out: [0.75, 0.5 + k],
            },
            BezierMaskVertex {
                anchor: [0.5, 0.75],
                handle_in: [0.5 + k, 0.75],
                handle_out: [0.5 - k, 0.75],
            },
            BezierMaskVertex {
                anchor: [0.25, 0.5],
                handle_in: [0.25, 0.5 + k],
                handle_out: [0.25, 0.5 - k],
            },
        ]
    }

    pub fn evaluated_vertices(&self, local_pts: TimeTicks) -> Vec<BezierMaskVertex> {
        let dx = self.offset_x_keyframes.evaluate(local_pts, 0.0);
        let dy = self.offset_y_keyframes.evaluate(local_pts, 0.0);
        self.vertices
            .iter()
            .map(|v| BezierMaskVertex {
                anchor: [v.anchor[0] + dx, v.anchor[1] + dy],
                handle_in: [v.handle_in[0] + dx, v.handle_in[1] + dy],
                handle_out: [v.handle_out[0] + dx, v.handle_out[1] + dy],
            })
            .collect()
    }
}

/// ONNX / Chroma Smart Matting background-removal parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartMatteParams {
    pub enabled: bool,
    pub model_id: Option<String>,
    pub key_color: [u8; 3],
    pub threshold: f32,
    pub softness: f32,
    pub invert: bool,
}

impl Default for SmartMatteParams {
    fn default() -> Self {
        Self {
            enabled: false,
            model_id: Some("modnet-matting-fp16.onnx".to_string()),
            key_color: [24, 196, 40],
            threshold: 0.25,
            softness: 0.12,
            invert: false,
        }
    }
}

/// Persisted VST3 audio plugin insert slot on an audio track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vst3PluginSlot {
    pub id: Uuid,
    pub plugin_path: String,
    pub name: String,
    pub bypassed: bool,
    pub params: Vec<f32>,
}

impl Vst3PluginSlot {
    pub fn new(plugin_path: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            plugin_path: plugin_path.into(),
            name: name.into(),
            bypassed: false,
            params: vec![0.5, 0.8],
        }
    }
}

/// Per-track audio mixer strip & built-in DSP chain settings (EQ, Compressor, Denoiser).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AudioTrackMixerState {
    pub gain_db: f32,
    pub pan: f32,
    pub solo: bool,
    pub eq_low_db: f32,
    pub eq_mid_db: f32,
    pub eq_high_db: f32,
    pub comp_threshold_db: f32,
    pub comp_ratio: f32,
    pub denoise_floor_db: f32,
    pub denoise_strength: f32,
}

impl Default for AudioTrackMixerState {
    fn default() -> Self {
        Self {
            gain_db: 0.0,
            pan: 0.0,
            solo: false,
            eq_low_db: 0.0,
            eq_mid_db: 0.0,
            eq_high_db: 0.0,
            comp_threshold_db: -18.0,
            comp_ratio: 1.0,
            denoise_floor_db: -48.0,
            denoise_strength: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NestedSequenceData {
    pub sequence_id: SequenceId,
    pub source_in: TimeTicks,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ClipKind {
    Media(MediaClipData),
    PendingPlaceholder(PlaceholderClipData),
    FailedPlaceholder(FailedPlaceholderData),
    Title(TitleClipData),
    Adjustment(AdjustmentClipData),
    NestedSequence(NestedSequenceData),
    Midi(MidiClipData),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum InterpolationMode {
    Linear,
    Hold,
    Bezier {
        in_tangent: (f32, f32),
        out_tangent: (f32, f32),
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    pub time: TimeTicks,
    pub value: f32,
    pub interpolation: InterpolationMode,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyframeTrack {
    pub keyframes: Vec<Keyframe>,
}

impl KeyframeTrack {
    pub fn insert(&mut self, kf: Keyframe) {
        if let Some(existing) = self.keyframes.iter_mut().find(|k| k.time == kf.time) {
            *existing = kf;
        } else {
            self.keyframes.push(kf);
            self.keyframes.sort_by_key(|k| k.time);
        }
    }

    pub fn evaluate(&self, time: TimeTicks, default_value: f32) -> f32 {
        if self.keyframes.is_empty() {
            return default_value;
        }
        if time <= self.keyframes[0].time {
            return self.keyframes[0].value;
        }
        let last = self.keyframes.len() - 1;
        if time >= self.keyframes[last].time {
            return self.keyframes[last].value;
        }

        for pair in self.keyframes.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if time >= a.time && time <= b.time {
                let span = (b.time - a.time).max(1) as f32;
                let t = ((time - a.time) as f32 / span).clamp(0.0, 1.0);
                return match a.interpolation {
                    InterpolationMode::Hold => a.value,
                    InterpolationMode::Linear => a.value + (b.value - a.value) * t,
                    InterpolationMode::Bezier { out_tangent, .. } => {
                        let in_tan = match b.interpolation {
                            InterpolationMode::Bezier { in_tangent, .. } => in_tangent,
                            _ => (0.67, 1.0),
                        };
                        let eased = eval_cubic_bezier(
                            t,
                            out_tangent.0.clamp(0.0, 1.0),
                            out_tangent.1,
                            in_tan.0.clamp(0.0, 1.0),
                            in_tan.1,
                        );
                        a.value + (b.value - a.value) * eased
                    }
                };
            }
        }
        default_value
    }
}

/// Evaluates a cubic Bezier easing curve with P0=(0,0), P1=(x1,y1), P2=(x2,y2), P3=(1,1)
/// by solving X(u) = t via safeguarded Newton-Raphson with bisection fallback, then returning Y(u).
fn eval_cubic_bezier(t: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }

    let x1 = x1.clamp(0.0, 1.0);
    let x2 = x2.clamp(0.0, 1.0);

    let cx = 3.0 * x1;
    let bx = 3.0 * (x2 - x1) - cx;
    let ax = 1.0 - cx - bx;

    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    let mut u = t;

    for _ in 0..24 {
        let x = ((ax * u + bx) * u + cx) * u;
        let err = x - t;
        if err.abs() < 1e-6 {
            break;
        }
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        let dx = (3.0 * ax * u + 2.0 * bx) * u + cx;
        let next_u = if dx.abs() > 1e-6 {
            u - err / dx
        } else {
            0.5 * (lo + hi)
        };
        if next_u > lo && next_u < hi {
            u = next_u;
        } else {
            u = 0.5 * (lo + hi);
        }
    }

    let inv = 1.0 - u;
    3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transform2D {
    pub pos_x: f32,
    pub pos_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation_deg: f32,
    pub opacity: f32,
    pub opacity_keyframes: KeyframeTrack,
    #[serde(default)]
    pub pos_x_keyframes: KeyframeTrack,
    #[serde(default)]
    pub pos_y_keyframes: KeyframeTrack,
    #[serde(default)]
    pub scale_x_keyframes: KeyframeTrack,
    #[serde(default)]
    pub scale_y_keyframes: KeyframeTrack,
    #[serde(default)]
    pub rotation_keyframes: KeyframeTrack,
    #[serde(default)]
    pub blend_mode: BlendMode,
    #[serde(default)]
    pub color_grade: ColorGradeParams,
    #[serde(default)]
    pub hsl_secondary: HslSecondaryParams,
    #[serde(default)]
    pub bezier_mask: BezierMaskData,
    #[serde(default)]
    pub smart_matte: SmartMatteParams,
    #[serde(default)]
    pub anchor_x: f32,
    #[serde(default)]
    pub anchor_y: f32,
    #[serde(default)]
    pub scale_locked: bool,
    #[serde(default)]
    pub crop_top: f32,
    #[serde(default)]
    pub crop_bottom: f32,
    #[serde(default)]
    pub crop_left: f32,
    #[serde(default)]
    pub crop_right: f32,
    #[serde(default)]
    pub anchor_x_keyframes: KeyframeTrack,
    #[serde(default)]
    pub anchor_y_keyframes: KeyframeTrack,
    #[serde(default)]
    pub crop_top_keyframes: KeyframeTrack,
    #[serde(default)]
    pub crop_bottom_keyframes: KeyframeTrack,
    #[serde(default)]
    pub crop_left_keyframes: KeyframeTrack,
    #[serde(default)]
    pub crop_right_keyframes: KeyframeTrack,
}

impl Default for Transform2D {
    fn default() -> Self {
        Self {
            pos_x: 0.0,
            pos_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_deg: 0.0,
            opacity: 1.0,
            opacity_keyframes: KeyframeTrack::default(),
            pos_x_keyframes: KeyframeTrack::default(),
            pos_y_keyframes: KeyframeTrack::default(),
            scale_x_keyframes: KeyframeTrack::default(),
            scale_y_keyframes: KeyframeTrack::default(),
            rotation_keyframes: KeyframeTrack::default(),
            blend_mode: BlendMode::default(),
            color_grade: ColorGradeParams::default(),
            hsl_secondary: HslSecondaryParams::default(),
            bezier_mask: BezierMaskData::default(),
            smart_matte: SmartMatteParams::default(),
            anchor_x: 0.5,
            anchor_y: 0.5,
            scale_locked: true,
            crop_top: 0.0,
            crop_bottom: 0.0,
            crop_left: 0.0,
            crop_right: 0.0,
            anchor_x_keyframes: KeyframeTrack::default(),
            anchor_y_keyframes: KeyframeTrack::default(),
            crop_top_keyframes: KeyframeTrack::default(),
            crop_bottom_keyframes: KeyframeTrack::default(),
            crop_left_keyframes: KeyframeTrack::default(),
            crop_right_keyframes: KeyframeTrack::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: ClipId,
    pub name: String,
    /// Timeline start position on its track (in ticks).
    pub timeline_start: TimeTicks,
    /// Clip duration on the timeline (in ticks, must be > 0).
    pub duration: TimeTicks,
    pub kind: ClipKind,
    pub transform: Transform2D,
    #[serde(default)]
    pub audio_fade_in_ticks: TimeTicks,
    #[serde(default)]
    pub audio_fade_out_ticks: TimeTicks,
    #[serde(default)]
    pub speed: crate::fx::ClipSpeedParams,
    #[serde(default)]
    pub effects: Vec<crate::fx::EffectInstance>,
    #[serde(default)]
    pub transition_in: Option<crate::fx::ClipTransition>,
    #[serde(default)]
    pub transition_out: Option<crate::fx::ClipTransition>,
    #[serde(default)]
    pub link_group_id: Option<Uuid>,
    #[serde(default)]
    pub audio_offset_ticks: TimeTicks,
    #[serde(default)]
    pub speed_ramp: crate::video_pro::SpeedRampCurve,
    #[serde(default)]
    pub frame_blend: crate::video_pro::FrameBlendMode,
    #[serde(default)]
    pub title_style: crate::video_pro::TitleStyleConfig,
    #[serde(default)]
    pub stabilization: crate::video_pro::StabilizationConfig,
    #[serde(default)]
    pub auto_reframe: crate::video_pro::AutoReframePreset,
    #[serde(default)]
    pub preserve_pitch: bool,
}

impl Clip {
    pub fn new_media(
        name: impl Into<String>,
        asset_path: impl Into<String>,
        timeline_start: TimeTicks,
        duration: TimeTicks,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            timeline_start,
            duration,
            kind: ClipKind::Media(MediaClipData {
                asset_path: asset_path.into(),
                source_in: 0,
                ai_metadata: None,
                proxy: ProxyMediaState::default(),
            }),
            transform: Transform2D::default(),
            audio_fade_in_ticks: 0,
            audio_fade_out_ticks: 0,
            speed: crate::fx::ClipSpeedParams::default(),
            effects: Vec::new(),
            transition_in: None,
            transition_out: None,
            link_group_id: None,
            audio_offset_ticks: 0,
            speed_ramp: Default::default(),
            frame_blend: Default::default(),
            title_style: Default::default(),
            stabilization: Default::default(),
            auto_reframe: Default::default(),
            preserve_pitch: false,
        }
    }

    pub fn new_placeholder(
        name: impl Into<String>,
        timeline_start: TimeTicks,
        duration: TimeTicks,
        job_id: Uuid,
        ai_metadata: AiGenerationMetadata,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            timeline_start,
            duration,
            kind: ClipKind::PendingPlaceholder(PlaceholderClipData {
                job_id,
                progress: 0.0,
                status_message: "Queued...".to_string(),
                ai_metadata,
            }),
            transform: Transform2D::default(),
            audio_fade_in_ticks: 0,
            audio_fade_out_ticks: 0,
            speed: crate::fx::ClipSpeedParams::default(),
            effects: Vec::new(),
            transition_in: None,
            transition_out: None,
            link_group_id: None,
            audio_offset_ticks: 0,
            speed_ramp: Default::default(),
            frame_blend: Default::default(),
            title_style: Default::default(),
            stabilization: Default::default(),
            auto_reframe: Default::default(),
            preserve_pitch: false,
        }
    }

    pub fn new_nested_sequence(
        name: impl Into<String>,
        sequence_id: SequenceId,
        timeline_start: TimeTicks,
        duration: TimeTicks,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            timeline_start,
            duration,
            kind: ClipKind::NestedSequence(NestedSequenceData {
                sequence_id,
                source_in: 0,
            }),
            transform: Transform2D::default(),
            audio_fade_in_ticks: 0,
            audio_fade_out_ticks: 0,
            speed: crate::fx::ClipSpeedParams::default(),
            effects: Vec::new(),
            transition_in: None,
            transition_out: None,
            link_group_id: None,
            audio_offset_ticks: 0,
            speed_ramp: Default::default(),
            frame_blend: Default::default(),
            title_style: Default::default(),
            stabilization: Default::default(),
            auto_reframe: Default::default(),
            preserve_pitch: false,
        }
    }

    pub fn new_midi(
        name: impl Into<String>,
        timeline_start: TimeTicks,
        duration: TimeTicks,
        data: MidiClipData,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            timeline_start,
            duration: duration.max(1),
            kind: ClipKind::Midi(data),
            transform: Transform2D::default(),
            audio_fade_in_ticks: 0,
            audio_fade_out_ticks: 0,
            speed: crate::fx::ClipSpeedParams::default(),
            effects: Vec::new(),
            transition_in: None,
            transition_out: None,
            link_group_id: None,
            audio_offset_ticks: 0,
            speed_ramp: Default::default(),
            frame_blend: Default::default(),
            title_style: Default::default(),
            stabilization: Default::default(),
            auto_reframe: Default::default(),
            preserve_pitch: false,
        }
    }

    pub fn timeline_end(&self) -> TimeTicks {
        self.timeline_start + self.duration
    }

    pub fn contains_time(&self, pts: TimeTicks) -> bool {
        pts >= self.timeline_start && pts < self.timeline_end()
    }

    pub fn is_placeholder(&self) -> bool {
        matches!(
            self.kind,
            ClipKind::PendingPlaceholder(_) | ClipKind::FailedPlaceholder(_)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub name: String,
    pub kind: TrackKind,
    pub muted: bool,
    pub locked: bool,
    #[serde(default)]
    pub mixer: AudioTrackMixerState,
    #[serde(default)]
    pub vst3_slots: Vec<Vst3PluginSlot>,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default = "default_true")]
    pub sync_locked: bool,
    #[serde(default)]
    pub patch_target: bool,
    #[serde(default = "default_track_color")]
    pub color_tag: [u8; 3],
    #[serde(default = "default_track_height")]
    pub height_px: f32,
    #[serde(default)]
    pub pro_rack: crate::audio_pro::AudioProRackState,
    #[serde(default)]
    pub automation: crate::audio_pro::TrackAutomationLanes,
    #[serde(default)]
    pub record_armed: bool,
    pub clips: Vec<Clip>,
}

fn default_true() -> bool {
    true
}

fn default_track_color() -> [u8; 3] {
    [64, 156, 255]
}

fn default_track_height() -> f32 {
    56.0
}

impl Track {
    pub fn new(name: impl Into<String>, kind: TrackKind) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            kind,
            muted: false,
            locked: false,
            mixer: AudioTrackMixerState::default(),
            vst3_slots: Vec::new(),
            visible: true,
            solo: false,
            sync_locked: true,
            patch_target: false,
            color_tag: default_track_color(),
            height_px: default_track_height(),
            pro_rack: Default::default(),
            automation: Default::default(),
            record_armed: false,
            clips: Vec::new(),
        }
    }

    pub fn sort_clips(&mut self) {
        self.clips.sort_by_key(|c| c.timeline_start);
    }

    pub fn clip_at(&self, pts: TimeTicks) -> Option<&Clip> {
        self.clips.iter().find(|c| c.contains_time(pts))
    }

    pub fn clip(&self, clip_id: ClipId) -> Option<&Clip> {
        self.clips.iter().find(|c| c.id == clip_id)
    }

    pub fn clip_mut(&mut self, clip_id: ClipId) -> Option<&mut Clip> {
        self.clips.iter_mut().find(|c| c.id == clip_id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sequence {
    pub id: SequenceId,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: FrameRate,
    pub playhead: TimeTicks,
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub subtitles: SubtitleTrack,
    #[serde(default)]
    pub tempo_map: TempoMap,
    #[serde(default)]
    pub markers: Vec<crate::video_pro::TimelineMarker>,
}

impl Sequence {
    pub fn new_default(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            width: 1920,
            height: 1080,
            fps: FrameRate::FPS_30,
            playhead: 0,
            tracks: vec![
                Track::new("V1", TrackKind::Video),
                Track::new("V2 (AI / Overlay)", TrackKind::Video),
                Track::new("A1", TrackKind::Audio),
                Track::new("A2", TrackKind::Audio),
                Track::new("M1 (MIDI)", TrackKind::Midi),
            ],
            subtitles: SubtitleTrack::default(),
            tempo_map: TempoMap::default(),
            markers: Vec::new(),
        }
    }

    pub fn duration_ticks(&self) -> TimeTicks {
        self.tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .map(Clip::timeline_end)
            .max()
            .unwrap_or(10 * TICKS_PER_SECOND)
    }

    pub fn track(&self, track_id: TrackId) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == track_id)
    }

    pub fn track_mut(&mut self, track_id: TrackId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == track_id)
    }

    pub fn clip(&self, clip_id: ClipId) -> Option<&Clip> {
        self.find_clip(clip_id).map(|(_, c)| c)
    }

    pub fn clip_mut(&mut self, clip_id: ClipId) -> Option<&mut Clip> {
        self.find_clip_mut(clip_id).map(|(_, c)| c)
    }

    pub fn find_clip(&self, clip_id: ClipId) -> Option<(TrackId, &Clip)> {
        for track in &self.tracks {
            if let Some(clip) = track.clips.iter().find(|c| c.id == clip_id) {
                return Some((track.id, clip));
            }
        }
        None
    }

    pub fn find_clip_mut(&mut self, clip_id: ClipId) -> Option<(TrackId, &mut Clip)> {
        for track in &mut self.tracks {
            if let Some(clip) = track.clips.iter_mut().find(|c| c.id == clip_id) {
                return Some((track.id, clip));
            }
        }
        None
    }

    /// Non-undoable live progress update for an in-flight AI placeholder clip.
    pub fn update_placeholder_progress(
        &mut self,
        clip_id: ClipId,
        progress: f32,
        status_message: impl Into<String>,
    ) -> bool {
        if let Some((_, clip)) = self.find_clip_mut(clip_id) {
            if let ClipKind::PendingPlaceholder(ref mut data) = clip.kind {
                data.progress = progress.clamp(0.0, 1.0);
                data.status_message = status_message.into();
                return true;
            }
        }
        false
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub schema_version: u32,
    pub active_sequence_index: usize,
    pub sequences: Vec<Sequence>,
    #[serde(default)]
    pub proxy_playback_enabled: bool,
    #[serde(default)]
    pub primary_workspace: WorkspaceMode,
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            schema_version: 1,
            active_sequence_index: 0,
            sequences: vec![Sequence::new_default("Main Timeline")],
            proxy_playback_enabled: false,
            primary_workspace: WorkspaceMode::Video,
        }
    }

    pub fn active_sequence(&self) -> &Sequence {
        &self.sequences[self.active_sequence_index]
    }

    pub fn active_sequence_mut(&mut self) -> &mut Sequence {
        &mut self.sequences[self.active_sequence_index]
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}
