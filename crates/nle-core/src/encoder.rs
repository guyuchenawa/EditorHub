//! Pure-Rust Media Encoder declarative preset & Watch Folder configuration models.
//! Strictly zero GPU, UI, FFI, audio, or network dependencies.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncoderPreset {
    pub id: String,
    pub name: String,
    pub category: String,
    #[serde(default)]
    pub description: String,
    pub container: String,
    pub video_codec: String,
    pub audio_codec: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default = "default_fps_num")]
    pub fps_num: u32,
    #[serde(default = "default_fps_den")]
    pub fps_den: u32,
    #[serde(default = "default_scale_mode")]
    pub scale_mode: String,
    #[serde(default = "default_rate_control")]
    pub rate_control: String,
    #[serde(default)]
    pub video_bitrate_kbps: u32,
    #[serde(default = "default_crf")]
    pub crf: u32,
    #[serde(default = "default_sample_rate")]
    pub audio_sample_rate: u32,
    #[serde(default = "default_channels")]
    pub audio_channels: u32,
    #[serde(default = "default_audio_bitrate")]
    pub audio_bitrate_kbps: u32,
    #[serde(default)]
    pub burn_timecode: bool,
    #[serde(default)]
    pub watermark_text: String,
    #[serde(default)]
    pub lut_cube_path: String,
}

fn default_fps_num() -> u32 {
    30
}
fn default_fps_den() -> u32 {
    1
}
fn default_scale_mode() -> String {
    "fit_letterbox".to_string()
}
fn default_rate_control() -> String {
    "vbr".to_string()
}
fn default_crf() -> u32 {
    20
}
fn default_sample_rate() -> u32 {
    48_000
}
fn default_channels() -> u32 {
    2
}
fn default_audio_bitrate() -> u32 {
    192
}

impl EncoderPreset {
    pub fn from_json_str(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn output_extension(&self) -> &str {
        match self.container.as_str() {
            "mp4" => "mp4",
            "mov" => "mov",
            "mkv" => "mkv",
            "webm" => "webm",
            "gif" => "gif",
            "png_seq" => "png_seq",
            "wav" => "wav",
            "m4a" => "m4a",
            "flac" => "flac",
            _ => "mp4",
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() || self.name.trim().is_empty() {
            return Err("Preset id and name must be non-empty".into());
        }
        if !matches!(self.category.as_str(), "Video" | "Audio" | "Proxy" | "Custom") {
            return Err(format!("Unsupported category '{}'", self.category));
        }
        if !matches!(
            self.container.as_str(),
            "mp4" | "mov" | "mkv" | "webm" | "gif" | "png_seq" | "wav" | "m4a" | "flac"
        ) {
            return Err(format!("Unsupported container '{}'", self.container));
        }
        if !matches!(
            self.video_codec.as_str(),
            "h264" | "hevc" | "prores_422_proxy" | "dnxhd" | "vp9" | "av1" | "gif" | "png_sequence" | "none"
        ) {
            return Err(format!("Unsupported video_codec '{}'", self.video_codec));
        }
        if !matches!(
            self.audio_codec.as_str(),
            "aac" | "flac" | "pcm_s24le" | "opus" | "mp2" | "mp3" | "none"
        ) {
            return Err(format!("Unsupported audio_codec '{}'", self.audio_codec));
        }
        if self.video_codec == "none" && self.audio_codec == "none" {
            return Err("At least one of video_codec or audio_codec must be enabled".into());
        }
        if self.video_codec != "none" && (self.width == 0 || self.height == 0) {
            return Err("Video preset requires non-zero width and height".into());
        }
        if self.audio_codec != "none" && (self.audio_sample_rate < 8000 || self.audio_channels == 0 || self.audio_channels > 2) {
            return Err("Audio preset requires valid sample_rate (>=8000) and channels (1..2)".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchFolderConfig {
    pub id: Uuid,
    pub folder_path: String,
    pub output_dir: String,
    pub preset_ids: Vec<String>,
    #[serde(default = "default_true")]
    pub move_source_to_subdir: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

impl WatchFolderConfig {
    pub fn new(
        folder_path: impl Into<String>,
        output_dir: impl Into<String>,
        preset_ids: Vec<String>,
        move_source_to_subdir: bool,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            folder_path: folder_path.into(),
            output_dir: output_dir.into(),
            preset_ids,
            move_source_to_subdir,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchFolderList {
    #[serde(default)]
    pub folders: Vec<WatchFolderConfig>,
}

impl WatchFolderList {
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

/// Checks if a filename extension is eligible for Media Encoder batch transcode / Watch Folder pickup.
pub fn is_supported_encoder_input_ext(ext: &str) -> bool {
    matches!(
        ext.trim().trim_start_matches('.').to_ascii_lowercase().as_str(),
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" | "wav" | "flac" | "mp3" | "m4a" | "aac" | "ogg"
    )
}
