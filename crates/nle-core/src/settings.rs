//! Pure-Rust global application settings data model (`AppSettings`).
//!
//! Strictly zero UI, GPU, FFI, or network dependencies. Every struct and field carries
//! `#[serde(default)]` so missing or legacy keys load safely without crashing.
//!
//! SECURITY REDLINE: API Keys and auth tokens MUST NEVER be stored in `AppSettings`.
//! Credentials live exclusively in the OS keychain (`keyring`).

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::model::ProxyResolution;

pub const SETTINGS_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum StartupBehavior {
    #[default]
    HomeHub,
    ReopenLastProject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UiDensity {
    Compact,
    #[default]
    Standard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum NamingConflictPolicy {
    #[default]
    AutoNumber,
    AskBeforeOverwrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShortcutCategory {
    Playback,
    Timeline,
    AudioMidi,
    Picture,
    Global,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutBinding {
    pub id: String,
    pub category: ShortcutCategory,
    pub chord: String,
    pub default_chord: String,
}

impl Default for ShortcutBinding {
    fn default() -> Self {
        Self {
            id: String::new(),
            category: ShortcutCategory::Global,
            chord: String::new(),
            default_chord: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutMap {
    pub entries: Vec<ShortcutBinding>,
}

impl Default for ShortcutMap {
    fn default() -> Self {
        Self {
            entries: Self::default_bindings(),
        }
    }
}

impl ShortcutMap {
    pub fn default_bindings() -> Vec<ShortcutBinding> {
        let mk = |id: &str, category: ShortcutCategory, chord: &str| ShortcutBinding {
            id: id.to_string(),
            category,
            chord: chord.to_string(),
            default_chord: chord.to_string(),
        };
        vec![
            // Playback
            mk("playback.toggle", ShortcutCategory::Playback, "Space"),
            mk("playback.step_back", ShortcutCategory::Playback, "Left"),
            mk("playback.step_forward", ShortcutCategory::Playback, "Right"),
            // Timeline
            mk("timeline.select", ShortcutCategory::Timeline, "V"),
            mk("timeline.razor", ShortcutCategory::Timeline, "C"),
            mk("timeline.ripple", ShortcutCategory::Timeline, "B"),
            mk("timeline.roll", ShortcutCategory::Timeline, "N"),
            mk("timeline.slip", ShortcutCategory::Timeline, "Y"),
            mk("timeline.slide", ShortcutCategory::Timeline, "U"),
            mk("timeline.snap", ShortcutCategory::Timeline, "S"),
            mk("timeline.delete", ShortcutCategory::Timeline, "Delete"),
            // Audio / MIDI
            mk("audio.metronome", ShortcutCategory::AudioMidi, "M"),
            mk("audio.piano_roll", ShortcutCategory::AudioMidi, "P"),
            // Picture
            mk("picture.brush", ShortcutCategory::Picture, "R"),
            mk("picture.eraser", ShortcutCategory::Picture, "E"),
            // Global
            mk("global.undo", ShortcutCategory::Global, "Ctrl+Z"),
            mk("global.redo", ShortcutCategory::Global, "Ctrl+Y"),
            mk("global.save", ShortcutCategory::Global, "Ctrl+S"),
            mk("global.settings", ShortcutCategory::Global, "Ctrl+,"),
            mk("global.home", ShortcutCategory::Global, "Ctrl+0"),
            mk("global.ws_video", ShortcutCategory::Global, "Ctrl+1"),
            mk("global.ws_audio", ShortcutCategory::Global, "Ctrl+2"),
            mk("global.ws_picture", ShortcutCategory::Global, "Ctrl+3"),
            mk("global.ws_encoder", ShortcutCategory::Global, "Ctrl+4"),
            mk("global.send_encoder", ShortcutCategory::Global, "Ctrl+Shift+M"),
        ]
    }

    /// Normalizes a shortcut chord for conflict comparison (case-insensitive, trimmed).
    pub fn normalize_chord(chord: &str) -> String {
        chord
            .split('+')
            .map(|p| p.trim().to_ascii_lowercase())
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("+")
    }

    pub fn chord_for(&self, id: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.chord.as_str())
    }

    pub fn set_chord(&mut self, id: &str, chord: String) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.chord = chord;
        }
    }

    pub fn reset_defaults(&mut self) {
        self.entries = Self::default_bindings();
    }

    /// Ensures any newly introduced default shortcuts are present after upgrading from older configs.
    pub fn merge_missing_defaults(&mut self) {
        let defaults = Self::default_bindings();
        let existing: HashMap<String, String> = self
            .entries
            .iter()
            .map(|e| (e.id.clone(), e.chord.clone()))
            .collect();
        let mut merged = Vec::with_capacity(defaults.len());
        for mut def in defaults {
            if let Some(saved_chord) = existing.get(&def.id) {
                if !saved_chord.trim().is_empty() {
                    def.chord = saved_chord.clone();
                }
            }
            merged.push(def);
        }
        self.entries = merged;
    }

    /// Detects duplicate key chords within the same context (or colliding with `Global`).
    /// Returns tuples of `(id_a, id_b, normalized_chord)`.
    pub fn detect_conflicts(&self) -> Vec<(String, String, String)> {
        let mut conflicts = Vec::new();
        for i in 0..self.entries.len() {
            let a = &self.entries[i];
            let norm_a = Self::normalize_chord(&a.chord);
            if norm_a.is_empty() {
                continue;
            }
            for b in self.entries.iter().skip(i + 1) {
                let norm_b = Self::normalize_chord(&b.chord);
                if norm_a != norm_b {
                    continue;
                }
                let same_scope = a.category == b.category
                    || a.category == ShortcutCategory::Global
                    || b.category == ShortcutCategory::Global;
                if same_scope {
                    conflicts.push((a.id.clone(), b.id.clone(), norm_a.clone()));
                }
            }
        }
        conflicts
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    pub language: String,
    pub startup_behavior: StartupBehavior,
    pub auto_save_enabled: bool,
    pub auto_save_interval_minutes: u32,
    pub auto_backup_dir: String,
    pub ui_density: UiDensity,
    pub ui_scale_pct: u32,
    pub max_recent_projects: usize,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            language: "zh-CN".to_string(),
            startup_behavior: StartupBehavior::HomeHub,
            auto_save_enabled: true,
            auto_save_interval_minutes: 3,
            auto_backup_dir: String::new(),
            ui_density: UiDensity::Standard,
            ui_scale_pct: 100,
            max_recent_projects: 12,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioMidiSettings {
    pub output_device: String,
    pub sample_rate_hz: u32,
    pub buffer_size_samples: u32,
    pub midi_input_device: Option<u32>,
    pub metronome_default_gain: f32,
    pub default_soundfont_path: String,
    pub vst3_search_paths: Vec<String>,
}

impl Default for AudioMidiSettings {
    fn default() -> Self {
        Self {
            output_device: "System Default".to_string(),
            sample_rate_hz: 48_000,
            buffer_size_samples: 256,
            midi_input_device: None,
            metronome_default_gain: 0.35,
            default_soundfont_path: String::new(),
            vst3_search_paths: vec![r"C:\Program Files\Common Files\VST3".to_string()],
        }
    }
}

impl AudioMidiSettings {
    /// Estimates one-way audio buffer latency in milliseconds.
    pub fn estimated_latency_ms(&self) -> f32 {
        let sr = self.sample_rate_hz.max(8_000) as f32;
        (self.buffer_size_samples as f32 / sr) * 1000.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerformanceSettings {
    pub hardware_decode_enabled: bool,
    pub vram_budget_mb: u32,
    pub decode_lru_frames: u32,
    pub default_proxy_resolution: ProxyResolution,
    pub auto_prompt_proxy_4k: bool,
    pub media_cache_dir: String,
    pub proxy_cache_dir: String,
    pub generated_media_dir: String,
    pub local_models_dir: String,
}

impl Default for PerformanceSettings {
    fn default() -> Self {
        Self {
            hardware_decode_enabled: true,
            vram_budget_mb: 512,
            decode_lru_frames: 64,
            default_proxy_resolution: ProxyResolution::Quarter,
            auto_prompt_proxy_4k: true,
            media_cache_dir: String::new(),
            proxy_cache_dir: String::new(),
            generated_media_dir: String::new(),
            local_models_dir: String::new(),
        }
    }
}

/// Non-secret AI plugin endpoint preferences only. API keys are NEVER stored here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AiPluginsSettings {
    pub custom_base_urls: BTreeMap<String, String>,
    pub default_mock_transport: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportSettings {
    pub default_export_dir: String,
    pub naming_conflict_policy: NamingConflictPolicy,
    pub max_concurrent_jobs: u32,
    pub watch_folders_enabled: bool,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            default_export_dir: String::new(),
            naming_conflict_policy: NamingConflictPolicy::AutoNumber,
            max_concurrent_jobs: 1,
            watch_folders_enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub schema_version: u32,
    pub general: GeneralSettings,
    pub audio_midi: AudioMidiSettings,
    pub performance: PerformanceSettings,
    pub ai_plugins: AiPluginsSettings,
    pub export: ExportSettings,
    pub shortcuts: ShortcutMap,
    pub model_control: crate::model_control::ModelControlSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            general: GeneralSettings::default(),
            audio_midi: AudioMidiSettings::default(),
            performance: PerformanceSettings::default(),
            ai_plugins: AiPluginsSettings::default(),
            export: ExportSettings::default(),
            shortcuts: ShortcutMap::default(),
            model_control: crate::model_control::ModelControlSettings::default(),
        }
    }
}

impl AppSettings {
    pub fn from_json_str(json: &str) -> Result<Self, serde_json::Error> {
        let parsed: Self = serde_json::from_str(json)?;
        Ok(parsed.sanitized())
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(&self.clone().sanitized())
    }

    /// Clamps numeric fields, normalizes enumerations, removes accidental secret strings,
    /// and guarantees all default shortcut entries exist.
    pub fn sanitized(mut self) -> Self {
        self.schema_version = SETTINGS_SCHEMA_VERSION;

        // General
        self.general.language = match self.general.language.trim().to_ascii_lowercase().as_str() {
            "en" | "en-us" | "en_us" => "en-US".to_string(),
            _ => "zh-CN".to_string(),
        };
        if !matches!(self.general.auto_save_interval_minutes, 1 | 3 | 5 | 10) {
            self.general.auto_save_interval_minutes = 3;
        }
        self.general.ui_scale_pct = self.general.ui_scale_pct.clamp(90, 125);
        self.general.max_recent_projects = self.general.max_recent_projects.clamp(5, 30);

        // Audio & MIDI
        if !matches!(self.audio_midi.sample_rate_hz, 44_100 | 48_000 | 96_000) {
            self.audio_midi.sample_rate_hz = 48_000;
        }
        if !matches!(self.audio_midi.buffer_size_samples, 128 | 256 | 512 | 1024) {
            self.audio_midi.buffer_size_samples = 256;
        }
        if self.audio_midi.output_device.trim().is_empty() {
            self.audio_midi.output_device = "System Default".to_string();
        }
        self.audio_midi.metronome_default_gain =
            self.audio_midi.metronome_default_gain.clamp(0.0, 1.0);
        self.audio_midi
            .vst3_search_paths
            .retain(|p| !p.trim().is_empty());

        // Performance
        self.performance.vram_budget_mb = self.performance.vram_budget_mb.clamp(256, 4096);
        self.performance.decode_lru_frames = self.performance.decode_lru_frames.clamp(16, 512);

        // AI Plugins: strip any empty or suspicious secret-like values
        self.ai_plugins.custom_base_urls.retain(|_, url| {
            let trimmed = url.trim();
            let lower = trimmed.to_ascii_lowercase();
            !trimmed.is_empty()
                && !lower.contains("sk-")
                && !lower.contains("bearer ")
                && !lower.contains("api_key=")
        });

        // Export
        self.export.max_concurrent_jobs = self.export.max_concurrent_jobs.clamp(1, 4);

        // Shortcuts
        self.shortcuts.merge_missing_defaults();

        self
    }

    /// Returns true if engine/device restart is recommended for changes between `self` and `other`.
    pub fn requires_engine_restart_vs(&self, other: &Self) -> bool {
        self.audio_midi.sample_rate_hz != other.audio_midi.sample_rate_hz
            || self.audio_midi.buffer_size_samples != other.audio_midi.buffer_size_samples
            || self.audio_midi.output_device != other.audio_midi.output_device
            || self.performance.hardware_decode_enabled
                != other.performance.hardware_decode_enabled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_default_validation_and_json_roundtrip() {
        let defaults = AppSettings::default();
        assert_eq!(defaults.schema_version, SETTINGS_SCHEMA_VERSION);
        assert_eq!(defaults.general.language, "zh-CN");
        assert_eq!(defaults.audio_midi.sample_rate_hz, 48_000);
        assert_eq!(defaults.audio_midi.buffer_size_samples, 256);
        assert!((defaults.audio_midi.estimated_latency_ms() - 5.3333).abs() < 0.05);
        assert_eq!(defaults.performance.vram_budget_mb, 512);
        assert_eq!(defaults.export.max_concurrent_jobs, 1);
        assert!(defaults.shortcuts.detect_conflicts().is_empty());

        let json = defaults.to_json_pretty().expect("serialize");
        let parsed = AppSettings::from_json_str(&json).expect("deserialize");
        assert_eq!(parsed, defaults);
    }

    #[test]
    fn settings_missing_fields_deserialize_backwards_compat() {
        // Legacy / minimal partial JSON must populate all missing fields from defaults and clamp out-of-range values
        let legacy = r#"{
            "general": { "language": "en-US", "max_recent_projects": 999, "auto_save_interval_minutes": 42 },
            "performance": { "vram_budget_mb": 99999 },
            "export": { "max_concurrent_jobs": 0 }
        }"#;
        let loaded = AppSettings::from_json_str(legacy).expect("backwards-compat parse");
        assert_eq!(loaded.general.language, "en-US");
        assert_eq!(loaded.general.max_recent_projects, 30);
        assert_eq!(loaded.general.auto_save_interval_minutes, 3);
        assert_eq!(loaded.performance.vram_budget_mb, 4096);
        assert_eq!(loaded.export.max_concurrent_jobs, 1);
        assert_eq!(loaded.audio_midi.sample_rate_hz, 48_000);
        assert_eq!(
            loaded.shortcuts.entries.len(),
            ShortcutMap::default_bindings().len()
        );
    }

    #[test]
    fn settings_shortcut_conflict_detection_and_reset() {
        let mut map = ShortcutMap::default();
        assert!(map.detect_conflicts().is_empty());

        // Create same-category conflict: assign Razor ("C") to "V" (Select)
        map.set_chord("timeline.razor", "v".to_string());
        let conflicts = map.detect_conflicts();
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].0, "timeline.select");
        assert_eq!(conflicts[0].1, "timeline.razor");
        assert_eq!(conflicts[0].2, "v");

        // Create Global collision: assign Global Save to "Space" (collides with Playback)
        map.set_chord("global.save", "Space".to_string());
        assert!(map
            .detect_conflicts()
            .iter()
            .any(|(a, b, c)| a == "playback.toggle" && b == "global.save" && c == "space"));

        map.reset_defaults();
        assert!(map.detect_conflicts().is_empty());
    }

    #[test]
    fn settings_serialized_json_contains_zero_secrets_or_api_key_fields() {
        let mut settings = AppSettings::default();
        settings.ai_plugins.custom_base_urls.insert(
            "openai-compat-video".to_string(),
            "https://api.example.com/v1".to_string(),
        );
        // Even if caller mistakenly puts a secret token in custom_base_urls, sanitized() strips it
        settings.ai_plugins.custom_base_urls.insert(
            "leaked".to_string(),
            "https://api.example.com?api_key=sk-secret-12345".to_string(),
        );

        let json = settings.to_json_pretty().expect("serialize");
        let lower = json.to_ascii_lowercase();
        assert!(!lower.contains("api_key"), "settings.json must never contain api_key");
        assert!(!lower.contains("sk-"), "settings.json must never contain sk- tokens");
        assert!(!lower.contains("secret"), "settings.json must never contain secret fields");
        assert!(!lower.contains("password"), "settings.json must never contain password fields");
        assert!(!lower.contains("bearer "), "settings.json must never contain bearer tokens");
        assert!(json.contains("https://api.example.com/v1"));
    }
}
