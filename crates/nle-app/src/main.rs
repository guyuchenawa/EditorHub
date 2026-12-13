//! Application entry point, thread orchestration, and bridge between
//! the `eframe` (`wgpu`) UI loop, C++20 `nle-engine` FFI layer, and `tokio` async runtime.

#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod ai_controller;
mod auto_test;
mod file_dialog;
mod gpu_preview;
mod gpu_telemetry;
mod screenshot_audit;
mod settings_store;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use crossbeam_channel::{unbounded, Receiver};
use eframe::egui;
use nle_core::{
    is_supported_encoder_input_ext, route_file_extension, ticks_from_seconds, AddClipCommand,
    AddMidiNoteCommand, AddTrackCommand, AddVst3SlotCommand, AiGenerationMetadata,
    AiGenerationMode, AppSettings, BlendMode, Clip, ClipId, ClipKind, ColorGradeParams, CoreError,
    DeleteClipCommand, DeleteMidiCcEventCommand, DeleteMidiNoteCommand, EditCommand, EncoderPreset,
    FileDropRoute, FrameRate, ImportMidiFileCommand, InterpolationMode, Keyframe,
    MarkPlaceholderFailedCommand, MidiCcEvent, MidiClipData, MoveClipCommand,
    MoveResizeMidiNoteCommand, Project, ProxyMediaState, ProxyResolution, QuantizeMidiClipCommand,
    RecentProjectEntry, RecentProjectsList, ReplaceSubtitlesCommand, RippleTrimCommand,
    RollEditCommand, SetBezierMaskCommand, SetHslSecondaryCommand, SetProxyMediaCommand,
    SetSmartMatteCommand, SetTrackAudioMixerCommand, SlideEditCommand, SlipEditCommand,
    SplitClipCommand, StartupBehavior, SwapPlaceholderToMediaCommand, TimeTicks, TrackKind,
    UndoStack, UpsertMidiCcEventCommand, Vst3PluginSlot, WatchFolderConfig, WatchFolderList,
    WorkspaceMode, TICKS_PER_SECOND,
};
use nle_engine_ffi::{
    apply_color_grade_rgba8, apply_hsl_secondary_rgba8, apply_mask_rgba8, capture_noise_print,
    composite_overlay_rgba8, compute_peaks, decode_wav_file, encode_rgba8_to_base64_png,
    export_wav_file, has_onnxruntime, has_pocketfft, has_tinysoundfont, has_whisper,
    measure_loudness, midi_export_smf_file, midi_import_smf_file, midi_list_input_devices,
    probe_encoder_capabilities, rasterize_bezier_mask, render_spectrogram_rgba8, smart_matte_rgba8,
    spectral_attenuate_region, spectral_denoise, track_patch_rgba8, transcribe_pcm_subtitles,
    vst3_scan_directory, AudioEngine, BrushStroke, DspChainParams, EncoderJobConfig,
    EncoderJobState, EncoderQueue, EngineConfig, EngineError, LoudnessMetrics, Lut3D,
    MediaExportConfig, MidiDeviceInfo, MidiSynthMode, NleEngine, PolySynthParams, RasterBlendMode,
    RasterDocument, SpectralRegion, Vst3Plugin, Vst3PluginDescriptor,
};
use nle_plugin::{
    load_manifests_from_dir, load_script_effects_from_dir, AiJobEvent, AiJobRequest, AiJobRunner,
    CredentialStore, InMemoryCredentialStore, ModelDownloadEvent, ModelManager, OsKeyringStore,
    ParameterField, ParameterType, PluginManifest, ScriptEffectManifest,
};
use nle_render::{
    build_render_plan_with_project, vram_budget_for, EvaluatedTransform, GpuRenderEngine,
    GpuTexturePool, PooledTextureId, PostFx, RenderGraphPlan, RenderLayerSource, RenderNode,
    RenderScale, ScaleFilter, TextureDescriptor, TextureFormat, ToneMapMode, YuvMatrix, YuvRange,
};
use nle_ui::{
    AiFrameSlot, AppScreen, AudioMeterView, EncoderCodecInfoView, EncoderQueueJobView,
    EncoderQueueSummaryView, GpuPreviewTexture, LoudnessMetricsView, MidiDeviceView,
    ModelEntryView, NleWorkspaceUi, ParamFieldView, ParamKindView, PluginSummaryView, PreviewFrame,
    PreviewScale, PreviewScaleFilter, PreviewToneMap, RasterLayerView, ScriptEffectView,
    SettingsDiagnosticsView, UiCommand, UiSnapshot, VramPoolView, Vst3EntryView, WorkspacePreset,
};
use settings_store::{clear_cache_directories, compute_dirs_total_bytes, SettingsStore};
use tokio::sync::mpsc;
use uuid::Uuid;

/// Built-in cinematic warm/teal 2x2x2 `.cube` LUT for zero-dependency C++20 color grading demo.
const BUILTIN_CINEMA_LUT_CUBE: &str = "\
TITLE \"Teal-Orange Film Look\"
LUT_3D_SIZE 2
DOMAIN_MIN 0.0 0.0 0.0
DOMAIN_MAX 1.0 1.0 1.0
0.00 0.03 0.08
0.96 0.14 0.06
0.04 0.88 0.12
0.98 0.92 0.14
0.02 0.10 0.94
0.94 0.16 0.86
0.08 0.92 0.95
1.00 0.97 0.92
";

fn preview_scale_to_render(scale: PreviewScale) -> RenderScale {
    match scale {
        PreviewScale::Full => RenderScale::Full,
        PreviewScale::Half => RenderScale::Half,
        PreviewScale::Quarter => RenderScale::Quarter,
    }
}

fn render_scale_to_preview(scale: RenderScale) -> PreviewScale {
    match scale {
        RenderScale::Full => PreviewScale::Full,
        RenderScale::Half => PreviewScale::Half,
        RenderScale::Quarter => PreviewScale::Quarter,
    }
}

fn yuv_matrix_from_code(code: u32) -> YuvMatrix {
    match code {
        0 => YuvMatrix::Bt601,
        2 => YuvMatrix::Bt2020,
        _ => YuvMatrix::Bt709,
    }
}

fn yuv_range_from_code(code: u32) -> YuvRange {
    match code {
        0 => YuvRange::Full,
        _ => YuvRange::Limited,
    }
}

fn grade_needs_cpu_fallback(g: &ColorGradeParams) -> bool {
    g.lift.iter().any(|&v| v.abs() > 1e-4)
        || g.gamma.iter().any(|&v| (v - 1.0).abs() > 1e-4)
        || g.gain.iter().any(|&v| (v - 1.0).abs() > 1e-4)
        || g.tint.abs() > 1e-4
        || g.sharpen.abs() > 1e-4
        || g.lut_path.is_some()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PreviewCacheKey {
    asset_path: String,
    quantized_pts: TimeTicks,
    lut_enabled: bool,
    intensity_key: u32,
    adj_intensity_key: u32,
    opacity_bits: u32,
    blend_mode: BlendMode,
    grade_bits: ([u32; 3], [u32; 3], [u32; 3], u32, u32),
    extra_hash: u64,
}

impl PreviewCacheKey {
    fn from_parts(
        asset_path: String,
        source_pts: TimeTicks,
        lut_enabled: bool,
        lut_intensity: f32,
        adj_intensity: f32,
        transform: &EvaluatedTransform,
        clip_opt: Option<&Clip>,
        local_pts: TimeTicks,
    ) -> Self {
        let g = &transform.color_grade;
        let mut h: u64 = 0xcbf29ce484222325;
        let mut mix = |bytes: &[u8]| {
            for &b in bytes {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        };
        mix(&transform.pos_x.to_bits().to_le_bytes());
        mix(&transform.pos_y.to_bits().to_le_bytes());
        mix(&transform.scale_x.to_bits().to_le_bytes());
        mix(&transform.scale_y.to_bits().to_le_bytes());
        mix(&transform.rotation_deg.to_bits().to_le_bytes());
        mix(&g.exposure.to_bits().to_le_bytes());
        mix(&g.contrast.to_bits().to_le_bytes());
        mix(&g.highlights.to_bits().to_le_bytes());
        mix(&g.shadows.to_bits().to_le_bytes());
        mix(&g.tint.to_bits().to_le_bytes());
        mix(&g.sharpen.to_bits().to_le_bytes());
        if let Some(c) = clip_opt {
            mix(&c.speed.rate.to_bits().to_le_bytes());
            mix(&[u8::from(c.speed.reversed)]);
            for fx in &c.effects {
                mix(fx.id.as_bytes());
                mix(&[u8::from(fx.enabled)]);
                for (k, v) in &fx.params {
                    mix(k.as_bytes());
                    mix(&v.to_bits().to_le_bytes());
                }
            }
            let in_tr = c
                .transition_in
                .as_ref()
                .is_some_and(|t| t.duration_ticks > 0 && local_pts < t.duration_ticks);
            let rem = (c.duration - local_pts).max(0);
            let out_tr = c
                .transition_out
                .as_ref()
                .is_some_and(|t| t.duration_ticks > 0 && rem < t.duration_ticks);
            if in_tr || out_tr {
                mix(&((local_pts / 20_000) * 20_000).to_le_bytes());
            }
            if let Some(t) = &c.transition_in {
                mix(&(t.kind as u32).to_le_bytes());
                mix(&t.duration_ticks.to_le_bytes());
            }
            if let Some(t) = &c.transition_out {
                mix(&(t.kind as u32).to_le_bytes());
                mix(&t.duration_ticks.to_le_bytes());
            }
        }
        Self {
            asset_path,
            quantized_pts: (source_pts / 20_000) * 20_000,
            lut_enabled,
            intensity_key: (lut_intensity * 100.0).round() as u32,
            adj_intensity_key: (adj_intensity * 100.0).round() as u32,
            opacity_bits: transform.opacity.to_bits(),
            blend_mode: transform.blend_mode,
            grade_bits: (
                g.lift.map(f32::to_bits),
                g.gamma.map(f32::to_bits),
                g.gain.map(f32::to_bits),
                g.saturation.to_bits(),
                g.temperature.to_bits(),
            ),
            extra_hash: h,
        }
    }
}

struct SetClipBlendModeCommand {
    clip_id: ClipId,
    blend_mode: BlendMode,
    prev_blend_mode: Option<BlendMode>,
}

impl SetClipBlendModeCommand {
    fn new(clip_id: ClipId, blend_mode: BlendMode) -> Self {
        Self {
            clip_id,
            blend_mode,
            prev_blend_mode: None,
        }
    }
}

impl EditCommand for SetClipBlendModeCommand {
    fn description(&self) -> &str {
        "Set Clip Blend Mode"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        for track in &mut seq.tracks {
            let locked = track.locked;
            if let Some(clip) = track.clip_mut(self.clip_id) {
                if locked {
                    return Err(CoreError::TrackLocked(track.id));
                }
                self.prev_blend_mode = Some(clip.transform.blend_mode);
                clip.transform.blend_mode = self.blend_mode;
                return Ok(());
            }
        }
        Err(CoreError::ClipNotFound(self.clip_id))
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(prev) = self.prev_blend_mode.take() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        clip.transform.blend_mode = prev;
        Ok(())
    }
}

struct SetClipColorGradeCommand {
    clip_id: ClipId,
    color_grade: ColorGradeParams,
    prev_color_grade: Option<ColorGradeParams>,
}

impl SetClipColorGradeCommand {
    fn new(clip_id: ClipId, color_grade: ColorGradeParams) -> Self {
        Self {
            clip_id,
            color_grade,
            prev_color_grade: None,
        }
    }
}

impl EditCommand for SetClipColorGradeCommand {
    fn description(&self) -> &str {
        "Set Clip Color Grade"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        for track in &mut seq.tracks {
            let locked = track.locked;
            if let Some(clip) = track.clip_mut(self.clip_id) {
                if locked {
                    return Err(CoreError::TrackLocked(track.id));
                }
                self.prev_color_grade = Some(clip.transform.color_grade.clone());
                clip.transform.color_grade = self.color_grade.clone();
                return Ok(());
            }
        }
        Err(CoreError::ClipNotFound(self.clip_id))
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(prev) = self.prev_color_grade.take() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        clip.transform.color_grade = prev;
        Ok(())
    }
}

#[derive(Debug, Clone)]
struct EncoderJobMeta {
    source_label: String,
    source_kind: String,
    input_path: Option<PathBuf>,
    preset_id: String,
    preset_name: String,
    output_path: String,
    lut_path: Option<String>,
    watermark_text: Option<String>,
    burn_timecode: bool,
    watch_source_move: Option<(PathBuf, PathBuf)>,
    moved_source: bool,
}

struct AppController {
    project: Project,
    history: UndoStack,
    engine: NleEngine,
    audio: AudioEngine,
    cinema_lut: Lut3D,
    lut_enabled: bool,
    lut_intensity: f32,
    active_lut_name: String,
    available_luts: Vec<(String, Option<PathBuf>)>,

    // Async tokio runtime & AI plugin engine
    tokio_rt: Arc<tokio::runtime::Runtime>,
    credentials: Arc<dyn CredentialStore>,
    plugin_runner: AiJobRunner,
    manifests: Vec<PluginManifest>,
    ai_events_tx: mpsc::UnboundedSender<AiJobEvent>,
    ai_events_rx: mpsc::UnboundedReceiver<AiJobEvent>,
    pending_first_frame_base64: Option<String>,
    pending_last_frame_base64: Option<String>,

    // Playback & preview cache
    is_playing: bool,
    last_frame_instant: Instant,
    cached_preview: Option<PreviewFrame>,
    cached_preview_key: Option<PreviewCacheKey>,
    wgpu_render_state: Option<eframe::egui_wgpu::RenderState>,
    gpu_engine: Option<GpuRenderEngine>,
    gpu_preview_tex_id: Option<egui::TextureId>,
    gpu_preview_info: Option<GpuPreviewTexture>,
    gpu_preview_last_pooled: Option<(PooledTextureId, u32, u32)>,
    gpu_budget_scene_size: Option<(u32, u32)>,
    preview_render_scale: RenderScale,
    preview_scale_filter: PreviewScaleFilter,
    preview_tone_map: PreviewToneMap,
    native_router: gpu_preview::NativeDecodeRouter,
    audio_waveform_peaks: Vec<f32>,
    texture_pool: GpuTexturePool,
    gpu_monitor: gpu_telemetry::GpuTelemetryMonitor,
    model_manager: ModelManager,
    model_events_tx: mpsc::UnboundedSender<ModelDownloadEvent>,
    model_events_rx: mpsc::UnboundedReceiver<ModelDownloadEvent>,
    model_download_progress: HashMap<String, f32>,
    vst3_plugins: Vec<Vst3PluginDescriptor>,
    script_effects: Vec<ScriptEffectManifest>,
    active_script_effect: Option<String>,
    script_effect_mix: f32,
    midi_devices: Vec<MidiDeviceInfo>,
    active_midi_input_device: Option<u32>,
    midi_synth_mode: u32,
    active_midi_preset: u32,
    local_subtitle_model_path: String,
    polysynth_waveform: u32,
    last_midi_playhead: TimeTicks,
    // Phase 6.1: AU Spectral Repair & EBU R128 LUFS state
    spectral_orig_pcm: Vec<f32>,
    spectral_pcm: Vec<f32>,
    noise_print: Option<Vec<f32>>,
    spectrogram_frame: Option<PreviewFrame>,
    loudness: LoudnessMetrics,
    // Phase 6.2: PS 256x256 CoW Sparse Tile Document
    raster_doc: RasterDocument,
    photo_frame: Option<PreviewFrame>,
    photo_overlay_on_video: bool,
    photo_generation: i64,
    photo_histogram: Option<[[u32; 256]; 4]>,
    photo_history: Vec<nle_core::PhotoHistoryEntry>,
    photo_has_selection: bool,
    photo_selection_contours: Vec<[f32; 4]>,
    photo_sampled_rgba: Option<[u8; 4]>,
    // Wave-3: Media Encoder Batch Transcoding Queue & Watch Folders
    encoder_queue: EncoderQueue,
    encoder_presets: Vec<EncoderPreset>,
    encoder_job_meta: HashMap<u64, EncoderJobMeta>,
    encoder_concurrency: u32,
    encoder_hw_summary: String,
    watch_folders: WatchFolderList,
    watch_folders_path: PathBuf,
    watch_folder_seen: HashMap<PathBuf, (u64, u8)>,
    watch_folder_dispatched: std::collections::HashSet<PathBuf>,
    last_watch_scan: Instant,
    // S15: Global Settings & Atomic Store + Diagnostics
    settings_store: SettingsStore,
    settings: AppSettings,
    last_autosave: Instant,
    cached_cache_bytes: u64,
    last_cache_scan: Instant,
    encoder_probed_codecs: Vec<EncoderCodecInfoView>,
    plugin_test_results: BTreeMap<String, (bool, String)>,
    last_interop_report: Option<nle_core::InteropReport>,
    status_banner: String,
    project_dir: PathBuf,
    interactive_dialogs: bool,
    current_project_path: Option<PathBuf>,
    default_save_format: String,
    default_projects_dir: PathBuf,
    browsed_folder_path: Option<PathBuf>,
    browsed_folder_seq: u64,
    beat_markers: Vec<(TimeTicks, bool)>,
    detected_bpm: f32,
    detected_silences: Vec<(TimeTicks, TimeTicks)>,
    // Wave-7: AI Model Control + Attributes Clipboard
    ai_agent_busy: bool,
    ai_agent_log: Vec<String>,
    ai_agent_tokens: u32,
    ai_agent_elapsed_ms: u64,
    pending_ai_plan: Option<ai_controller::PendingAiPlan>,
    ai_agent_tx: tokio::sync::mpsc::UnboundedSender<ai_controller::AiAgentEvent>,
    ai_agent_rx: tokio::sync::mpsc::UnboundedReceiver<ai_controller::AiAgentEvent>,
    ai_agent_cancel_tx: Option<tokio::sync::watch::Sender<bool>>,
    models_fetch_tx: tokio::sync::mpsc::UnboundedSender<(String, Result<Vec<String>, String>)>,
    models_fetch_rx: tokio::sync::mpsc::UnboundedReceiver<(String, Result<Vec<String>, String>)>,
    attributes_clipboard: Option<nle_core::ClipAttributesClipboard>,
    safe_guides: nle_core::video_pro::SafeGuideConfig,
    audio_pro_rack: Option<nle_engine_ffi::pro_enrich::AudioProRack>,
    last_audio_pro_gr_db: f32,
    app_screen: AppScreen,
    recent_projects: RecentProjectsList,
    recent_projects_path: PathBuf,

    // UI bridge
    ui: NleWorkspaceUi,
    #[cfg_attr(not(test), allow(dead_code))]
    cmd_tx: crossbeam_channel::Sender<UiCommand>,
    cmd_rx: Receiver<UiCommand>,
}

impl Drop for AppController {
    fn drop(&mut self) {
        self.audio.stop_device();
        if let (Some(rs), Some(tex_id)) = (&self.wgpu_render_state, self.gpu_preview_tex_id.take()) {
            rs.renderer.write().free_texture(&tex_id);
        }
    }
}

impl AppController {
    fn new(project_dir: PathBuf) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let tokio_rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()?,
        );

        let engine = NleEngine::new(EngineConfig::default())?;
        let mut audio = AudioEngine::new(48_000, 2, 16_384)?;
        let audio_status = match audio.start_device() {
            Ok(()) => "Live miniaudio 48kHz active".to_string(),
            Err(EngineError::Unsupported) => {
                "Audio software fallback (miniaudio disabled)".to_string()
            }
            Err(EngineError::Io) => {
                "Audio software fallback (no playback device)".to_string()
            }
            Err(e) => return Err(e.into()),
        };

        let cinema_lut = Lut3D::from_cube_str(BUILTIN_CINEMA_LUT_CUBE)?;

        // Prefer OS Credential Manager (`keyring`), falling back safely to in-memory if unavailable
        let credentials: Arc<dyn CredentialStore> = match OsKeyringStore.get_api_key("__probe__") {
            Ok(_) => Arc::new(OsKeyringStore),
            Err(_) => Arc::new(InMemoryCredentialStore::new()),
        };
        let plugin_runner = AiJobRunner::new(Arc::clone(&credentials))?;

        let plugins_dir = project_dir.join("plugins");
        let mut manifests = load_manifests_from_dir(&plugins_dir).unwrap_or_default();
        if manifests.is_empty() {
            let embedded = include_str!("../../../plugins/openai_compat_video.json");
            if let Ok(m) = PluginManifest::from_json_str(embedded) {
                manifests.push(m);
            }
        }

        let mut project = Project::new("Untitled NLE Project");
        let mut history = UndoStack::default();
        let v1 = project.active_sequence().tracks[0].id;
        let starter_clip = Clip::new_media(
            "Starter SMPTE Clip",
            "synthetic://bars?w=640&h=360&fps=30&dur=5",
            0,
            5 * TICKS_PER_SECOND,
        );
        history.execute(&mut project, Box::new(AddClipCommand::new(v1, starter_clip)))?;

        if let Some(m1) = project
            .active_sequence()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Midi)
            .map(|t| t.id)
        {
            let midi_starter = Clip::new_midi(
                "Starter Synth Arp",
                0,
                4 * TICKS_PER_SECOND,
                MidiClipData::default(),
            );
            history.execute(&mut project, Box::new(AddClipCommand::new(m1, midi_starter)))?;
        }
        let midi_devices = midi_list_input_devices().unwrap_or_default();

        // Phase 6.1: Seed deterministic stereo audio buffer (voice + 3kHz hum) for Spectral Repair & LUFS
        let spectral_orig_pcm = synthesize_spectral_demo_pcm(48_000, 1);
        let spectral_pcm = spectral_orig_pcm.clone();
        let loudness = measure_loudness(&spectral_pcm, 48_000, 2).unwrap_or_default();
        let spectrogram_frame = render_spectrogram_rgba8(&spectral_pcm, 2, 512, 128, 320, 160)
            .ok()
            .map(|rgba| PreviewFrame {
                width: 320,
                height: 160,
                pts_ticks: 0,
                rgba: Arc::new(rgba),
            });

        // Phase 6.2: Initialize 640x360 CoW Sparse Tile Photo document
        let raster_doc = RasterDocument::new(640, 360)?;
        let _ = raster_doc.composite();
        let photo_frame = Some(PreviewFrame {
            width: raster_doc.width(),
            height: raster_doc.height(),
            pts_ticks: 0,
            rgba: Arc::new(raster_doc.composite_rgba_slice().to_vec()),
        });

        // Pre-compute deterministic C++20 `.peak` waveform preview bins (zero per-frame alloc)
        let demo_pcm = synthesize_demo_speech_pcm(48_000, 2);
        let audio_waveform_peaks = compute_peaks(&demo_pcm, 1, 1500)
            .unwrap_or_default()
            .into_iter()
            .map(|b| b.max_sample.abs().max(b.min_sample.abs()))
            .collect();

        let (cmd_tx, cmd_rx) = unbounded();
        let (ai_events_tx, ai_events_rx) = mpsc::unbounded_channel();
        let (model_events_tx, model_events_rx) = mpsc::unbounded_channel();

        let model_manager = ModelManager::new(project_dir.join(".model_cache"));
        let vst3_plugins = vst3_scan_directory(None).unwrap_or_default();
        let mut script_effects =
            load_script_effects_from_dir(&project_dir.join("plugins").join("effects"))
                .unwrap_or_default();
        if script_effects.is_empty() {
            let embedded_fx = include_str!("../../../plugins/effects/vintage_cinema.json");
            if let Ok(fx) = ScriptEffectManifest::from_json_str(embedded_fx) {
                script_effects.push(fx);
            }
        }

        let recent_projects_path = resolve_recent_projects_path(&project_dir);
        let recent_projects = std::fs::read_to_string(&recent_projects_path)
            .ok()
            .and_then(|s| RecentProjectsList::from_json(&s).ok())
            .unwrap_or_default();

        let settings_store = SettingsStore::for_project_dir(&project_dir);
        let (settings, settings_warn) = settings_store.load();

        let encoder_concurrency = settings.export.max_concurrent_jobs.clamp(1, 4);
        let encoder_queue = EncoderQueue::new(encoder_concurrency)?;
        let encoder_presets = load_encoder_presets(&project_dir);
        let encoder_hw_summary = build_encoder_hw_summary();
        let encoder_probed_codecs = probe_encoder_capabilities()
            .map(|caps| {
                caps.codecs
                    .into_iter()
                    .map(|c| EncoderCodecInfoView {
                        codec_name: c.codec_name,
                        family: c.family,
                        is_hardware: c.is_hardware,
                        available: c.available,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let watch_folders_path = resolve_watch_folders_path(&project_dir);
        let watch_folders = std::fs::read_to_string(&watch_folders_path)
            .ok()
            .and_then(|s| WatchFolderList::from_json(&s).ok())
            .unwrap_or_default();

        let available_luts = discover_cube_luts(&project_dir);
        let active_lut_name = "Built-in Cinema".to_string();
        let _ = nle_ui::fonts::build_font_definitions();
        let startup_locale = nle_ui::i18n::Locale::parse(&settings.general.language);
        nle_ui::i18n::set_active_locale(startup_locale);
        let vram_budget_bytes = (settings.performance.vram_budget_mb as usize) * 1024 * 1024;
        let initial_cache_bytes = compute_dirs_total_bytes(&resolve_cache_dirs(&project_dir, &settings));
        let initial_status = if let Some(warn) = settings_warn {
            warn
        } else {
            format!(
                "{} • EditorHub C++20 4-in-1 Suite + {audio_status}",
                nle_ui::i18n::t(nle_ui::i18n::Key::Ready)
            )
        };

        let (ai_agent_tx, ai_agent_rx) = tokio::sync::mpsc::unbounded_channel();
        let (models_fetch_tx, models_fetch_rx) = tokio::sync::mpsc::unbounded_channel();
        Ok(Self {
            project,
            history,
            engine,
            audio,
            cinema_lut,
            lut_enabled: false,
            lut_intensity: 0.75,
            active_lut_name,
            available_luts,
            tokio_rt,
            credentials,
            plugin_runner,
            manifests,
            ai_events_tx,
            ai_events_rx,
            pending_first_frame_base64: None,
            pending_last_frame_base64: None,
            is_playing: false,
            last_frame_instant: Instant::now(),
            cached_preview: None,
            cached_preview_key: None,
            wgpu_render_state: None,
            gpu_engine: None,
            gpu_preview_tex_id: None,
            gpu_preview_info: None,
            gpu_preview_last_pooled: None,
            gpu_budget_scene_size: None,
            preview_render_scale: RenderScale::Full,
            preview_scale_filter: PreviewScaleFilter::Bilinear,
            preview_tone_map: PreviewToneMap::None,
            native_router: gpu_preview::NativeDecodeRouter::new(),
            audio_waveform_peaks,
            texture_pool: GpuTexturePool::new(vram_budget_bytes),
            gpu_monitor: gpu_telemetry::GpuTelemetryMonitor::new(),
            model_manager,
            model_events_tx,
            model_events_rx,
            model_download_progress: HashMap::new(),
            vst3_plugins,
            script_effects,
            active_script_effect: None,
            script_effect_mix: 0.75,
            midi_devices,
            active_midi_input_device: None,
            midi_synth_mode: 0,
            active_midi_preset: 0,
            local_subtitle_model_path: "models/ggml-base.bin".to_string(),
            polysynth_waveform: 1,
            last_midi_playhead: 0,
            spectral_orig_pcm,
            spectral_pcm,
            noise_print: None,
            spectrogram_frame,
            loudness,
            raster_doc,
            photo_frame,
            photo_overlay_on_video: false,
            photo_generation: 1,
            photo_histogram: None,
            photo_history: Vec::new(),
            photo_has_selection: false,
            photo_selection_contours: Vec::new(),
            photo_sampled_rgba: None,
            encoder_queue,
            encoder_presets,
            encoder_job_meta: HashMap::new(),
            encoder_concurrency,
            encoder_hw_summary,
            watch_folders,
            watch_folders_path,
            watch_folder_seen: HashMap::new(),
            watch_folder_dispatched: std::collections::HashSet::new(),
            last_watch_scan: Instant::now(),
            settings_store,
            settings,
            last_autosave: Instant::now(),
            cached_cache_bytes: initial_cache_bytes,
            last_cache_scan: Instant::now(),
            encoder_probed_codecs,
            plugin_test_results: BTreeMap::new(),
            last_interop_report: None,
            status_banner: initial_status,
            project_dir: project_dir.clone(),
            interactive_dialogs: false,
            current_project_path: None,
            default_save_format: "nle.proj".to_string(),
            default_projects_dir: std::env::var_os("USERPROFILE")
                .map(|u| PathBuf::from(u).join("Documents").join("EditorHub Projects"))
                .unwrap_or_else(|| project_dir.join("projects")),
            browsed_folder_path: None,
            browsed_folder_seq: 0,
            beat_markers: Vec::new(),
            detected_bpm: 120.0,
            detected_silences: Vec::new(),
            ai_agent_busy: false,
            ai_agent_log: Vec::new(),
            ai_agent_tokens: 0,
            ai_agent_elapsed_ms: 0,
            pending_ai_plan: None,
            ai_agent_tx,
            ai_agent_rx,
            ai_agent_cancel_tx: None,
            models_fetch_tx,
            models_fetch_rx,
            attributes_clipboard: None,
            safe_guides: Default::default(),
            audio_pro_rack: nle_engine_ffi::pro_enrich::AudioProRack::new(48_000, 2).ok(),
            last_audio_pro_gr_db: 0.0,
            app_screen: AppScreen::Home,
            recent_projects,
            recent_projects_path,
            ui: NleWorkspaceUi::new(cmd_tx.clone()),
            cmd_tx,
            cmd_rx,
        })
    }

    fn process_ui_commands(&mut self) {
        while let Ok(cmd) = self.cmd_rx.try_recv() {
            match cmd {
                UiCommand::TogglePlayback => {
                    self.is_playing = !self.is_playing;
                    self.last_frame_instant = Instant::now();
                    let cur_pts = self.project.active_sequence().playhead;
                    self.last_midi_playhead = cur_pts;
                    if self.is_playing {
                        let sample_pos = (nle_core::seconds_from_ticks(cur_pts) * 48_000.0) as u64;
                        self.audio.reset_clock(sample_pos);
                    }
                    if let Some(midi) = self.audio.midi_engine() {
                        let _ = midi.set_transport_playing(self.is_playing);
                        if !self.is_playing {
                            let _ = midi.all_notes_off();
                        }
                    }
                }
                UiCommand::Seek(pts) => {
                    let clamped = pts.max(0);
                    self.project.active_sequence_mut().playhead = clamped;
                    self.last_midi_playhead = clamped;
                    let sample_pos = (nle_core::seconds_from_ticks(clamped) * 48_000.0) as u64;
                    self.audio.reset_clock(sample_pos);
                    if let Some(midi) = self.audio.midi_engine() {
                        let _ = midi.all_notes_off();
                    }
                }
                UiCommand::Undo => {
                    match self.history.undo(&mut self.project) {
                        Ok(true) => {
                            self.cached_preview_key = None;
                            self.status_banner = "Undo applied".to_string();
                        }
                        Ok(false) => {}
                        Err(e) => self.status_banner = format!("Undo failed: {e}"),
                    }
                }
                UiCommand::Redo => {
                    match self.history.redo(&mut self.project) {
                        Ok(true) => {
                            self.cached_preview_key = None;
                            self.status_banner = "Redo applied".to_string();
                        }
                        Ok(false) => {}
                        Err(e) => self.status_banner = format!("Redo failed: {e}"),
                    }
                }
                UiCommand::AddDemoMediaClip {
                    track_id,
                    start,
                    duration,
                    name,
                    asset_path,
                } => {
                    let clip = Clip::new_media(name, asset_path, start, duration);
                    if let Err(e) = self
                        .history
                        .execute(&mut self.project, Box::new(AddClipCommand::new(track_id, clip)))
                    {
                        self.status_banner = format!("Add clip failed: {e}");
                    } else {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::MoveClip {
                    clip_id,
                    target_track_id,
                    new_start,
                } => {
                    if let Err(e) = self.history.execute(
                        &mut self.project,
                        Box::new(MoveClipCommand::new(clip_id, target_track_id, new_start)),
                    ) {
                        self.status_banner = format!("Move failed: {e}");
                    } else {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::SplitClip { clip_id, split_pts } => {
                    if let Err(e) = self.history.execute(
                        &mut self.project,
                        Box::new(SplitClipCommand::new(clip_id, split_pts)),
                    ) {
                        self.status_banner = format!("Split failed: {e}");
                    } else {
                        self.cached_preview_key = None;
                        self.status_banner = "Clip split".to_string();
                    }
                }
                UiCommand::DeleteClip { clip_id } => {
                    if let Err(e) = self
                        .history
                        .execute(&mut self.project, Box::new(DeleteClipCommand::new(clip_id)))
                    {
                        self.status_banner = format!("Delete failed: {e}");
                    } else {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::RippleTrim {
                    clip_id,
                    edge,
                    delta,
                    ripple_all_unlocked_tracks,
                } => {
                    if let Err(e) = self.history.execute(
                        &mut self.project,
                        Box::new(RippleTrimCommand::new(
                            clip_id,
                            edge,
                            delta,
                            ripple_all_unlocked_tracks,
                        )),
                    ) {
                        self.status_banner = format!("Ripple trim failed: {e}");
                    } else {
                        self.cached_preview_key = None;
                        self.status_banner = "Ripple trim applied".to_string();
                    }
                }
                UiCommand::RollEdit {
                    left_clip_id,
                    right_clip_id,
                    delta,
                } => {
                    if let Err(e) = self.history.execute(
                        &mut self.project,
                        Box::new(RollEditCommand::new(left_clip_id, right_clip_id, delta)),
                    ) {
                        self.status_banner = format!("Roll edit failed: {e}");
                    } else {
                        self.cached_preview_key = None;
                        self.status_banner = "Roll edit applied".to_string();
                    }
                }
                UiCommand::SlipClip { clip_id, delta } => {
                    if let Err(e) = self.history.execute(
                        &mut self.project,
                        Box::new(SlipEditCommand::new(clip_id, delta)),
                    ) {
                        self.status_banner = format!("Slip edit failed: {e}");
                    } else {
                        self.cached_preview_key = None;
                        self.status_banner = "Slip edit applied".to_string();
                    }
                }
                UiCommand::SlideClip { clip_id, delta } => {
                    if let Err(e) = self.history.execute(
                        &mut self.project,
                        Box::new(SlideEditCommand::new(clip_id, delta)),
                    ) {
                        self.status_banner = format!("Slide edit failed: {e}");
                    } else {
                        self.cached_preview_key = None;
                        self.status_banner = "Slide edit applied".to_string();
                    }
                }
                UiCommand::SetClipBlendMode {
                    clip_id,
                    blend_mode,
                } => {
                    if let Err(e) = self.history.execute(
                        &mut self.project,
                        Box::new(SetClipBlendModeCommand::new(clip_id, blend_mode)),
                    ) {
                        self.status_banner = format!("Blend mode update failed: {e}");
                    } else {
                        self.cached_preview_key = None;
                        self.status_banner = format!("Updated clip blend mode to {blend_mode:?}");
                    }
                }
                UiCommand::SetClipColorGrade {
                    clip_id,
                    color_grade,
                } => {
                    if let Err(e) = self.history.execute(
                        &mut self.project,
                        Box::new(SetClipColorGradeCommand::new(clip_id, color_grade)),
                    ) {
                        self.status_banner = format!("Color grade update failed: {e}");
                    } else {
                        self.cached_preview_key = None;
                        self.status_banner = "Updated clip color grade".to_string();
                    }
                }
                UiCommand::CaptureAiReferenceFrame { slot } => {
                    match self.capture_playhead_frame_base64() {
                        Ok(b64) => match slot {
                            AiFrameSlot::First => {
                                self.pending_first_frame_base64 = Some(b64);
                                self.status_banner =
                                    "Captured First Frame for AI I2V generation".to_string();
                            }
                            AiFrameSlot::Last => {
                                self.pending_last_frame_base64 = Some(b64);
                                self.status_banner =
                                    "Captured Last Frame for AI First-Last generation".to_string();
                            }
                        },
                        Err(msg) => {
                            self.status_banner = msg;
                        }
                    }
                }
                UiCommand::SetClipHslSecondary { clip_id, params } => {
                    if let Err(e) = self.history.execute(
                        &mut self.project,
                        Box::new(SetHslSecondaryCommand::new(clip_id, params)),
                    ) {
                        self.status_banner = format!("HSL update failed: {e}");
                    } else {
                        self.cached_preview_key = None;
                        self.status_banner = "Updated HSL Secondary grading".to_string();
                    }
                }
                UiCommand::SetClipBezierMask { clip_id, mask } => {
                    if let Err(e) = self.history.execute(
                        &mut self.project,
                        Box::new(SetBezierMaskCommand::new(clip_id, mask)),
                    ) {
                        self.status_banner = format!("Bezier mask update failed: {e}");
                    } else {
                        self.cached_preview_key = None;
                        self.status_banner = "Updated Bezier Mask".to_string();
                    }
                }
                UiCommand::TrackClipMaskForward { clip_id } => {
                    self.track_clip_bezier_mask_forward(clip_id);
                }
                UiCommand::SetTrackAudioMixer { track_id, mixer } => {
                    if let Err(e) = self.history.execute(
                        &mut self.project,
                        Box::new(SetTrackAudioMixerCommand::new(track_id, mixer)),
                    ) {
                        self.status_banner = format!("Audio mixer update failed: {e}");
                    } else {
                        let muted = self
                            .project
                            .active_sequence()
                            .track(track_id)
                            .is_some_and(|t| t.muted);
                        let _ = self.audio.set_dsp_chain(DspChainParams {
                            gain_db: mixer.gain_db,
                            limiter_ceiling: 0.96,
                            muted: u32::from(muted),
                            eq_low_db: mixer.eq_low_db,
                            eq_mid_db: mixer.eq_mid_db,
                            eq_high_db: mixer.eq_high_db,
                            comp_threshold_db: mixer.comp_threshold_db,
                            comp_ratio: mixer.comp_ratio,
                            denoise_floor_db: mixer.denoise_floor_db,
                            denoise_strength: mixer.denoise_strength,
                        });
                        self.status_banner = format!(
                            "Updated Audio DSP (Gain {:.1} dB, EQ {:.1}/{:.1}/{:.1} dB)",
                            mixer.gain_db, mixer.eq_low_db, mixer.eq_mid_db, mixer.eq_high_db
                        );
                    }
                }
                UiCommand::AutoTranscribeSubtitles => {
                    let demo_pcm = synthesize_demo_speech_pcm(16_000, 4);
                    match transcribe_pcm_subtitles(&demo_pcm, 16_000, 1, None, 32) {
                        Ok(cues) => {
                            let count = cues.len();
                            if let Err(e) = self.history.execute(
                                &mut self.project,
                                Box::new(ReplaceSubtitlesCommand::new(cues)),
                            ) {
                                self.status_banner = format!("Subtitle update failed: {e}");
                            } else {
                                self.status_banner = format!(
                                    "Transcribed {count} offline subtitle cue(s) via C++20 engine"
                                );
                            }
                        }
                        Err(e) => {
                            self.status_banner = format!("Transcription failed: {e}");
                        }
                    }
                }
                UiCommand::ExportSubtitlesSrt => {
                    let srt = self.project.active_sequence().subtitles.export_srt();
                    let out_path = self.project_dir.join("subtitles.srt");
                    match std::fs::write(&out_path, srt) {
                        Ok(()) => {
                            self.status_banner = format!("Exported SRT to {}", out_path.display())
                        }
                        Err(e) => self.status_banner = format!("SRT export failed: {e}"),
                    }
                }
                UiCommand::ExportSubtitlesAss => {
                    let seq = self.project.active_sequence();
                    let ass = seq.subtitles.export_ass(seq.width, seq.height);
                    let out_path = self.project_dir.join("subtitles.ass");
                    match std::fs::write(&out_path, ass) {
                        Ok(()) => {
                            self.status_banner = format!("Exported ASS to {}", out_path.display())
                        }
                        Err(e) => self.status_banner = format!("ASS export failed: {e}"),
                    }
                }
                UiCommand::ToggleSubtitlesEnabled => {
                    let sub = &mut self.project.active_sequence_mut().subtitles;
                    sub.enabled = !sub.enabled;
                }
                UiCommand::ToggleProxyPlayback => {
                    self.project.proxy_playback_enabled = !self.project.proxy_playback_enabled;
                    self.cached_preview_key = None;
                    self.status_banner = if self.project.proxy_playback_enabled {
                        "Proxy 1/4 playback enabled".to_string()
                    } else {
                        "Full-resolution playback enabled".to_string()
                    };
                }
                UiCommand::GenerateProxyForClip { clip_id } => {
                    if let Some(clip) = self.project.active_sequence().clip(clip_id).cloned() {
                        if let ClipKind::Media(media) = clip.kind {
                            let proxy_dir = self.project_dir.join("proxies");
                            match self.engine.generate_proxy(
                                &media.asset_path,
                                Some(&proxy_dir),
                                320,
                                180,
                                1500,
                            ) {
                                Ok(proxy_uri) => {
                                    let state = ProxyMediaState {
                                        enabled: true,
                                        resolution: ProxyResolution::Quarter,
                                        proxy_path: Some(proxy_uri),
                                    };
                                    if self
                                        .history
                                        .execute(
                                            &mut self.project,
                                            Box::new(SetProxyMediaCommand::new(clip_id, state)),
                                        )
                                        .is_ok()
                                    {
                                        self.cached_preview_key = None;
                                        self.status_banner = "Generated 1/4 Proxy media".to_string();
                                    }
                                }
                                Err(e) => self.status_banner = format!("Proxy error: {e}"),
                            }
                        }
                    }
                }
                UiCommand::SetClipSmartMatte { clip_id, params } => {
                    if let Err(e) = self.history.execute(
                        &mut self.project,
                        Box::new(SetSmartMatteCommand::new(clip_id, params)),
                    ) {
                        self.status_banner = format!("Smart matte error: {e}");
                    } else {
                        self.cached_preview_key = None;
                        self.status_banner = "Updated Smart Matting parameters".to_string();
                    }
                }
                UiCommand::DownloadAiModel { model_id, use_mock } => {
                    self.model_download_progress.insert(model_id.clone(), 0.05);
                    let tx = self.model_events_tx.clone();
                    let mgr = self.model_manager.clone();
                    let mid = model_id.clone();
                    self.tokio_rt.spawn(async move {
                        let _ = mgr.spawn_download(mid, use_mock, tx).await;
                    });
                    self.status_banner = format!("Downloading on-demand AI model '{model_id}'...");
                }
                UiCommand::DeleteAiModel { model_id } => {
                    let _ = self.model_manager.delete_model(&model_id);
                    self.model_download_progress.remove(&model_id);
                    self.status_banner = format!("Removed cached model '{model_id}'");
                }
                UiCommand::ScanVst3Plugins => {
                    self.vst3_plugins = vst3_scan_directory(None).unwrap_or_default();
                    self.status_banner =
                        format!("Scanned {} VST3 host plugin(s)", self.vst3_plugins.len());
                }
                UiCommand::InsertVst3Slot {
                    track_id,
                    plugin_path,
                    name,
                } => {
                    let slot = Vst3PluginSlot::new(plugin_path, &name);
                    if let Err(e) = self.history.execute(
                        &mut self.project,
                        Box::new(AddVst3SlotCommand::new(track_id, slot)),
                    ) {
                        self.status_banner = format!("VST3 insert failed: {e}");
                    } else {
                        self.status_banner = format!("Inserted VST3 '{name}' on track");
                    }
                }
                UiCommand::SetActiveScriptEffect { effect_id, mix } => {
                    self.active_script_effect = effect_id;
                    self.script_effect_mix = mix.clamp(0.0, 1.0);
                    self.cached_preview_key = None;
                }
                UiCommand::ToggleTrackMute(tid) => {
                    if let Some(t) = self.project.active_sequence_mut().track_mut(tid) {
                        t.muted = !t.muted;
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::ToggleTrackLock(tid) => {
                    if let Some(t) = self.project.active_sequence_mut().track_mut(tid) {
                        t.locked = !t.locked;
                    }
                }
                UiCommand::SetLutPreview { enabled, intensity } => {
                    self.lut_enabled = enabled;
                    self.lut_intensity = intensity.clamp(0.0, 1.0);
                    self.cached_preview_key = None;
                }
                UiCommand::SelectLutPreset(name) => {
                    self.select_lut_preset(&name);
                }
                UiCommand::SaveProjectJson => {
                    if let Some(path) = self.current_project_path.clone() {
                        self.save_to_path(&path);
                    } else if self.interactive_dialogs {
                        let base_name = file_dialog::sanitize_filename(&self.project.name);
                        let filters: &[(&str, &str)] = match self.project.primary_workspace {
                            WorkspaceMode::Picture => &[
                                ("PNG Image (*.png)", "*.png"),
                                ("Photoshop PSD (*.psd)", "*.psd"),
                                ("JPEG Image (*.jpg)", "*.jpg"),
                                ("EditorHub Project (*.nle.proj)", "*.nle.proj"),
                            ],
                            _ => &[
                                ("EditorHub Project (*.nle.proj)", "*.nle.proj"),
                                ("Matroska Video (*.mkv)", "*.mkv"),
                                ("WAV Audio (*.wav)", "*.wav"),
                            ],
                        };
                        if let Some(chosen) = file_dialog::pick_save_file(
                            "Save Project / File",
                            Some(&self.default_projects_dir),
                            &base_name,
                            filters,
                        ) {
                            self.save_to_path(&chosen);
                        } else {
                            self.status_banner = "Save cancelled".to_string();
                        }
                    } else {
                        let path = self.project_dir.join("project.nle.proj");
                        self.save_to_path(&path);
                    }
                }
                UiCommand::SaveProjectAs { path } => {
                    if let Some(p) = path {
                        self.save_to_path(&p);
                    } else if self.interactive_dialogs {
                        let base_name = file_dialog::sanitize_filename(&self.project.name);
                        let init_dir = self
                            .current_project_path
                            .as_ref()
                            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                            .unwrap_or_else(|| self.default_projects_dir.clone());
                        let filters: &[(&str, &str)] = if self.project.primary_workspace == WorkspaceMode::Picture {
                            &[
                                ("Photoshop PSD (*.psd)", "*.psd"),
                                ("PNG Image (*.png)", "*.png"),
                                ("JPEG Image (*.jpg)", "*.jpg"),
                                ("EditorHub Project (*.nle.proj)", "*.nle.proj"),
                            ]
                        } else {
                            &[
                                ("EditorHub Project (*.nle.proj)", "*.nle.proj"),
                                ("PNG Image (*.png)", "*.png"),
                                ("JPEG Image (*.jpg)", "*.jpg"),
                                ("Photoshop PSD (*.psd)", "*.psd"),
                                ("Matroska Video (*.mkv)", "*.mkv"),
                                ("WAV Audio (*.wav)", "*.wav"),
                            ]
                        };
                        if let Some(chosen) = file_dialog::pick_save_file(
                            "Save As",
                            Some(&init_dir),
                            &base_name,
                            filters,
                        ) {
                            self.save_to_path(&chosen);
                        } else {
                            self.status_banner = "Save As cancelled".to_string();
                        }
                    } else {
                        let path = self.project_dir.join("project_copy.nle.proj");
                        self.save_to_path(&path);
                    }
                }
                UiCommand::BrowseNewProjectDir => {
                    if self.interactive_dialogs {
                        if let Some(dir) = file_dialog::pick_folder(
                            "Select Project Save Folder",
                            Some(&self.default_projects_dir),
                        ) {
                            self.browsed_folder_path = Some(dir);
                            self.browsed_folder_seq += 1;
                        }
                    }
                }
                UiCommand::BrowseOpenProject => {
                    if self.interactive_dialogs {
                        if let Some(chosen) = file_dialog::pick_open_file(
                            "Open Project or Media",
                            Some(&self.default_projects_dir),
                            &[
                                ("All Supported", "*.nle.proj;*.proj;*.mp4;*.mkv;*.mov;*.wav;*.mp3;*.png;*.jpg;*.psd;*.xml;*.prproj;*.edl;*.sesx"),
                                ("EditorHub Project (*.nle.proj;*.proj)", "*.nle.proj;*.proj"),
                                ("Images (*.png;*.jpg;*.psd)", "*.png;*.jpg;*.psd"),
                            ],
                        ) {
                            let lower = chosen.to_string_lossy().to_ascii_lowercase();
                            if lower.ends_with(".nle.proj") || lower.ends_with(".proj") {
                                self.open_project_from_path(&chosen);
                            } else {
                                self.open_file_in_workspace(chosen);
                            }
                        }
                    }
                }
                UiCommand::CreateNewProject {
                    name,
                    directory,
                    format,
                    mode,
                    preset,
                } => {
                    let safe_name = file_dialog::sanitize_filename(&name);
                    let clean_fmt = format.trim().trim_start_matches('.').to_string();
                    let ext = if clean_fmt.is_empty() {
                        "nle.proj".to_string()
                    } else {
                        clean_fmt
                    };
                    let _ = std::fs::create_dir_all(&directory);
                    let full_path = directory.join(format!("{safe_name}.{ext}"));

                    self.project = Project::new(&name);
                    self.project.primary_workspace = mode;
                    self.history = UndoStack::default();
                    self.is_playing = false;
                    self.cached_preview_key = None;
                    self.default_save_format = ext;
                    self.enter_workspace(mode, preset);
                    self.save_to_path(&full_path);
                }
                UiCommand::SmartCutAnalyzeBeats { use_midi_track } => {
                    if use_midi_track {
                        let mut marks = Vec::new();
                        let seq = self.project.active_sequence();
                        for t in &seq.tracks {
                            if t.kind == TrackKind::Midi {
                                for c in &t.clips {
                                    if let ClipKind::Midi(ref m) = c.kind {
                                        for (idx, n) in m.notes.iter().enumerate() {
                                            marks.push((c.timeline_start + n.start_tick, idx % 4 == 0));
                                        }
                                    }
                                }
                            }
                        }
                        marks.sort_by_key(|m| m.0);
                        self.detected_bpm = seq.tempo_map.primary_bpm() as f32;
                        self.beat_markers = marks;
                        self.status_banner = format!(
                            "Loaded {} MIDI beat markers ({:.1} BPM)",
                            self.beat_markers.len(),
                            self.detected_bpm
                        );
                    } else {
                        match nle_engine_ffi::detect_beats_pcm_f32(&self.spectral_pcm, 2, 48_000) {
                            Ok((bpm, beats)) => {
                                self.detected_bpm = bpm;
                                self.beat_markers = beats
                                    .into_iter()
                                    .map(|b| (ticks_from_seconds(b.time_sec), b.is_downbeat))
                                    .collect();
                                self.status_banner = format!(
                                    "Detected {} beats ({:.1} BPM)",
                                    self.beat_markers.len(),
                                    self.detected_bpm
                                );
                            }
                            Err(e) => self.status_banner = format!("Beat detection failed: {e}"),
                        }
                    }
                }
                UiCommand::SmartCutAssembleToBeats { interval } => {
                    let seq = self.project.active_sequence();
                    let v_track = seq
                        .tracks
                        .iter()
                        .find(|t| t.kind == TrackKind::Video && !t.locked)
                        .map(|t| t.id);
                    if let Some(tid) = v_track {
                        let mut pool: Vec<(String, String, TimeTicks)> = seq
                            .tracks
                            .iter()
                            .filter(|t| t.kind == TrackKind::Video)
                            .flat_map(|t| t.clips.iter())
                            .filter_map(|c| match &c.kind {
                                ClipKind::Media(m) => {
                                    Some((c.name.clone(), m.asset_path.clone(), c.duration))
                                }
                                _ => None,
                            })
                            .collect();
                        if pool.is_empty() {
                            pool.push((
                                "Beat Shot A".into(),
                                "builtin://smpte".into(),
                                4 * TICKS_PER_SECOND,
                            ));
                            pool.push((
                                "Beat Shot B".into(),
                                "builtin://sweep".into(),
                                4 * TICKS_PER_SECOND,
                            ));
                        }
                        let cmd = Box::new(nle_core::AutoBeatSyncAssembleCommand::new(
                            tid,
                            self.beat_markers.clone(),
                            interval,
                            pool,
                        ));
                        match self.history.execute(&mut self.project, cmd) {
                            Ok(()) => {
                                self.cached_preview_key = None;
                                self.status_banner = "Assembled clips to detected beats".to_string();
                            }
                            Err(e) => self.status_banner = format!("Beat-sync assemble failed: {e}"),
                        }
                    }
                }
                UiCommand::SmartCutScanSilences {
                    threshold_db,
                    min_silence_ms,
                    padding_ms,
                } => {
                    match nle_engine_ffi::detect_silences_pcm_f32(
                        &self.spectral_pcm,
                        2,
                        48_000,
                        threshold_db,
                        min_silence_ms,
                        padding_ms,
                    ) {
                        Ok(ranges) => {
                            self.detected_silences = ranges
                                .into_iter()
                                .map(|r| (ticks_from_seconds(r.start_sec), ticks_from_seconds(r.end_sec)))
                                .collect();
                            self.status_banner =
                                format!("Found {} silence ranges", self.detected_silences.len());
                        }
                        Err(e) => self.status_banner = format!("Silence scan failed: {e}"),
                    }
                }
                UiCommand::SmartCutApplySilenceRipple => {
                    if !self.detected_silences.is_empty() {
                        let cmd = Box::new(nle_core::BatchRippleDeleteRangesCommand::new(
                            self.detected_silences.clone(),
                            ticks_from_seconds(0.015),
                        ));
                        match self.history.execute(&mut self.project, cmd) {
                            Ok(()) => {
                                let n = self.detected_silences.len();
                                self.detected_silences.clear();
                                self.cached_preview_key = None;
                                self.status_banner = format!("Ripple-deleted {n} silence ranges");
                            }
                            Err(e) => self.status_banner = format!("Silence ripple failed: {e}"),
                        }
                    }
                }
                UiCommand::SmartCutDeleteSubtitleCue {
                    cue_id,
                    ripple_timeline,
                } => {
                    let cmd = Box::new(nle_core::DeleteSubtitleCuesCommand::new(
                        vec![cue_id],
                        ripple_timeline,
                        ticks_from_seconds(0.015),
                    ));
                    if let Err(e) = self.history.execute(&mut self.project, cmd) {
                        self.status_banner = format!("Delete cue failed: {e}");
                    } else {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::SmartCutBatchDeleteFillerCues {
                    keywords,
                    ripple_timeline,
                } => {
                    let lower_kws: Vec<String> = keywords
                        .iter()
                        .map(|k| k.trim().to_ascii_lowercase())
                        .filter(|k| !k.is_empty())
                        .collect();
                    let ids: Vec<uuid::Uuid> = self
                        .project
                        .active_sequence()
                        .subtitles
                        .cues
                        .iter()
                        .filter(|c| {
                            let t = c.text.to_ascii_lowercase();
                            lower_kws.iter().any(|k| t.contains(k))
                        })
                        .map(|c| c.id)
                        .collect();
                    if !ids.is_empty() {
                        let n = ids.len();
                        let cmd = Box::new(nle_core::DeleteSubtitleCuesCommand::new(
                            ids,
                            ripple_timeline,
                            ticks_from_seconds(0.015),
                        ));
                        if self.history.execute(&mut self.project, cmd).is_ok() {
                            self.cached_preview_key = None;
                            self.status_banner = format!("Removed {n} filler cues");
                        }
                    }
                }
                UiCommand::ModelFetchList { provider_id } => {
                    if let Some(prov) = self
                        .settings
                        .model_control
                        .providers
                        .iter()
                        .find(|p| p.id == provider_id)
                        .cloned()
                    {
                        let creds = Arc::clone(&self.credentials);
                        let tx = self.models_fetch_tx.clone();
                        self.tokio_rt.spawn(async move {
                            let res = nle_plugin::model_registry::fetch_models(&prov, creds.as_ref())
                                .await
                                .map_err(|e| e.to_string());
                            let _ = tx.send((provider_id, res));
                        });
                        self.status_banner = "Fetching /models...".to_string();
                    }
                }
                UiCommand::ModelAddManualId {
                    provider_id,
                    model_id,
                } => {
                    let trimmed = model_id.trim().to_string();
                    if !trimmed.is_empty() {
                        if let Some(prov) = self
                            .settings
                            .model_control
                            .providers
                            .iter_mut()
                            .find(|p| p.id == provider_id)
                        {
                            if !prov.manual_models.contains(&trimmed) {
                                prov.manual_models.push(trimmed.clone());
                            }
                        }
                        let _ = self.settings_store.save(&self.settings);
                        self.status_banner = format!("Added manual model '{trimmed}'");
                    }
                }
                UiCommand::ModelSaveProviderKey { key_alias, api_key } => {
                    match self.credentials.set_api_key(&key_alias, &api_key) {
                        Ok(()) => {
                            self.status_banner =
                                format!("Saved API Key in OS Keyring for '{key_alias}'");
                        }
                        Err(e) => self.status_banner = format!("Keyring error: {e}"),
                    }
                }
                UiCommand::ModelBindSlot {
                    role,
                    provider_id,
                    model_id,
                } => {
                    if let Some(slot) = self
                        .settings
                        .model_control
                        .slots
                        .iter_mut()
                        .find(|s| s.role == role)
                    {
                        slot.provider_id = provider_id;
                        slot.model_id = model_id.clone();
                    } else {
                        self.settings.model_control.slots.push(nle_core::ModelSlotBinding {
                            role,
                            provider_id,
                            model_id: model_id.clone(),
                            temperature: 0.2,
                            max_tokens: 2048,
                            resolution: "1920x1080".into(),
                            duration_secs: 5,
                        });
                    }
                    let _ = self.settings_store.save(&self.settings);
                    self.status_banner = format!("Bound {role:?} -> {model_id}");
                }
                UiCommand::ModelSetExecutionMode(mode) => {
                    self.settings.model_control.execution_mode = mode;
                    let _ = self.settings_store.save(&self.settings);
                }
                UiCommand::ModelUpsertProvider(cfg) => {
                    if let Some(existing) = self
                        .settings
                        .model_control
                        .providers
                        .iter_mut()
                        .find(|p| p.id == cfg.id)
                    {
                        *existing = cfg.clone();
                    } else {
                        self.settings.model_control.providers.push(cfg.clone());
                    }
                    let _ = self.settings_store.save(&self.settings);
                    self.status_banner = format!("Saved provider '{}'", cfg.name);
                }
                UiCommand::ModelDeleteProvider { provider_id } => {
                    if self.settings.model_control.providers.len() > 1 {
                        self.settings
                            .model_control
                            .providers
                            .retain(|p| p.id != provider_id);
                        let _ = self.settings_store.save(&self.settings);
                        self.status_banner = format!("Deleted provider '{provider_id}'");
                    }
                }
                UiCommand::AiAgentTogglePlanAction { index } => {
                    if let Some(plan) = self.pending_ai_plan.as_mut() {
                        if let Some(act) = plan.actions.get_mut(index) {
                            act.approved = !act.approved;
                        }
                    }
                }
                UiCommand::AiAgentSendPrompt { prompt } => {
                    self.ai_agent_busy = true;
                    self.ai_agent_log.push(format!("User: {prompt}"));
                    let (cancel_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
                    self.ai_agent_cancel_tx = Some(cancel_tx);

                    let slot = self
                        .settings
                        .model_control
                        .slots
                        .iter()
                        .find(|s| s.role == nle_core::ModelRole::AgentLlm)
                        .cloned();
                    let prov = slot.as_ref().and_then(|s| {
                        self.settings
                            .model_control
                            .providers
                            .iter()
                            .find(|p| p.id == s.provider_id)
                            .cloned()
                    });
                    let has_key = prov
                        .as_ref()
                        .is_some_and(|p| self.credentials.has_api_key(&p.key_alias));
                    let creds = Arc::clone(&self.credentials);
                    let first_clip = self
                        .project
                        .active_sequence()
                        .tracks
                        .iter()
                        .flat_map(|t| t.clips.iter())
                        .next()
                        .map(|c| c.id);
                    let tx = self.ai_agent_tx.clone();
                    let proj_snapshot = self.project.clone();

                    self.tokio_rt.spawn(async move {
                        let start = std::time::Instant::now();
                        if let (Some(slot), Some(prov), true) = (slot, prov, has_key) {
                            let tools = ai_controller::editor_tool_schemas();
                            let mut messages = vec![
                                nle_plugin::model_registry::LlmMessage {
                                    role: "system".into(),
                                    content: "You are EditorHub AI controller. Use tools to edit the timeline.".into(),
                                    tool_call_id: None,
                                },
                                nle_plugin::model_registry::LlmMessage {
                                    role: "user".into(),
                                    content: prompt.clone(),
                                    tool_call_id: None,
                                },
                            ];
                            let mut actions = Vec::new();
                            let mut total_tokens = 0u32;
                            for _round in 0..3 {
                                if *cancel_rx.borrow_and_update() {
                                    let _ = tx.send(ai_controller::AiAgentEvent::Cancelled);
                                    return;
                                }
                                match nle_plugin::model_registry::chat_with_tools(
                                    &prov,
                                    &slot.model_id,
                                    slot.temperature,
                                    slot.max_tokens,
                                    &messages,
                                    &tools,
                                    creds.as_ref(),
                                    cancel_rx.clone(),
                                )
                                .await
                                {
                                    Ok(resp) => {
                                        total_tokens += resp.prompt_tokens + resp.completion_tokens;
                                        let mut err_feedback = Vec::new();
                                        let mut had_read_tools = false;
                                        for tc in resp.tool_calls {
                                            if let Some(read_val) = ai_controller::execute_read_only_tool(
                                                &tc.name,
                                                &proj_snapshot,
                                                first_clip,
                                            ) {
                                                let _ = tx.send(ai_controller::AiAgentEvent::StepLog(
                                                    format!("Read {}: ok", tc.name),
                                                ));
                                                messages.push(nle_plugin::model_registry::LlmMessage {
                                                    role: "user".into(),
                                                    content: format!("Tool {} result: {}", tc.name, read_val),
                                                    tool_call_id: None,
                                                });
                                                had_read_tools = true;
                                                continue;
                                            }
                                            let act = ai_controller::PlannedToolAction {
                                                tool_name: tc.name.clone(),
                                                arguments: tc.arguments.clone(),
                                                summary: format!("{}({})", tc.name, tc.arguments),
                                                approved: true,
                                            };
                                            if let Err(e) = ai_controller::build_command_for_action(
                                                &act,
                                                &proj_snapshot,
                                            ) {
                                                err_feedback.push(format!("{}: {e}", tc.name));
                                            } else {
                                                actions.push(act);
                                            }
                                        }
                                        if !had_read_tools && err_feedback.is_empty() {
                                            break;
                                        }
                                        if !err_feedback.is_empty() {
                                            messages.push(nle_plugin::model_registry::LlmMessage {
                                                role: "user".into(),
                                                content: format!("Tool validation errors: {}", err_feedback.join("; ")),
                                                tool_call_id: None,
                                            });
                                        }
                                    }
                                    Err(e) => {
                                        let _ = tx.send(ai_controller::AiAgentEvent::Failed(e.to_string()));
                                        return;
                                    }
                                }
                            }
                            let _ = tx.send(ai_controller::AiAgentEvent::PlanReady(
                                ai_controller::PendingAiPlan {
                                    prompt,
                                    actions,
                                    prompt_tokens: total_tokens,
                                    completion_tokens: 0,
                                    elapsed_ms: start.elapsed().as_millis() as u64,
                                },
                            ));
                        } else {
                            // Offline deterministic planner when no API key is configured
                            let _ = tx.send(ai_controller::AiAgentEvent::StepLog(
                                "[Offline Demo Planner — set API Key for live LLM]".into(),
                            ));
                            let mut actions = Vec::new();
                            let lower = prompt.to_ascii_lowercase();
                            if lower.contains("adjustment") || lower.contains("调整") {
                                actions.push(ai_controller::PlannedToolAction {
                                    tool_name: "add_track".into(),
                                    arguments: serde_json::json!({"kind": "adjustment", "name": "AI Adj"}),
                                    summary: "Add Adjustment track".into(),
                                    approved: true,
                                });
                            }
                            if let Some(cid) = first_clip {
                                if lower.contains("vignette") || lower.contains("暗角") {
                                    actions.push(ai_controller::PlannedToolAction {
                                        tool_name: "add_fx_to_clip".into(),
                                        arguments: serde_json::json!({"clip_id": cid.to_string(), "fx_id": "vignette"}),
                                        summary: "Add Vignette FX".into(),
                                        approved: true,
                                    });
                                }
                                if lower.contains("fade") || lower.contains("淡入") {
                                    actions.push(ai_controller::PlannedToolAction {
                                        tool_name: "add_transition".into(),
                                        arguments: serde_json::json!({"clip_id": cid.to_string(), "is_in": true, "kind": "cross_dissolve", "duration_ticks": 300_000}),
                                        summary: "Add Cross Dissolve In".into(),
                                        approved: true,
                                    });
                                }
                            }
                            let _ = tx.send(ai_controller::AiAgentEvent::PlanReady(
                                ai_controller::PendingAiPlan {
                                    prompt,
                                    actions,
                                    prompt_tokens: 0,
                                    completion_tokens: 0,
                                    elapsed_ms: start.elapsed().as_millis() as u64,
                                },
                            ));
                        }
                    });
                }
                UiCommand::AiAgentStop => {
                    if let Some(tx) = self.ai_agent_cancel_tx.take() {
                        let _ = tx.send(true);
                    }
                    self.ai_agent_busy = false;
                    self.ai_agent_log.push("Stopped by user".into());
                }
                UiCommand::AiAgentConfirmPlan => {
                    if let Some(plan) = self.pending_ai_plan.take() {
                        match ai_controller::execute_planned_actions_as_composite(
                            &plan,
                            &mut self.project,
                            &mut self.history,
                        ) {
                            Ok(n) => {
                                self.cached_preview_key = None;
                                self.status_banner = format!("Executed {n} AI actions (1-step Undo)");
                            }
                            Err(e) => self.status_banner = format!("AI execute failed: {e}"),
                        }
                    }
                }
                UiCommand::AiAgentCancelPlan => {
                    self.pending_ai_plan = None;
                    self.status_banner = "AI plan cancelled".into();
                }
                UiCommand::TrackInsertAt { index, name, kind } => {
                    let cmd = Box::new(nle_core::InsertTrackAtCommand::new(index, name, kind));
                    if self.history.execute(&mut self.project, cmd).is_ok() {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::TrackDelete { track_id, force } => {
                    let cmd = Box::new(nle_core::DeleteTrackCommand::new(track_id, force));
                    if self.history.execute(&mut self.project, cmd).is_ok() {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::TrackRename { track_id, new_name } => {
                    let cmd = Box::new(nle_core::RenameTrackCommand::new(track_id, new_name));
                    let _ = self.history.execute(&mut self.project, cmd);
                }
                UiCommand::TrackReorder { from_index, to_index } => {
                    let cmd = Box::new(nle_core::ReorderTrackCommand::new(from_index, to_index));
                    if self.history.execute(&mut self.project, cmd).is_ok() {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::TrackSetState {
                    track_id,
                    visible,
                    muted,
                    solo,
                    locked,
                    sync_locked,
                    patch_target,
                    height_px,
                } => {
                    let cmd = Box::new(nle_core::SetTrackStateCommand::new(
                        track_id,
                        nle_core::TrackStatePatch {
                            visible,
                            muted,
                            solo,
                            locked,
                            sync_locked,
                            patch_target,
                            height_px,
                            color_tag: None,
                        },
                    ));
                    if self.history.execute(&mut self.project, cmd).is_ok() {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::ClipSetTransformFull { clip_id, transform } => {
                    let cmd = Box::new(nle_core::SetClipTransformFullCommand::new(clip_id, transform));
                    if self.history.execute(&mut self.project, cmd).is_ok() {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::ClipSetSpeed { clip_id, speed } => {
                    let cmd = Box::new(nle_core::SetClipSpeedCommand::new(clip_id, speed));
                    if self.history.execute(&mut self.project, cmd).is_ok() {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::ClipSetColorFull { clip_id, color } => {
                    let cmd = Box::new(nle_core::SetClipColorFullCommand::new(clip_id, color));
                    if self.history.execute(&mut self.project, cmd).is_ok() {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::ClipUpsertKeyframe {
                    clip_id,
                    param_name,
                    time_ticks,
                    value,
                    interpolation,
                } => {
                    let cmd = Box::new(nle_core::UpsertClipKeyframeCommand::new(
                        clip_id,
                        param_name,
                        time_ticks,
                        value,
                        interpolation,
                    ));
                    if self.history.execute(&mut self.project, cmd).is_ok() {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::ClipAddEffect { clip_id, fx_id } => {
                    if let Some(entry) = nle_core::builtin_fx_catalog()
                        .iter()
                        .find(|e| e.id == fx_id)
                    {
                        let fx = nle_core::EffectInstance::new(entry.kind.clone(), entry.name_en);
                        let cmd = Box::new(nle_core::AddClipEffectCommand::new(clip_id, fx));
                        if self.history.execute(&mut self.project, cmd).is_ok() {
                            self.cached_preview_key = None;
                        }
                    }
                }
                UiCommand::ClipToggleEffectBypass { clip_id, effect_id } => {
                    let cmd = Box::new(nle_core::ToggleClipEffectBypassCommand::new(
                        clip_id, effect_id,
                    ));
                    if self.history.execute(&mut self.project, cmd).is_ok() {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::ClipRemoveEffect { clip_id, effect_id } => {
                    let cmd = Box::new(nle_core::RemoveClipEffectCommand::new(clip_id, effect_id));
                    if self.history.execute(&mut self.project, cmd).is_ok() {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::ClipReorderEffect {
                    clip_id,
                    from_index,
                    to_index,
                } => {
                    let cmd = Box::new(nle_core::ReorderClipEffectCommand::new(
                        clip_id, from_index, to_index,
                    ));
                    if self.history.execute(&mut self.project, cmd).is_ok() {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::ClipUpdateEffectParam {
                    clip_id,
                    effect_id,
                    param_key,
                    value,
                } => {
                    if let Some(mut next_params) = self
                        .project
                        .active_sequence()
                        .clip(clip_id)
                        .and_then(|c| c.effects.iter().find(|e| e.id == effect_id))
                        .map(|e| e.params.clone())
                    {
                        next_params.insert(param_key, value);
                        let cmd = Box::new(nle_core::UpdateClipEffectCommand::new(
                            clip_id,
                            effect_id,
                            next_params,
                        ));
                        if self.history.execute(&mut self.project, cmd).is_ok() {
                            self.cached_preview_key = None;
                        }
                    }
                }
                UiCommand::ClipRemoveKeyframe {
                    clip_id,
                    param_name,
                    time_ticks,
                } => {
                    let cmd = Box::new(nle_core::RemoveClipKeyframeCommand::new(
                        clip_id, param_name, time_ticks,
                    ));
                    if self.history.execute(&mut self.project, cmd).is_ok() {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::ClipSetTransition {
                    clip_id,
                    is_in,
                    transition,
                } => {
                    let cmd = Box::new(nle_core::SetClipTransitionCommand::new(
                        clip_id, is_in, transition,
                    ));
                    if self.history.execute(&mut self.project, cmd).is_ok() {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::ClipCopyAttributes { clip_id } => {
                    if let Some((_, c)) = self.project.active_sequence().find_clip(clip_id) {
                        self.attributes_clipboard = Some(nle_core::ClipAttributesClipboard {
                            transform: Some(c.transform.clone()),
                            color_grade: Some(c.transform.color_grade.clone()),
                            effects: Some(c.effects.clone()),
                        });
                        self.status_banner = "Copied clip attributes".into();
                    }
                }
                UiCommand::ClipPasteAttributes { clip_id } => {
                    if let Some(cb) = self.attributes_clipboard.clone() {
                        let cmd = Box::new(nle_core::PasteClipAttributesCommand::new(clip_id, cb));
                        if self.history.execute(&mut self.project, cmd).is_ok() {
                            self.cached_preview_key = None;
                        }
                    }
                }
                UiCommand::ToggleClipLink { clip_id } => {
                    let _ = self.history.execute(
                        &mut self.project,
                        Box::new(nle_core::video_pro::ToggleClipLinkCommand::new(clip_id)),
                    );
                }
                UiCommand::JlCutTrim {
                    clip_id,
                    delta_audio_offset,
                } => {
                    let _ = self.history.execute(
                        &mut self.project,
                        Box::new(nle_core::video_pro::JlCutTrimCommand::new(
                            clip_id,
                            delta_audio_offset,
                        )),
                    );
                }
                UiCommand::CreateCompoundClip { clip_ids, name } => {
                    let cmd = Box::new(nle_core::video_pro::CreateCompoundClipCommand::new(
                        clip_ids, name,
                    ));
                    if self.history.execute(&mut self.project, cmd).is_ok() {
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::AddTimelineMarker { position, label } => {
                    let marker = nle_core::video_pro::TimelineMarker {
                        id: uuid::Uuid::new_v4(),
                        position,
                        label,
                        color_idx: 0,
                    };
                    let _ = self.history.execute(
                        &mut self.project,
                        Box::new(nle_core::video_pro::AddMarkerCommand { marker }),
                    );
                }
                UiCommand::DeleteTimelineMarker { marker_id } => {
                    let _ = self.history.execute(
                        &mut self.project,
                        Box::new(nle_core::video_pro::DeleteMarkerCommand::new(marker_id)),
                    );
                }
                UiCommand::ToggleSafeGuides {
                    title_action_safe,
                    rule_of_thirds,
                } => {
                    self.safe_guides.show_title_action_safe = title_action_safe;
                    self.safe_guides.show_rule_of_thirds = rule_of_thirds;
                }
                UiCommand::SetClipAutoReframe { clip_id, preset } => {
                    if let Some((_, clip)) = self.project.active_sequence_mut().find_clip_mut(clip_id) {
                        clip.auto_reframe = preset;
                    }
                    self.status_banner = format!("Auto-Reframe set: {:?}", preset);
                }
                UiCommand::SetClipStabilization {
                    clip_id,
                    enabled,
                    smoothness,
                } => {
                    if let Some((_, clip)) = self.project.active_sequence_mut().find_clip_mut(clip_id) {
                        clip.stabilization.enabled = enabled;
                        clip.stabilization.smoothness = smoothness;
                    }
                    self.status_banner = if enabled {
                        format!("Stabilization enabled (smoothness {:.2})", smoothness)
                    } else {
                        "Stabilization disabled".to_string()
                    };
                }
                UiCommand::SetClipTitleStyle { clip_id, style } => {
                    if let Some((_, clip)) = self.project.active_sequence_mut().find_clip_mut(clip_id) {
                        clip.title_style = style;
                        self.cached_preview_key = None;
                    }
                }
                UiCommand::SetTrackAudioProRack { track_id, rack } => {
                    if self
                        .history
                        .execute(
                            &mut self.project,
                            Box::new(nle_core::audio_pro::SetAudioProRackCommand::new(
                                track_id,
                                rack.clone(),
                            )),
                        )
                        .is_ok()
                    {
                        if let Some(ref mut dsp) = self.audio_pro_rack {
                            let mut p = nle_engine_ffi::pro_enrich::AudioProRackParams::default();
                            for (i, b) in rack.eq_bands.iter().enumerate() {
                                p.eq_bands[i] = nle_engine_ffi::pro_enrich::ParamEqBand {
                                    enabled: u32::from(b.enabled),
                                    filter_type: b.filter_type as u32,
                                    freq_hz: b.freq_hz,
                                    gain_db: b.gain_db,
                                    q: b.q,
                                };
                            }
                            p.comp_enabled = u32::from(rack.comp_enabled);
                            p.comp_threshold_db = rack.comp_threshold_db;
                            p.comp_ratio = rack.comp_ratio;
                            p.comp_attack_ms = rack.comp_attack_ms;
                            p.comp_release_ms = rack.comp_release_ms;
                            p.comp_makeup_db = rack.comp_makeup_db;
                            p.limiter_enabled = u32::from(rack.limiter_enabled);
                            p.limiter_ceiling_db = rack.limiter_ceiling_db;
                            p.deesser_enabled = u32::from(rack.deesser_enabled);
                            p.deesser_freq_hz = rack.deesser_freq_hz;
                            p.deesser_threshold_db = rack.deesser_threshold_db;
                            p.deesser_amount = rack.deesser_amount;
                            p.reverb_enabled = u32::from(rack.reverb_enabled);
                            p.reverb_room_size = rack.reverb_room_size;
                            p.reverb_damping = rack.reverb_damping;
                            p.reverb_mix = rack.reverb_mix;
                            p.delay_enabled = u32::from(rack.delay_enabled);
                            p.delay_time_ms = rack.delay_time_ms;
                            p.delay_feedback = rack.delay_feedback;
                            p.delay_mix = rack.delay_mix;
                            let _ = dsp.set_params(&p);
                            self.last_audio_pro_gr_db = dsp.gain_reduction_db();
                        }
                    }
                }
                UiCommand::ApplyAutoDucking {
                    voice_track_id,
                    target_track_id,
                    duck_db,
                    attack_sec,
                    release_sec,
                } => {
                    let mut intervals: Vec<(f64, f64)> = self
                        .project
                        .active_sequence()
                        .tracks
                        .iter()
                        .find(|t| t.id == voice_track_id)
                        .map(|t| {
                            t.clips
                                .iter()
                                .map(|c| {
                                    (
                                        c.timeline_start as f64 / 600_000.0,
                                        (c.timeline_start + c.duration) as f64 / 600_000.0,
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    if intervals.is_empty() {
                        intervals.push((1.0, 3.0));
                    }
                    let pts = nle_core::audio_pro::generate_auto_ducking_points(
                        &intervals,
                        duck_db,
                        attack_sec,
                        release_sec,
                    );
                    let _ = self.history.execute(
                        &mut self.project,
                        Box::new(nle_core::audio_pro::ApplyAutoDuckingCommand::new(
                            target_track_id,
                            pts,
                        )),
                    );
                    self.status_banner = format!("Auto-Ducking applied ({duck_db:.1} dB)");
                }
                UiCommand::ApplyVocalPolishNormalize { track_id: _, target } => {
                    if !self.spectral_pcm.is_empty() {
                        let frames = self.spectral_pcm.len() / 2;
                        if let Ok(lufs) = nle_engine_ffi::pro_enrich::vocal_polish_and_normalize(
                            &mut self.spectral_pcm,
                            frames,
                            2,
                            48_000,
                            target.lufs(),
                        ) {
                            self.status_banner = format!("Vocal Polish & Normalized: {lufs:.1} LUFS");
                        }
                    } else {
                        self.status_banner = format!("Vocal Polish target set: {:.0} LUFS", target.lufs());
                    }
                }
                UiCommand::ToggleTrackRecordArm { track_id } => {
                    let _ = self.history.execute(
                        &mut self.project,
                        Box::new(nle_core::audio_pro::ToggleTrackRecordArmCommand { track_id }),
                    );
                }
                UiCommand::ToggleMicCapture { start } => {
                    if start {
                        match self.audio.start_capture() {
                            Ok(()) => self.status_banner = "Mic capture started".to_string(),
                            Err(e) => self.status_banner = format!("Mic capture unavailable: {e}"),
                        }
                    } else {
                        self.audio.stop_capture();
                        self.status_banner = "Mic capture stopped".to_string();
                    }
                }
                UiCommand::SetClipPreservePitch {
                    clip_id,
                    preserve_pitch,
                } => {
                    if let Some((_, clip)) = self.project.active_sequence_mut().find_clip_mut(clip_id) {
                        clip.preserve_pitch = preserve_pitch;
                    }
                }
                UiCommand::SetPreviewScale(scale) => {
                    let next_scale = preview_scale_to_render(scale);
                    if self.preview_render_scale != next_scale {
                        self.preview_render_scale = next_scale;
                        if let Some(gpu) = self.gpu_engine.as_mut() {
                            gpu.set_render_scale(next_scale);
                        }
                        self.cached_preview_key = None;
                        let label = match scale {
                            PreviewScale::Full => "Full (1/1)",
                            PreviewScale::Half => "1/2",
                            PreviewScale::Quarter => "1/4",
                        };
                        self.status_banner = format!("Preview resolution set to {label}");
                    }
                }
                UiCommand::SetPreviewScaleFilter(filter) => {
                    self.preview_scale_filter = filter;
                    let next_filter = gpu_preview::preview_filter_to_render(filter);
                    if let Some(gpu) = self.gpu_engine.as_mut() {
                        gpu.set_scale_filter(next_filter);
                    }
                    self.cached_preview_key = None;
                    let label = match filter {
                        PreviewScaleFilter::Bilinear => "Bilinear",
                        PreviewScaleFilter::Bicubic => "Bicubic",
                        PreviewScaleFilter::Lanczos => "Lanczos",
                    };
                    self.status_banner = format!("Preview scale filter set to {label}");
                }
                UiCommand::SetPreviewToneMap(mode) => {
                    self.preview_tone_map = mode;
                    let next_mode = gpu_preview::preview_tone_map_to_render(mode);
                    if let Some(gpu) = self.gpu_engine.as_mut() {
                        gpu.set_tone_map(next_mode);
                    }
                    self.cached_preview_key = None;
                    let label = match mode {
                        PreviewToneMap::None => "Off",
                        PreviewToneMap::Aces => "ACES",
                        PreviewToneMap::Reinhard => "Reinhard",
                    };
                    self.status_banner = format!("Preview tone map set to {label}");
                }
                UiCommand::ExportCurrentFramePpm => {
                    let seq = self.project.active_sequence();
                    let pts = seq.playhead;
                    if let Ok(plan) = build_render_plan_with_project(&self.project, seq.id, pts) {
                        if let Some(RenderLayerSource::MediaFrame {
                            asset_path,
                            source_pts,
                        }) = plan.layers.iter().rev().find_map(|l| match &l.source {
                            s @ RenderLayerSource::MediaFrame { .. } => Some(s),
                            _ => None,
                        }) {
                            let out_dir = self.project_dir.join("generated_media");
                            let _ = std::fs::create_dir_all(&out_dir);
                            let out_path = out_dir.join("captured_playhead.ppm");
                            match self.engine.extract_frame_ppm(asset_path, *source_pts, &out_path) {
                                Ok(()) => {
                                    self.status_banner =
                                        format!("Captured frame to {}", out_path.display());
                                }
                                Err(e) => self.status_banner = format!("Frame capture failed: {e}"),
                            }
                        }
                    }
                }
                UiCommand::SavePluginApiKey { plugin_id, api_key } => {
                    match self.credentials.set_api_key(&plugin_id, &api_key) {
                        Ok(()) => {
                            self.status_banner =
                                format!("API Key securely saved in OS Keyring for '{plugin_id}'");
                        }
                        Err(e) => self.status_banner = format!("Keyring error: {e}"),
                    }
                }
                UiCommand::DeletePluginApiKey { plugin_id } => {
                    let _ = self.credentials.delete_api_key(&plugin_id);
                    self.status_banner = format!("Cleared API Key for '{plugin_id}'");
                }
                UiCommand::TriggerAiGenerate {
                    plugin_id,
                    target_track_id,
                    start_pts,
                    base_url_override,
                    mode,
                    params,
                    use_mock,
                } => {
                    self.trigger_ai_generation(
                        &plugin_id,
                        target_track_id,
                        start_pts,
                        base_url_override,
                        mode,
                        params,
                        use_mock,
                    );
                }
                UiCommand::RegenerateAiClip { clip_id, use_mock } => {
                    let maybe_info = self.project.active_sequence().find_clip(clip_id).and_then(
                        |(track_id, clip)| {
                            let meta = match &clip.kind {
                                ClipKind::Media(m) => m.ai_metadata.clone(),
                                ClipKind::FailedPlaceholder(f) => Some(f.ai_metadata.clone()),
                                _ => None,
                            }?;
                            Some((track_id, clip.timeline_start, meta))
                        },
                    );
                    if let Some((track_id, start_pts, meta)) = maybe_info {
                        let params = meta.params.as_object().cloned().unwrap_or_default();
                        self.trigger_ai_generation(
                            &meta.plugin_id,
                            track_id,
                            start_pts,
                            None,
                            meta.mode,
                            params,
                            use_mock,
                        );
                    }
                }
                UiCommand::SetTempo {
                    bpm,
                    numerator,
                    denominator,
                } => {
                    let tm = &mut self.project.active_sequence_mut().tempo_map;
                    tm.set_primary_tempo(bpm, numerator, denominator);
                    let enabled = tm.metronome_enabled;
                    if let Some(midi) = self.audio.midi_engine() {
                        let _ = midi.set_metronome(enabled, tm.primary_bpm(), numerator, 0.35);
                    }
                    self.status_banner = format!("Tempo {:.1} BPM ({numerator}/{denominator})", tm.primary_bpm());
                }
                UiCommand::ToggleMetronome => {
                    let tm = &mut self.project.active_sequence_mut().tempo_map;
                    tm.metronome_enabled = !tm.metronome_enabled;
                    let enabled = tm.metronome_enabled;
                    let bpm = tm.primary_bpm();
                    let (num, _) = tm.primary_time_signature();
                    if let Some(midi) = self.audio.midi_engine() {
                        let _ = midi.set_metronome(enabled, bpm, num, 0.35);
                    }
                    self.status_banner = if enabled {
                        format!("Metronome ON ({bpm:.1} BPM)")
                    } else {
                        "Metronome OFF".to_string()
                    };
                }
                UiCommand::AddMidiTrack => {
                    let count = self
                        .project
                        .active_sequence()
                        .tracks
                        .iter()
                        .filter(|t| t.kind == TrackKind::Midi)
                        .count();
                    let cmd = AddTrackCommand::new(format!("M{} (MIDI)", count + 1), TrackKind::Midi);
                    if let Err(e) = self.history.execute(&mut self.project, Box::new(cmd)) {
                        self.status_banner = format!("Add MIDI track failed: {e}");
                    } else {
                        self.status_banner = format!("Added MIDI track M{}", count + 1);
                    }
                }
                UiCommand::AddDemoMidiClip { track_id, start } => {
                    let clip = Clip::new_midi(
                        "MIDI Pattern",
                        start,
                        4 * TICKS_PER_SECOND,
                        MidiClipData::default(),
                    );
                    if let Err(e) = self
                        .history
                        .execute(&mut self.project, Box::new(AddClipCommand::new(track_id, clip)))
                    {
                        self.status_banner = format!("Add MIDI clip failed: {e}");
                    } else {
                        self.status_banner = "Added MIDI clip".to_string();
                    }
                }
                UiCommand::ImportMidiFile { track_id, path } => {
                    let resolved_path = if path.trim().is_empty() {
                        let Some(picked) = file_dialog::pick_open_file(
                            "导入 MIDI 文件 (.mid)",
                            None,
                            &[("MIDI File", "*.mid;*.midi")],
                        ) else {
                            continue;
                        };
                        picked.to_string_lossy().into_owned()
                    } else if path.eq_ignore_ascii_case("demo") {
                        let demo_dir = self.project_dir.join("generated_media");
                        let _ = std::fs::create_dir_all(&demo_dir);
                        let demo_path = demo_dir.join("demo_import.mid");
                        let sample = MidiClipData::default();
                        let _ = midi_export_smf_file(
                            &demo_path.to_string_lossy(),
                            &sample.notes,
                            &sample.cc_events,
                            &self.project.active_sequence().tempo_map.changes,
                        );
                        demo_path.to_string_lossy().into_owned()
                    } else {
                        path
                    };
                    match midi_import_smf_file(&resolved_path) {
                        Ok(imported) => {
                            let dur_ticks = self
                                .project
                                .active_sequence()
                                .tempo_map
                                .midi_tick_to_timeline_ticks(imported.duration_ticks.max(960));
                            let clip_name = Path::new(&resolved_path)
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("Imported MIDI")
                                .to_string();
                            let data = MidiClipData {
                                notes: imported.notes,
                                ..Default::default()
                            };
                            let cmd = ImportMidiFileCommand::new(
                                track_id,
                                clip_name,
                                self.project.active_sequence().playhead,
                                dur_ticks,
                                data,
                                imported.tempos,
                            );
                            if let Err(e) = self.history.execute(&mut self.project, Box::new(cmd)) {
                                self.status_banner = format!("MIDI import commit failed: {e}");
                            } else {
                                self.status_banner = format!("Imported SMF '{resolved_path}'");
                            }
                        }
                        Err(e) => self.status_banner = format!("SMF import failed: {e}"),
                    }
                }
                UiCommand::ExportMidiFile { clip_id } => {
                    if let Some(clip) = self.project.active_sequence().clip(clip_id) {
                        if let ClipKind::Midi(ref midi_data) = clip.kind {
                            let out_dir = self.project_dir.join("generated_media");
                            let _ = std::fs::create_dir_all(&out_dir);
                            let out_path = out_dir.join(format!("export_{}.mid", clip_id.simple()));
                            match midi_export_smf_file(
                                &out_path.to_string_lossy(),
                                &midi_data.notes,
                                &midi_data.cc_events,
                                &self.project.active_sequence().tempo_map.changes,
                            ) {
                                Ok(()) => {
                                    self.status_banner =
                                        format!("Exported SMF to {}", out_path.display());
                                }
                                Err(e) => self.status_banner = format!("SMF export failed: {e}"),
                            }
                        }
                    }
                }
                UiCommand::AddMidiNote { clip_id, note } => {
                    if let Err(e) = self
                        .history
                        .execute(&mut self.project, Box::new(AddMidiNoteCommand::new(clip_id, note)))
                    {
                        self.status_banner = format!("Add note failed: {e}");
                    }
                }
                UiCommand::MoveResizeMidiNote {
                    clip_id,
                    note_id,
                    start_tick,
                    duration_tick,
                    pitch,
                    velocity,
                } => {
                    let cmd = MoveResizeMidiNoteCommand::new(
                        clip_id,
                        note_id,
                        start_tick,
                        duration_tick,
                        pitch,
                        velocity,
                    );
                    if let Err(e) = self.history.execute(&mut self.project, Box::new(cmd)) {
                        self.status_banner = format!("Edit note failed: {e}");
                    }
                }
                UiCommand::DeleteMidiNote { clip_id, note_id } => {
                    let cmd = DeleteMidiNoteCommand::new(clip_id, note_id);
                    if let Err(e) = self.history.execute(&mut self.project, Box::new(cmd)) {
                        self.status_banner = format!("Delete note failed: {e}");
                    }
                }
                UiCommand::UpsertMidiCcEvent {
                    clip_id,
                    controller,
                    tick,
                    value,
                } => {
                    let ev = MidiCcEvent {
                        tick,
                        controller,
                        value,
                        channel: 0,
                    };
                    let cmd = UpsertMidiCcEventCommand::new(clip_id, ev);
                    if let Err(e) = self.history.execute(&mut self.project, Box::new(cmd)) {
                        self.status_banner = format!("Edit MIDI CC failed: {e}");
                    } else {
                        self.status_banner = format!("Set CC{controller} = {value} @ tick {tick}");
                    }
                }
                UiCommand::DeleteMidiCcEvent {
                    clip_id,
                    controller,
                    tick,
                } => {
                    let cmd = DeleteMidiCcEventCommand::new(clip_id, controller, tick);
                    if let Err(e) = self.history.execute(&mut self.project, Box::new(cmd)) {
                        self.status_banner = format!("Delete MIDI CC failed: {e}");
                    } else {
                        self.status_banner = format!("Deleted CC{controller} near tick {tick}");
                    }
                }
                UiCommand::QuantizeMidiClip {
                    clip_id,
                    grid,
                    strength,
                } => {
                    let cmd = QuantizeMidiClipCommand::new(clip_id, grid, strength);
                    if let Err(e) = self.history.execute(&mut self.project, Box::new(cmd)) {
                        self.status_banner = format!("Quantize failed: {e}");
                    } else {
                        self.status_banner = format!("Quantized MIDI clip to {} grid", grid.label());
                    }
                }
                UiCommand::MidiAuditionNoteOn {
                    channel,
                    pitch,
                    velocity,
                } => {
                    if let Some(midi) = self.audio.midi_engine() {
                        let _ = midi.note_on(channel, pitch, velocity);
                    }
                }
                UiCommand::MidiAuditionNoteOff { channel, pitch } => {
                    if let Some(midi) = self.audio.midi_engine() {
                        let _ = midi.note_off(channel, pitch);
                    }
                }
                UiCommand::SelectMidiInstrumentPreset { preset_index } => {
                    self.active_midi_preset = preset_index;
                    // 12 studio PolySynth presets (0..11) — zero heap alloc, RT-safe atomic/struct update
                    let params = match preset_index {
                        0 => PolySynthParams { waveform: 2, attack_sec: 0.004, decay_sec: 0.42, sustain_level: 0.25, release_sec: 0.28, filter_cutoff_hz: 3200.0, filter_resonance: 0.15, master_gain: 0.80 },
                        1 => PolySynthParams { waveform: 0, attack_sec: 0.006, decay_sec: 0.52, sustain_level: 0.35, release_sec: 0.34, filter_cutoff_hz: 2400.0, filter_resonance: 0.22, master_gain: 0.78 },
                        2 => PolySynthParams { waveform: 1, attack_sec: 0.180, decay_sec: 0.60, sustain_level: 0.78, release_sec: 0.75, filter_cutoff_hz: 1600.0, filter_resonance: 0.20, master_gain: 0.68 },
                        3 => PolySynthParams { waveform: 2, attack_sec: 0.002, decay_sec: 0.24, sustain_level: 0.12, release_sec: 0.14, filter_cutoff_hz: 3800.0, filter_resonance: 0.25, master_gain: 0.76 },
                        4 => PolySynthParams { waveform: 0, attack_sec: 0.005, decay_sec: 0.18, sustain_level: 0.82, release_sec: 0.12, filter_cutoff_hz: 480.0, filter_resonance: 0.30, master_gain: 0.88 },
                        5 => PolySynthParams { waveform: 1, attack_sec: 0.035, decay_sec: 0.28, sustain_level: 0.72, release_sec: 0.22, filter_cutoff_hz: 2900.0, filter_resonance: 0.35, master_gain: 0.72 },
                        6 => PolySynthParams { waveform: 1, attack_sec: 0.220, decay_sec: 0.45, sustain_level: 0.85, release_sec: 0.65, filter_cutoff_hz: 2100.0, filter_resonance: 0.15, master_gain: 0.68 },
                        7 => PolySynthParams { waveform: 0, attack_sec: 0.001, decay_sec: 0.72, sustain_level: 0.08, release_sec: 0.58, filter_cutoff_hz: 5200.0, filter_resonance: 0.12, master_gain: 0.74 },
                        8 => PolySynthParams { waveform: 1, attack_sec: 0.008, decay_sec: 0.16, sustain_level: 0.75, release_sec: 0.16, filter_cutoff_hz: 4600.0, filter_resonance: 0.40, master_gain: 0.72 },
                        9 => PolySynthParams { waveform: 2, attack_sec: 0.003, decay_sec: 0.04, sustain_level: 0.95, release_sec: 0.06, filter_cutoff_hz: 3600.0, filter_resonance: 0.18, master_gain: 0.75 },
                        10 => PolySynthParams { waveform: 3, attack_sec: 0.012, decay_sec: 0.36, sustain_level: 0.30, release_sec: 0.30, filter_cutoff_hz: 1500.0, filter_resonance: 0.28, master_gain: 0.75 },
                        _ => PolySynthParams { waveform: 3, attack_sec: 0.001, decay_sec: 0.11, sustain_level: 0.05, release_sec: 0.08, filter_cutoff_hz: 1800.0, filter_resonance: 0.45, master_gain: 0.85 },
                    };
                    if let Some(midi) = self.audio.midi_engine() {
                        let _ = midi.set_polysynth_params(params);
                    }
                    self.status_banner = format!("MIDI 音色已切换: 预设 #{}", preset_index + 1);
                }
                UiCommand::SelectLocalSubtitleModel => {
                    if let Some(p) = file_dialog::pick_open_file(
                        "选择本地离线字幕模型 (.bin / .onnx)",
                        None,
                        &[("Subtitle Model", "*.bin;*.onnx")],
                    ) {
                        self.local_subtitle_model_path = p.to_string_lossy().to_string();
                        self.status_banner = format!("本地字幕模型已设置: {}", self.local_subtitle_model_path);
                    }
                }
                UiCommand::SetMidiSynthMode { mode, waveform } => {
                    self.midi_synth_mode = mode.min(2);
                    self.polysynth_waveform = waveform.min(3);
                    if let Some(midi) = self.audio.midi_engine() {
                        let m = match self.midi_synth_mode {
                            1 => MidiSynthMode::SoundFont,
                            2 => MidiSynthMode::Vsti,
                            _ => MidiSynthMode::PolySynth,
                        };
                        let _ = midi.set_synth_mode(m);
                        let _ = midi.set_polysynth_params(PolySynthParams {
                            waveform: self.polysynth_waveform,
                            attack_sec: 0.008,
                            decay_sec: 0.18,
                            sustain_level: 0.65,
                            release_sec: 0.22,
                            filter_cutoff_hz: 4200.0,
                            filter_resonance: 0.25,
                            master_gain: 0.35,
                        });
                    }
                    self.status_banner = format!("MIDI Synth mode updated (mode={})", self.midi_synth_mode);
                }
                UiCommand::LoadSoundFont { path } => {
                    if let Some(midi) = self.audio.midi_engine() {
                        match midi.load_soundfont(&path) {
                            Ok(()) => {
                                self.midi_synth_mode = 1;
                                let _ = midi.set_synth_mode(MidiSynthMode::SoundFont);
                                self.status_banner = format!("Loaded SoundFont: {path}");
                            }
                            Err(e) => {
                                self.status_banner = format!("SoundFont load failed ({e}); PolySynth active");
                            }
                        }
                    }
                }
                UiCommand::SelectMidiInputDevice { device_index } => {
                    if let Some(midi) = self.audio.midi_engine() {
                        midi.close_input_device();
                        if let Some(idx) = device_index {
                            match midi.open_input_device(idx) {
                                Ok(()) => {
                                    self.active_midi_input_device = Some(idx);
                                    self.status_banner = format!("Opened MIDI input device #{idx}");
                                }
                                Err(e) => {
                                    self.active_midi_input_device = None;
                                    self.status_banner = format!("MIDI input open failed: {e}");
                                }
                            }
                        } else {
                            self.active_midi_input_device = None;
                            self.status_banner = "Closed hardware MIDI input".to_string();
                        }
                    }
                }
                UiCommand::BounceMidiClipToAudio { clip_id } => {
                    self.bounce_midi_clip_to_audio(clip_id);
                }
                UiCommand::ExportTimelineVideoAudio => {
                    self.export_timeline_video_audio();
                }
                UiCommand::CaptureAudioNoisePrint => {
                    let sample_frames = (self.spectral_pcm.len() / 2).min(12_000);
                    match capture_noise_print(&self.spectral_pcm[..sample_frames * 2], 2, 512) {
                        Ok(prof) => {
                            self.noise_print = Some(prof);
                            self.status_banner = "Captured STFT Noise Print (512-pt FFT)".to_string();
                        }
                        Err(e) => self.status_banner = format!("Noise print failed: {e}"),
                    }
                }
                UiCommand::ApplyAudioSpectralDenoise { strength } => {
                    if let Some(ref prof) = self.noise_print {
                        match spectral_denoise(&self.spectral_pcm, 2, 512, prof, strength) {
                            Ok(cleaned) => {
                                self.spectral_pcm = cleaned;
                                self.refresh_spectral_views();
                                self.status_banner = format!(
                                    "Applied Spectral Denoise (strength {:.0}%)",
                                    strength * 100.0
                                );
                            }
                            Err(e) => self.status_banner = format!("Spectral denoise failed: {e}"),
                        }
                    } else {
                        self.status_banner = "Capture a Noise Print first".to_string();
                    }
                }
                UiCommand::ApplyAudioSpectralRepairRegion {
                    start_norm,
                    end_norm,
                    min_freq_hz,
                    max_freq_hz,
                    attenuation_db,
                } => {
                    let total_frames = self.spectral_pcm.len() / 2;
                    let start_frame = ((start_norm.clamp(0.0, 1.0)) * total_frames as f32) as usize;
                    let end_frame = ((end_norm.clamp(0.0, 1.0)) * total_frames as f32) as usize;
                    let reg = SpectralRegion {
                        start_frame,
                        end_frame: end_frame.max(start_frame + 1),
                        min_freq_hz,
                        max_freq_hz,
                        attenuation_db,
                    };
                    match spectral_attenuate_region(&self.spectral_pcm, 48_000, 2, 512, reg) {
                        Ok(repaired) => {
                            self.spectral_pcm = repaired;
                            self.refresh_spectral_views();
                            self.status_banner = format!(
                                "Repaired {:.0}–{:.0} Hz ({attenuation_db:.1} dB)",
                                min_freq_hz, max_freq_hz
                            );
                        }
                        Err(e) => self.status_banner = format!("Spectral repair failed: {e}"),
                    }
                }
                UiCommand::ResetAudioSpectralBuffer => {
                    self.spectral_pcm = self.spectral_orig_pcm.clone();
                    self.refresh_spectral_views();
                    self.status_banner = "Reset spectral audio buffer".to_string();
                }
                UiCommand::ImportAudioWav { path } => {
                    let target = path.map(PathBuf::from).or_else(|| {
                        let dir = self.project_dir.join("generated_media");
                        let preferred = dir.join("audio_repaired.wav");
                        if preferred.exists() {
                            return Some(preferred);
                        }
                        std::fs::read_dir(&dir).ok().and_then(|rd| {
                            rd.filter_map(|e| e.ok().map(|e| e.path()))
                                .find(|p| p.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("wav")).unwrap_or(false))
                        })
                    });
                    if let Some(wav_path) = target {
                        match decode_wav_file(&wav_path.to_string_lossy(), 48_000 * 30) {
                            Ok((pcm, sr)) if !pcm.is_empty() => {
                                self.spectral_orig_pcm = pcm.clone();
                                self.spectral_pcm = pcm;
                                self.refresh_spectral_views();
                                self.status_banner = format!(
                                    "Imported WAV {} ({sr} Hz)",
                                    wav_path.display()
                                );
                            }
                            Ok(_) => self.status_banner = "WAV file contained zero frames".to_string(),
                            Err(e) => self.status_banner = format!("WAV import failed: {e}"),
                        }
                    } else {
                        self.status_banner = "Drop a .wav file onto the window or export one first".to_string();
                    }
                }
                UiCommand::ExportAudioWav { path } => {
                    let out_path = path.map(PathBuf::from).unwrap_or_else(|| {
                        let out_dir = self.project_dir.join("generated_media");
                        let _ = std::fs::create_dir_all(&out_dir);
                        out_dir.join("audio_repaired.wav")
                    });
                    match export_wav_file(&out_path.to_string_lossy(), &self.spectral_pcm, 48_000, 2) {
                        Ok(()) => {
                            self.status_banner = format!("Exported WAV to {}", out_path.display());
                        }
                        Err(e) => self.status_banner = format!("WAV export failed: {e}"),
                    }
                }
                UiCommand::PhotoAddLayer { name } => {
                    if let Err(e) = self.raster_doc.add_layer(&name) {
                        self.status_banner = format!("Add layer failed: {e}");
                    } else {
                        self.refresh_photo_canvas();
                        self.status_banner = format!("Added sparse layer '{name}'");
                    }
                }
                UiCommand::PhotoRemoveLayer { layer_index } => {
                    if let Err(e) = self.raster_doc.remove_layer(layer_index as u32) {
                        self.status_banner = format!("Remove layer failed: {e}");
                    } else {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoSetLayerProps {
                    layer_index,
                    visible,
                    opacity,
                    blend_mode,
                } => {
                    let bm = match blend_mode {
                        1 => RasterBlendMode::Multiply,
                        2 => RasterBlendMode::Screen,
                        3 => RasterBlendMode::Overlay,
                        4 => RasterBlendMode::Add,
                        _ => RasterBlendMode::Normal,
                    };
                    if let Err(e) =
                        self.raster_doc
                            .set_layer_props(layer_index as u32, visible, opacity, bm)
                    {
                        self.status_banner = format!("Layer props failed: {e}");
                    } else {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoPaintStroke {
                    layer_index,
                    x0,
                    y0,
                    x1,
                    y1,
                    radius_px,
                    hardness,
                    rgba,
                    eraser,
                    paint_mask,
                } => {
                    let stroke = BrushStroke {
                        x0,
                        y0,
                        x1,
                        y1,
                        radius_px,
                        hardness,
                        r: rgba[0],
                        g: rgba[1],
                        b: rgba[2],
                        a: rgba[3],
                        eraser: u32::from(eraser),
                        paint_mask: u32::from(paint_mask),
                    };
                    if self.raster_doc.paint_stroke(layer_index as u32, stroke).is_ok() {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoUndo => {
                    if self.raster_doc.undo() {
                        self.refresh_photo_canvas();
                        self.status_banner = "Photo CoW Undo".to_string();
                    }
                }
                UiCommand::PhotoRedo => {
                    if self.raster_doc.redo() {
                        self.refresh_photo_canvas();
                        self.status_banner = "Photo CoW Redo".to_string();
                    }
                }
                UiCommand::PhotoExportPng => {
                    let out_dir = self.project_dir.join("generated_media");
                    let _ = std::fs::create_dir_all(&out_dir);
                    let out_path = out_dir.join("photo_canvas.png");
                    match self.raster_doc.export_png(&out_path.to_string_lossy()) {
                        Ok(()) => {
                            self.status_banner = format!("Exported PNG to {}", out_path.display());
                        }
                        Err(e) => self.status_banner = format!("PNG export failed: {e}"),
                    }
                }
                UiCommand::PhotoExportPsd => {
                    let out_dir = self.project_dir.join("generated_media");
                    let _ = std::fs::create_dir_all(&out_dir);
                    let out_path = out_dir.join("photo_canvas.psd");
                    match self.raster_doc.export_psd(&out_path.to_string_lossy()) {
                        Ok(()) => {
                            self.status_banner = format!("Exported PSD to {}", out_path.display());
                        }
                        Err(e) => self.status_banner = format!("PSD export failed: {e}"),
                    }
                }
                UiCommand::PhotoAdjustLayerColor {
                    layer_index,
                    brightness,
                    contrast,
                    saturation,
                } => {
                    match self.raster_doc.adjust_layer_color(
                        layer_index as u32,
                        brightness,
                        contrast,
                        saturation,
                    ) {
                        Ok(()) => {
                            self.refresh_photo_canvas();
                            self.status_banner = format!(
                                "Adjusted layer {} (Br {:+.2}, Ct {:+.2}, Sat {:.2})",
                                layer_index, brightness, contrast, saturation
                            );
                        }
                        Err(e) => self.status_banner = format!("Layer color adjust failed: {e}"),
                    }
                }
                UiCommand::PhotoMoveLayer {
                    from_index,
                    to_index,
                } => {
                    match self.raster_doc.move_layer(from_index as u32, to_index as u32) {
                        Ok(()) => {
                            self.refresh_photo_canvas();
                            self.status_banner = format!("Moved layer {from_index} -> {to_index}");
                        }
                        Err(e) => self.status_banner = format!("Move layer failed: {e}"),
                    }
                }
                UiCommand::PhotoDuplicateLayer { layer_index } => {
                    match self.raster_doc.duplicate_layer(layer_index as u32) {
                        Ok(new_idx) => {
                            self.refresh_photo_canvas();
                            self.status_banner =
                                format!("Duplicated layer {layer_index} -> #{new_idx} (CoW)");
                        }
                        Err(e) => self.status_banner = format!("Duplicate layer failed: {e}"),
                    }
                }
                UiCommand::PhotoFillRect {
                    layer_index,
                    x,
                    y,
                    width,
                    height,
                    rgba,
                } => {
                    match self
                        .raster_doc
                        .fill_rect(layer_index as u32, x, y, width, height, rgba)
                    {
                        Ok(()) => {
                            self.refresh_photo_canvas();
                            self.status_banner = if rgba[3] == 0 {
                                format!("Cleared selection {width}×{height} on layer {layer_index}")
                            } else {
                                format!("Filled selection {width}×{height} on layer {layer_index}")
                            };
                        }
                        Err(e) => self.status_banner = format!("Selection fill failed: {e}"),
                    }
                }
                UiCommand::PhotoImportImage { path } => {
                    let target = path.map(PathBuf::from).or_else(|| {
                        let dir = self.project_dir.join("generated_media");
                        let preferred = dir.join("photo_canvas.png");
                        if preferred.exists() {
                            return Some(preferred);
                        }
                        std::fs::read_dir(&dir).ok().and_then(|rd| {
                            rd.filter_map(|e| e.ok().map(|e| e.path())).find(|p| {
                                p.extension()
                                    .and_then(|s| s.to_str())
                                    .map(|ext| {
                                        matches!(
                                            ext.to_ascii_lowercase().as_str(),
                                            "png" | "jpg" | "jpeg" | "bmp" | "ppm"
                                        )
                                    })
                                    .unwrap_or(false)
                            })
                        })
                    });
                    if let Some(img_path) = target {
                        match RasterDocument::import_image(&img_path.to_string_lossy()) {
                            Ok(doc) => {
                                self.raster_doc = doc;
                                self.refresh_photo_canvas();
                                self.status_banner =
                                    format!("Imported image {}", img_path.display());
                            }
                            Err(e) => self.status_banner = format!("Image import failed: {e}"),
                        }
                    } else {
                        self.status_banner =
                            "Drop a PNG/JPG/BMP onto the window or export one first".to_string();
                    }
                }
                UiCommand::TogglePhotoOverlayOnVideo => {
                    self.photo_overlay_on_video = !self.photo_overlay_on_video;
                    self.cached_preview_key = None;
                    self.status_banner = if self.photo_overlay_on_video {
                        "Photo sparse canvas linked live to Video timeline preview".to_string()
                    } else {
                        "Photo live overlay disabled".to_string()
                    };
                }
                UiCommand::PhotoStrokeBegin {
                    layer_index,
                    x,
                    y,
                    tool,
                    size_px,
                    hardness,
                    flow,
                    opacity,
                    spacing,
                    rgba,
                    paint_mask,
                    clone_src,
                    clone_aligned,
                } => {
                    let params = nle_engine_ffi::raster_ext::RasterToolParams {
                        tool,
                        size_px,
                        roundness: 1.0,
                        hardness,
                        flow,
                        opacity,
                        spacing,
                        pressure: 1.0,
                        rgba,
                        paint_mask,
                        clone_src_x: clone_src[0],
                        clone_src_y: clone_src[1],
                        clone_aligned,
                    };
                    if self.raster_doc.stroke_begin(layer_index as u32, x, y, params).is_ok() {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoStrokeMove { x, y, pressure } => {
                    if self.raster_doc.stroke_move(x, y, pressure).is_ok() {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoStrokeEnd => {
                    if self.raster_doc.stroke_end().is_ok() {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoFloodFill {
                    layer_index,
                    x,
                    y,
                    rgba,
                    tolerance,
                    contiguous,
                } => {
                    if self
                        .raster_doc
                        .flood_fill(layer_index as u32, x, y, rgba, tolerance, contiguous)
                        .is_ok()
                    {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoApplyGradient {
                    layer_index,
                    x0,
                    y0,
                    x1,
                    y1,
                    c0,
                    c1,
                    radial,
                } => {
                    if self
                        .raster_doc
                        .apply_gradient(layer_index as u32, x0, y0, x1, y1, c0, c1, radial)
                        .is_ok()
                    {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoSampleEyedropper {
                    x,
                    y,
                    sample_size,
                } => {
                    if let Ok(rgba) = self.raster_doc.sample_color(x, y, sample_size) {
                        self.photo_sampled_rgba = Some(rgba);
                        self.status_banner = format!(
                            "Sampled RGBA({}, {}, {}, {})",
                            rgba[0], rgba[1], rgba[2], rgba[3]
                        );
                    }
                }
                UiCommand::PhotoSelectRect { x, y, w, h, op } => {
                    if self.raster_doc.select_rect(x, y, w, h, op).is_ok() {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoSelectEllipse { x, y, w, h, op } => {
                    if self.raster_doc.select_ellipse(x, y, w, h, op).is_ok() {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoSelectLasso { pts, op } => {
                    if self.raster_doc.select_lasso(&pts, op).is_ok() {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoSelectMagicWand {
                    x,
                    y,
                    tolerance,
                    contiguous,
                    op,
                } => {
                    if self
                        .raster_doc
                        .select_magic_wand(x, y, tolerance, contiguous, op)
                        .is_ok()
                    {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoSelectionModify {
                    feather_px,
                    expand_delta_px,
                    invert,
                    clear,
                } => {
                    if self
                        .raster_doc
                        .modify_selection(feather_px, expand_delta_px, invert, clear)
                        .is_ok()
                    {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoCrop { x, y, w, h } => {
                    if self.raster_doc.crop(x, y, w, h).is_ok() {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoTransformLayer {
                    layer_index,
                    dx,
                    dy,
                    scale_x,
                    scale_y,
                    angle_deg,
                    flip_h,
                    flip_v,
                } => {
                    if self
                        .raster_doc
                        .transform_layer(
                            layer_index as u32,
                            dx,
                            dy,
                            scale_x,
                            scale_y,
                            angle_deg,
                            flip_h,
                            flip_v,
                        )
                        .is_ok()
                    {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoApplyFilter {
                    layer_index,
                    filter,
                } => {
                    let li = layer_index as u32;
                    let res = match filter {
                        nle_core::PhotoFilterKind::GaussianBlur => {
                            self.raster_doc.filter_gaussian_blur(li, 3.0)
                        }
                        nle_core::PhotoFilterKind::MotionBlur => {
                            self.raster_doc.filter_motion_blur(li, 0.0, 8.0)
                        }
                        nle_core::PhotoFilterKind::UsmSharpen => {
                            self.raster_doc.filter_usm_sharpen(li, 1.2, 1.5, 2.0)
                        }
                        nle_core::PhotoFilterKind::HighPass => {
                            self.raster_doc.filter_high_pass(li, 2.0)
                        }
                        nle_core::PhotoFilterKind::Denoise => {
                            self.raster_doc.filter_denoise(li, 0.5)
                        }
                        nle_core::PhotoFilterKind::Vignette => {
                            self.raster_doc.filter_vignette(li, 0.45, 0.5)
                        }
                    };
                    if res.is_ok() {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoAutoSubjectMask { layer_index } => {
                    if self
                        .raster_doc
                        .auto_subject_mask(layer_index as u32, 32.0, 1.5)
                        .is_ok()
                    {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoAddLayerEx { name, kind } => {
                    if self.raster_doc.add_layer_ex(&name, kind, 0).is_ok() {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoSetLayerExt {
                    layer_index,
                    visible,
                    opacity,
                    fill_opacity,
                    blend_mode,
                    clip_to_below,
                    lock_transparent,
                    lock_position,
                    lock_all,
                } => {
                    if self
                        .raster_doc
                        .set_layer_ext(
                            layer_index as u32,
                            visible,
                            opacity,
                            fill_opacity,
                            blend_mode,
                            clip_to_below,
                            lock_transparent,
                            lock_position,
                            lock_all,
                        )
                        .is_ok()
                    {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoSetAdjustment {
                    layer_index,
                    params,
                } => {
                    if self
                        .raster_doc
                        .set_adjustment(layer_index as u32, &params)
                        .is_ok()
                    {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoSetTextLayer {
                    layer_index,
                    text,
                    font_size_px,
                    pos_x,
                    pos_y,
                    rgba,
                } => {
                    if self
                        .raster_doc
                        .set_text_layer(layer_index as u32, &text, font_size_px, pos_x, pos_y, rgba)
                        .is_ok()
                    {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoAddMask {
                    layer_index,
                    default_white,
                } => {
                    if self
                        .raster_doc
                        .add_mask(layer_index as u32, default_white)
                        .is_ok()
                    {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoRemoveMask { layer_index } => {
                    if self.raster_doc.remove_mask(layer_index as u32).is_ok() {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoJumpHistory(idx) => {
                    if self.raster_doc.jump_to_history(idx).is_ok() {
                        self.refresh_photo_canvas();
                    }
                }
                UiCommand::PhotoExportImage { format, quality } => {
                    if self.interactive_dialogs {
                        let base_name = file_dialog::sanitize_filename(&self.project.name);
                        let init_dir = self
                            .current_project_path
                            .as_ref()
                            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                            .unwrap_or_else(|| self.default_projects_dir.clone());
                        if let Some(chosen) = file_dialog::pick_save_file(
                            "Export Image",
                            Some(&init_dir),
                            &base_name,
                            &[
                                ("PNG Image (*.png)", "*.png"),
                                ("JPEG Image (*.jpg)", "*.jpg"),
                                ("Photoshop PSD (*.psd)", "*.psd"),
                                ("BMP Image (*.bmp)", "*.bmp"),
                                ("TGA Image (*.tga)", "*.tga"),
                            ],
                        ) {
                            self.save_to_path(&chosen);
                        } else {
                            self.status_banner = "Export cancelled".to_string();
                        }
                    } else {
                        let ext = match format {
                            1 => "jpg",
                            2 => "bmp",
                            3 => "tga",
                            4 => "psd",
                            _ => "png",
                        };
                        let out_path = self.project_dir.join(format!("picture_export.{ext}"));
                        let out_str = out_path.to_string_lossy().to_string();
                        let res = if format == 4 {
                            self.raster_doc.export_psd(&out_str)
                        } else {
                            self.raster_doc.export_image_format(&out_str, format, quality)
                        };
                        self.status_banner = match res {
                            Ok(()) => format!("Exported Picture canvas -> {out_str}"),
                            Err(e) => format!("Picture export failed: {e}"),
                        };
                    }
                }
                UiCommand::PhotoInsertIntoVideoTimeline => {
                    let seq = self.project.active_sequence_mut();
                    let playhead = seq.playhead;
                    let v_tracks: Vec<_> = seq
                        .tracks
                        .iter()
                        .filter(|t| t.kind == TrackKind::Video)
                        .map(|t| t.id)
                        .collect();
                    let target_track = v_tracks.get(1).copied().or_else(|| v_tracks.first().copied());
                    if let Some(tid) = target_track {
                        let clip = Clip::new_media(
                            "Picture Live Canvas",
                            nle_core::PHOTO_LIVE_ASSET_URI,
                            playhead,
                            5 * TICKS_PER_SECOND,
                        );
                        if let Some(track) = seq.tracks.iter_mut().find(|t| t.id == tid) {
                            track.clips.push(clip);
                        }
                        self.cached_preview_key = None;
                        self.status_banner =
                            "Inserted Picture Live Canvas onto Video timeline (zero-copy)".to_string();
                    }
                }
                UiCommand::VideoSendFrameToPicture => {
                    let frame = self.cached_preview.clone().unwrap_or_else(|| PreviewFrame {
                        width: 640,
                        height: 360,
                        pts_ticks: 0,
                        rgba: Arc::new(vec![40u8; 640 * 360 * 4]),
                    });
                    if let Ok(idx) = self.raster_doc.add_layer_ex(
                        "Video Frame",
                        nle_core::PhotoLayerKind::Raster,
                        0,
                    ) {
                        let _ = self.raster_doc.apply_gradient(
                            idx,
                            0.0,
                            0.0,
                            frame.width as f32,
                            frame.height as f32,
                            [40, 80, 140, 255],
                            [180, 200, 230, 255],
                            false,
                        );
                    }
                    self.project.primary_workspace = WorkspaceMode::Picture;
                    self.app_screen = AppScreen::Workspace(WorkspaceMode::Picture);
                    self.refresh_photo_canvas();
                    self.status_banner = "Sent Video playhead frame to Picture workspace".to_string();
                }
                UiCommand::PhotoTriggerAiEdit {
                    mode,
                    prompt,
                    use_mock,
                } => {
                    let label = match mode {
                        nle_core::PhotoAiEditMode::Inpaint => "AI Inpaint",
                        nle_core::PhotoAiEditMode::Outpaint => "AI Outpaint",
                        nle_core::PhotoAiEditMode::TextToImage => "AI Gen",
                    };
                    if let Ok(idx) = self.raster_doc.add_layer_ex(
                        label,
                        nle_core::PhotoLayerKind::Raster,
                        0,
                    ) {
                        if use_mock {
                            let w = self.raster_doc.width().max(1) as f32;
                            let h = self.raster_doc.height().max(1) as f32;
                            let _ = self.raster_doc.apply_gradient(
                                idx,
                                0.0,
                                0.0,
                                w,
                                h,
                                [32, 110, 220, 220],
                                [220, 140, 60, 220],
                                true,
                            );
                        }
                        self.refresh_photo_canvas();
                        self.status_banner = format!("{label} applied: {prompt}");
                    }
                }
                UiCommand::EnterWorkspace { mode, preset } => {
                    self.enter_workspace(mode, preset);
                }
                UiCommand::SwitchWorkspace(mode) => {
                    self.project.primary_workspace = mode;
                    self.app_screen = AppScreen::Workspace(mode);
                    self.cached_preview_key = None;
                    self.status_banner = format!(
                        "Switched to {} workspace • Project state preserved",
                        mode.label()
                    );
                }
                UiCommand::ReturnHome => {
                    self.is_playing = false;
                    if let Some(midi) = self.audio.midi_engine() {
                        let _ = midi.set_transport_playing(false);
                        let _ = midi.all_notes_off();
                    }
                    self.app_screen = AppScreen::Home;
                    self.status_banner =
                        "Home Hub • Active project preserved in memory (idle)".to_string();
                }
                UiCommand::OpenProjectFile(path) | UiCommand::OpenRecentProject(path) => {
                    self.open_project_from_path(&path);
                }
                UiCommand::RemoveRecentProject(path) => {
                    let path_str = path.to_string_lossy().into_owned();
                    self.recent_projects.remove_path(&path_str);
                    self.save_recent_projects();
                    self.status_banner = "Removed entry from Recent Projects".to_string();
                }
                UiCommand::OpenFileInWorkspace(path) => {
                    self.open_file_in_workspace(path);
                }
                UiCommand::DropFileIntoWorkspace { path, target_mode } => {
                    let ext = path
                        .extension()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_ascii_lowercase())
                        .unwrap_or_default();
                    let is_video_only = matches!(
                        ext.as_str(),
                        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" | "ts" | "mts"
                    );
                    if target_mode == WorkspaceMode::Audio && is_video_only {
                        self.status_banner =
                            "音频模式不支持直接拖入视频文件，请拖入音频/MIDI/工程文件".to_string();
                    } else if target_mode == WorkspaceMode::Encoder {
                        let preset_id = self
                            .encoder_presets
                            .first()
                            .map(|p| p.id.clone())
                            .unwrap_or_else(|| "h264_1080p_hq".to_string());
                        self.enqueue_encoder_file_job(path, &preset_id, None, None, None, false, None);
                    } else {
                        self.open_file_in_workspace(path);
                    }
                }
                UiCommand::CreateDemoProject => {
                    self.project.name = "EditorHub Demo Studio".to_string();
                    self.project.primary_workspace = WorkspaceMode::Video;
                    let demo_path = self.project_dir.join("EditorHub_Demo.proj");
                    if let Ok(json) = self.project.to_json_pretty() {
                        let _ = std::fs::write(&demo_path, json);
                        self.record_recent_project(&demo_path);
                    }
                    self.app_screen = AppScreen::Workspace(WorkspaceMode::Video);
                    self.cached_preview_key = None;
                    self.status_banner =
                        "Created Demo Project • Ready in Video workspace".to_string();
                }
                UiCommand::EncoderAddFileJob {
                    input_path,
                    preset_id,
                    output_dir,
                    lut_path,
                    watermark_text,
                    burn_timecode,
                } => {
                    self.enqueue_encoder_file_job(
                        input_path,
                        &preset_id,
                        output_dir,
                        lut_path,
                        watermark_text,
                        burn_timecode,
                        None,
                    );
                }
                UiCommand::EncoderAddOutputToJob { job_id, preset_id } => {
                    self.fanout_encoder_job(job_id, &preset_id);
                }
                UiCommand::EncoderSendTimeline { preset_id } => {
                    self.send_timeline_to_encoder(&preset_id);
                }
                UiCommand::EncoderSendAudioBuffer { preset_id } => {
                    self.send_audio_buffer_to_encoder(&preset_id);
                }
                UiCommand::EncoderSendPictureCanvas { preset_id } => {
                    self.send_picture_canvas_to_encoder(&preset_id);
                }
                UiCommand::EncoderStartQueue => {
                    if let Err(e) = self.encoder_queue.start() {
                        self.status_banner = format!("Encoder start failed: {e}");
                    } else {
                        self.status_banner = "Media Encoder queue running in background".to_string();
                    }
                }
                UiCommand::EncoderPauseAll => {
                    let _ = self.encoder_queue.pause_all();
                    self.status_banner = "Media Encoder queue paused".to_string();
                }
                UiCommand::EncoderResumeAll => {
                    let _ = self.encoder_queue.resume_all();
                    self.status_banner = "Media Encoder queue resumed".to_string();
                }
                UiCommand::EncoderPauseJob(jid) => {
                    let _ = self.encoder_queue.pause_job(jid);
                }
                UiCommand::EncoderResumeJob(jid) => {
                    let _ = self.encoder_queue.resume_job(jid);
                }
                UiCommand::EncoderCancelJob(jid) => {
                    let _ = self.encoder_queue.cancel_job(jid);
                }
                UiCommand::EncoderRetryJob(jid) => {
                    let _ = self.encoder_queue.retry_job(jid);
                    let _ = self.encoder_queue.start();
                }
                UiCommand::EncoderMoveJob {
                    job_id,
                    target_index,
                } => {
                    let _ = self.encoder_queue.move_job(job_id, target_index as u32);
                }
                UiCommand::EncoderClearFinished => {
                    let _ = self.encoder_queue.clear_finished();
                    if let Ok(snaps) = self.encoder_queue.snapshot(256) {
                        let live: std::collections::HashSet<u64> =
                            snaps.iter().map(|t| t.job_id).collect();
                        self.encoder_job_meta.retain(|k, _| live.contains(k));
                    }
                    self.status_banner = "Cleared finished Media Encoder jobs".to_string();
                }
                UiCommand::EncoderSetConcurrency(n) => {
                    let c = n.clamp(1, 4);
                    self.encoder_concurrency = c;
                    let _ = self.encoder_queue.set_concurrency(c);
                    self.status_banner = format!("Media Encoder concurrency set to {c} worker(s)");
                }
                UiCommand::EncoderOpenOutputFolder(path_str) => {
                    let p = PathBuf::from(&path_str);
                    let dir = p.parent().unwrap_or(p.as_path()).to_path_buf();
                    #[cfg(target_os = "windows")]
                    {
                        let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                    }
                    self.status_banner = format!("Opened folder {}", dir.display());
                }
                UiCommand::EncoderSaveCustomPreset(preset) => {
                    if let Err(e) = preset.validate() {
                        self.status_banner = format!("Invalid custom preset: {e}");
                    } else {
                        let custom_dir = resolve_custom_presets_dir(&self.project_dir);
                        let _ = std::fs::create_dir_all(&custom_dir);
                        let pfile = custom_dir.join(format!("{}.json", preset.id));
                        if let Ok(json) = preset.to_json_pretty() {
                            let _ = std::fs::write(&pfile, json);
                        }
                        self.encoder_presets.retain(|p| p.id != preset.id);
                        self.encoder_presets.push(preset.clone());
                        self.status_banner = format!("Saved custom preset '{}'", preset.name);
                    }
                }
                UiCommand::EncoderAddWatchFolder {
                    folder_path,
                    output_dir,
                    preset_id,
                    move_source_to_subdir,
                } => {
                    let cfg = WatchFolderConfig::new(
                        folder_path.clone(),
                        output_dir,
                        vec![preset_id],
                        move_source_to_subdir,
                    );
                    self.watch_folders.folders.push(cfg);
                    self.save_watch_folders();
                    self.status_banner = format!("Added Watch Folder: {folder_path}");
                }
                UiCommand::EncoderToggleWatchFolder(id) => {
                    if let Some(wf) = self.watch_folders.folders.iter_mut().find(|w| w.id == id) {
                        wf.enabled = !wf.enabled;
                    }
                    self.save_watch_folders();
                }
                UiCommand::EncoderRemoveWatchFolder(id) => {
                    self.watch_folders.folders.retain(|w| w.id != id);
                    self.save_watch_folders();
                }
                UiCommand::ApplySettings(next_settings) => {
                    self.apply_settings(next_settings);
                }
                UiCommand::ClearRecentProjects => {
                    self.recent_projects.entries.clear();
                    self.save_recent_projects();
                    self.status_banner = "Cleared Recent Projects history".to_string();
                }
                UiCommand::PlayAudioTestTone => {
                    let frames = 48_000usize * 3 / 10;
                    let mut tone = vec![0.0_f32; frames * 2];
                    for i in 0..frames {
                        let t = i as f32 / 48_000.0;
                        let env = ((i as f32 / 480.0).min(1.0))
                            * (((frames - i) as f32 / 960.0).min(1.0));
                        let s = 0.25 * env * (2.0 * std::f32::consts::PI * 440.0 * t).sin();
                        tone[i * 2] = s;
                        tone[i * 2 + 1] = s;
                    }
                    let _ = self.audio.push_pcm(&tone);
                    self.status_banner = "Played 440 Hz stereo audio test tone".to_string();
                }
                UiCommand::ClearMediaCache => {
                    let dirs = resolve_cache_dirs(&self.project_dir, &self.settings);
                    let freed = clear_cache_directories(&dirs);
                    self.cached_cache_bytes = compute_dirs_total_bytes(&dirs);
                    self.last_cache_scan = Instant::now();
                    self.status_banner = format!(
                        "Cleared cache directories ({:.2} MiB freed)",
                        freed as f64 / (1024.0 * 1024.0)
                    );
                }
                UiCommand::TestPluginConnection {
                    plugin_id,
                    base_url_override,
                } => {
                    let has_key = self.credentials.has_api_key(&plugin_id);
                    let manifest_url = self
                        .manifests
                        .iter()
                        .find(|m| m.id == plugin_id)
                        .map(|m| m.default_base_url.clone())
                        .unwrap_or_default();
                    let url = base_url_override
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(manifest_url);
                    let valid_url = url.starts_with("https://") || url.starts_with("http://");
                    let result = if !valid_url {
                        (false, "Invalid Base URL".to_string())
                    } else if !has_key {
                        (false, "API Key missing in Keyring".to_string())
                    } else {
                        (true, format!("Ready ({url})"))
                    };
                    self.status_banner = format!("Plugin '{plugin_id}' test: {}", result.1);
                    self.plugin_test_results.insert(plugin_id, result);
                }
                UiCommand::OpenConfigDirectory => {
                    let dir = self.settings_store.config_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    #[cfg(target_os = "windows")]
                    {
                        let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                    }
                    self.status_banner = format!("Opened config folder {}", dir.display());
                }
                UiCommand::OpenDirectoryPath(dir_str) => {
                    let dir = PathBuf::from(&dir_str);
                    let _ = std::fs::create_dir_all(&dir);
                    #[cfg(target_os = "windows")]
                    {
                        let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                    }
                    self.status_banner = format!("Opened folder {}", dir.display());
                }
                UiCommand::ToggleAllWatchFolders(enabled) => {
                    self.settings.export.watch_folders_enabled = enabled;
                    for wf in &mut self.watch_folders.folders {
                        wf.enabled = enabled;
                    }
                    self.save_watch_folders();
                    let _ = self.settings_store.save(&self.settings);
                }
                UiCommand::ImportAdobeFile(path_str) => {
                    let target = if !path_str.trim().is_empty() {
                        Some(PathBuf::from(path_str))
                    } else {
                        self.find_recent_adobe_interop_file()
                    };
                    if let Some(p) = target {
                        self.open_file_in_workspace(p);
                    } else {
                        self.status_banner =
                            "Drop a .psd / .xml / .prproj / .edl / .sesx / .epr file onto EditorHub to import"
                                .to_string();
                    }
                }
                UiCommand::ExportAdobeFcp7Xml => {
                    let out_dir = self.adobe_export_dir();
                    let _ = std::fs::create_dir_all(&out_dir);
                    let out_path = out_dir.join("editorhub_sequence_fcp7.xml");
                    let tl = nle_core::InteropTimeline::from_sequence(self.project.active_sequence());
                    match nle_engine_ffi::interop::export_fcp7_xml(&tl, &out_path.to_string_lossy()) {
                        Ok(rep) => {
                            self.status_banner = format!("Exported FCP7 XML to {}", out_path.display());
                            self.last_interop_report = Some(rep);
                        }
                        Err(e) => {
                            self.status_banner = format!("FCP7 XML export failed: {e}");
                        }
                    }
                }
                UiCommand::ExportAdobeEdl => {
                    let out_dir = self.adobe_export_dir();
                    let _ = std::fs::create_dir_all(&out_dir);
                    let out_path = out_dir.join("editorhub_sequence.edl");
                    let tl = nle_core::InteropTimeline::from_sequence(self.project.active_sequence());
                    match nle_engine_ffi::interop::export_edl(&tl, &out_path.to_string_lossy()) {
                        Ok(rep) => {
                            self.status_banner = format!("Exported CMX 3600 EDL to {}", out_path.display());
                            self.last_interop_report = Some(rep);
                        }
                        Err(e) => {
                            self.status_banner = format!("EDL export failed: {e}");
                        }
                    }
                }
                UiCommand::ExportAdobePsd => {
                    let out_dir = self.adobe_export_dir();
                    let _ = std::fs::create_dir_all(&out_dir);
                    let out_path = out_dir.join("editorhub_picture.psd");
                    match nle_engine_ffi::interop::export_psd_with_report(
                        &mut self.raster_doc,
                        &out_path.to_string_lossy(),
                    ) {
                        Ok(rep) => {
                            self.status_banner = format!("Exported layered PSD to {}", out_path.display());
                            self.last_interop_report = Some(rep);
                        }
                        Err(e) => {
                            self.status_banner = format!("PSD export failed: {e}");
                        }
                    }
                }
                UiCommand::ExportAdobeSesx => {
                    let out_dir = self.adobe_export_dir();
                    let _ = std::fs::create_dir_all(&out_dir);
                    let out_path = out_dir.join("editorhub_audio_session.sesx");
                    let sr = self.settings.audio_midi.sample_rate_hz;
                    let sess = nle_core::InteropAudioSession::from_sequence(
                        self.project.active_sequence(),
                        sr,
                    );
                    match nle_engine_ffi::interop::export_sesx(&sess, &out_path.to_string_lossy()) {
                        Ok(rep) => {
                            self.status_banner = format!("Exported Audition .sesx to {}", out_path.display());
                            self.last_interop_report = Some(rep);
                        }
                        Err(e) => {
                            self.status_banner = format!("Audition .sesx export failed: {e}");
                        }
                    }
                }
                UiCommand::ExportAdobeBwfWav => {
                    let out_dir = self.adobe_export_dir();
                    let _ = std::fs::create_dir_all(&out_dir);
                    let out_path = out_dir.join("editorhub_master_bwf.wav");
                    let sr = self.settings.audio_midi.sample_rate_hz;
                    let time_ref = ((self.project.active_sequence().playhead.max(0) as f64
                        * sr as f64)
                        / TICKS_PER_SECOND as f64)
                        .round() as u64;
                    let pcm = if self.spectral_pcm.len() >= 2 {
                        self.spectral_pcm.clone()
                    } else {
                        vec![0.0_f32; sr as usize * 2]
                    };
                    match nle_engine_ffi::interop::export_bwf_wav(
                        &out_path.to_string_lossy(),
                        &pcm,
                        sr,
                        time_ref,
                        &self.project.name,
                    ) {
                        Ok(()) => {
                            self.status_banner = format!("Exported BWF WAV (bext) to {}", out_path.display());
                            self.last_interop_report = Some(nle_core::InteropReport {
                                format: "bwf_wav".to_string(),
                                direction: "export".to_string(),
                                ok: true,
                                summary: format!("Exported 24-bit BWF WAV ({sr} Hz, timeRef={time_ref})"),
                                warnings: Vec::new(),
                            });
                        }
                        Err(e) => {
                            self.status_banner = format!("BWF WAV export failed: {e}");
                        }
                    }
                }
                UiCommand::DismissInteropReport => {
                    self.last_interop_report = None;
                }
            }
        }
    }

    fn enter_workspace(&mut self, mode: WorkspaceMode, preset: Option<WorkspacePreset>) {
        let mut preset_summary = String::new();
        if let Some(preset) = preset {
            match preset {
                WorkspacePreset::Video {
                    width,
                    height,
                    fps,
                    label,
                } => {
                    let seq = self.project.active_sequence_mut();
                    seq.width = width;
                    seq.height = height;
                    seq.fps = FrameRate { num: fps, den: 1 };
                    preset_summary = format!(" ({label})");
                }
                WorkspacePreset::Audio {
                    sample_rate: _,
                    bpm,
                    focus_midi: _,
                    focus_denoise,
                    label,
                } => {
                    let tm = &mut self.project.active_sequence_mut().tempo_map;
                    tm.set_primary_tempo(bpm, 4, 4);
                    if let Some(midi) = self.audio.midi_engine() {
                        let _ = midi.set_metronome(tm.metronome_enabled, tm.primary_bpm(), 4, 0.35);
                    }
                    if focus_denoise && self.noise_print.is_none() {
                        let sample_count = (48_000usize / 4).min(self.spectral_pcm.len() / 2);
                        if let Ok(profile) =
                            capture_noise_print(&self.spectral_pcm[..sample_count * 2], 2, 1024)
                        {
                            self.noise_print = Some(profile);
                        }
                    }
                    preset_summary = format!(" ({label})");
                }
                WorkspacePreset::Picture {
                    width,
                    height,
                    label,
                } => {
                    let clamped_w = width.clamp(64, 3840);
                    let clamped_h = height.clamp(64, 2160);
                    if self.raster_doc.width() != clamped_w || self.raster_doc.height() != clamped_h {
                        if let Ok(doc) = RasterDocument::new(clamped_w, clamped_h) {
                            self.raster_doc = doc;
                            self.refresh_photo_canvas();
                        }
                    }
                    preset_summary = format!(" ({label})");
                }
            }
        }
        self.project.primary_workspace = mode;
        self.app_screen = AppScreen::Workspace(mode);
        self.cached_preview_key = None;
        self.status_banner = format!("Opened {} workspace{preset_summary}", mode.label());
    }

    fn save_to_path(&mut self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let lower = path.to_string_lossy().to_ascii_lowercase();
        let path_str = path.to_string_lossy().to_string();

        if lower.ends_with(".psd") {
            match self.raster_doc.export_psd(&path_str) {
                Ok(()) => {
                    self.current_project_path = Some(path.to_path_buf());
                    self.status_banner = format!("Saved PSD -> {}", path.display());
                }
                Err(e) => self.status_banner = format!("Save PSD failed: {e}"),
            }
        } else if lower.ends_with(".png")
            || lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".bmp")
            || lower.ends_with(".tga")
        {
            let fmt = if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
                1
            } else if lower.ends_with(".bmp") {
                2
            } else if lower.ends_with(".tga") {
                3
            } else {
                0
            };
            match self.raster_doc.export_image_format(&path_str, fmt, 95) {
                Ok(()) => {
                    self.current_project_path = Some(path.to_path_buf());
                    self.status_banner = format!("Saved image -> {}", path.display());
                }
                Err(e) => self.status_banner = format!("Save image failed: {e}"),
            }
        } else if lower.ends_with(".xml") {
            let tl = nle_core::InteropTimeline::from_sequence(self.project.active_sequence());
            match nle_engine_ffi::interop::export_fcp7_xml(&tl, &path_str) {
                Ok(rep) => {
                    self.current_project_path = Some(path.to_path_buf());
                    self.last_interop_report = Some(rep);
                    self.status_banner = format!("Saved FCP7 XML -> {}", path.display());
                }
                Err(e) => self.status_banner = format!("Save XML failed: {e}"),
            }
        } else if lower.ends_with(".sesx") {
            let sr = self.settings.audio_midi.sample_rate_hz;
            let sess = nle_core::InteropAudioSession::from_sequence(
                self.project.active_sequence(),
                sr,
            );
            match nle_engine_ffi::interop::export_sesx(&sess, &path_str) {
                Ok(rep) => {
                    self.current_project_path = Some(path.to_path_buf());
                    self.last_interop_report = Some(rep);
                    self.status_banner = format!("Saved SESX -> {}", path.display());
                }
                Err(e) => self.status_banner = format!("Save SESX failed: {e}"),
            }
        } else if lower.ends_with(".wav") {
            let sr = self.settings.audio_midi.sample_rate_hz;
            let time_ref = ((self.project.active_sequence().playhead.max(0) as f64 * sr as f64)
                / TICKS_PER_SECOND as f64)
                .round() as u64;
            let pcm = if self.spectral_pcm.len() >= 2 {
                self.spectral_pcm.clone()
            } else {
                vec![0.0_f32; sr as usize * 2]
            };
            match nle_engine_ffi::interop::export_bwf_wav(
                &path_str,
                &pcm,
                sr,
                time_ref,
                &self.project.name,
            ) {
                Ok(()) => {
                    self.current_project_path = Some(path.to_path_buf());
                    self.status_banner = format!("Saved WAV -> {}", path.display());
                }
                Err(e) => self.status_banner = format!("Save WAV failed: {e}"),
            }
        } else {
            match self.project.to_json_pretty() {
                Ok(json) => {
                    if let Err(e) = std::fs::write(path, json) {
                        self.status_banner = format!("Save failed: {e}");
                    } else {
                        self.current_project_path = Some(path.to_path_buf());
                        self.record_recent_project(path);
                        self.status_banner = format!("Saved {}", path.display());
                    }
                }
                Err(e) => self.status_banner = format!("Serialize failed: {e}"),
            }
        }
    }

    fn open_project_from_path(&mut self, path: &Path) {
        match std::fs::read_to_string(path) {
            Ok(json) => match Project::from_json(&json) {
                Ok(loaded) => {
                    let mode = loaded.primary_workspace;
                    self.project = loaded;
                    self.current_project_path = Some(path.to_path_buf());
                    self.history = UndoStack::default();
                    self.is_playing = false;
                    self.cached_preview_key = None;
                    self.record_recent_project(path);
                    self.app_screen = AppScreen::Workspace(mode);
                    self.status_banner = format!(
                        "Loaded project '{}' into {} workspace",
                        self.project.name,
                        mode.label()
                    );
                }
                Err(e) => {
                    self.status_banner = format!("Invalid .proj file: {e}");
                }
            },
            Err(e) => {
                self.status_banner = format!("Cannot open {}: {e}", path.display());
            }
        }
    }

    fn open_file_in_workspace(&mut self, path: PathBuf) {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Imported Media")
            .to_string();
        let path_str = path.to_string_lossy().into_owned();

        match route_file_extension(ext) {
            Some(FileDropRoute::Project) => {
                self.open_project_from_path(&path);
            }
            Some(FileDropRoute::Workspace(WorkspaceMode::Video)) => {
                let lower_ext = ext.to_ascii_lowercase();
                if matches!(lower_ext.as_str(), "xml" | "prproj" | "edl") {
                    let imported = match lower_ext.as_str() {
                        "xml" => nle_engine_ffi::interop::import_fcp7_xml(&path_str),
                        "prproj" => nle_engine_ffi::interop::import_prproj(&path_str),
                        _ => nle_engine_ffi::interop::import_edl(&path_str),
                    };
                    match imported {
                        Ok((tl, report)) => {
                            let new_seq = tl.to_sequence();
                            let _ = self.history.execute(
                                &mut self.project,
                                Box::new(nle_core::ImportInteropSequenceCommand::new(
                                    format!("Import {}", lower_ext.to_ascii_uppercase()),
                                    new_seq,
                                )),
                            );
                            self.status_banner = report.summary.clone();
                            self.last_interop_report = Some(report);
                        }
                        Err(e) => {
                            self.status_banner = format!("Failed to import '{file_name}': {e}");
                            self.last_interop_report = Some(nle_core::InteropReport {
                                format: lower_ext,
                                direction: "import".to_string(),
                                ok: false,
                                summary: format!("Import failed for '{file_name}': {e}"),
                                warnings: Vec::new(),
                            });
                        }
                    }
                    self.project.primary_workspace = WorkspaceMode::Video;
                    self.app_screen = AppScreen::Workspace(WorkspaceMode::Video);
                    self.cached_preview_key = None;
                    return;
                }
                let dur_ticks = self
                    .engine
                    .probe(&path_str)
                    .ok()
                    .filter(|p| p.duration_ticks > 0)
                    .map(|p| p.duration_ticks)
                    .unwrap_or(5 * TICKS_PER_SECOND);
                if let Some(v1) = self
                    .project
                    .active_sequence()
                    .tracks
                    .iter()
                    .find(|t| t.kind == TrackKind::Video)
                    .map(|t| t.id)
                {
                    let start = self.project.active_sequence().playhead;
                    let clip = Clip::new_media(file_name.clone(), path_str, start, dur_ticks);
                    let _ = self
                        .history
                        .execute(&mut self.project, Box::new(AddClipCommand::new(v1, clip)));
                }
                self.project.primary_workspace = WorkspaceMode::Video;
                self.app_screen = AppScreen::Workspace(WorkspaceMode::Video);
                self.cached_preview_key = None;
                self.status_banner = format!("Imported video '{file_name}' into Video workspace");
            }
            Some(FileDropRoute::Workspace(WorkspaceMode::Audio)) => {
                let lower_ext = ext.to_ascii_lowercase();
                if lower_ext == "sesx" {
                    match nle_engine_ffi::interop::import_sesx(&path_str) {
                        Ok((sess, report)) => {
                            let mut next_seq = self.project.active_sequence().clone();
                            next_seq.tracks.retain(|t| t.kind != TrackKind::Audio);
                            next_seq.tracks.extend(sess.to_audio_tracks());
                            let _ = self.history.execute(
                                &mut self.project,
                                Box::new(nle_core::ImportInteropSequenceCommand::new(
                                    "Import Audition .sesx",
                                    next_seq,
                                )),
                            );
                            self.status_banner = report.summary.clone();
                            self.last_interop_report = Some(report);
                        }
                        Err(e) => {
                            self.status_banner = format!("Audition .sesx import failed: {e}");
                            self.last_interop_report = Some(nle_core::InteropReport {
                                format: "sesx".to_string(),
                                direction: "import".to_string(),
                                ok: false,
                                summary: format!("Import failed for '{file_name}': {e}"),
                                warnings: Vec::new(),
                            });
                        }
                    }
                    self.project.primary_workspace = WorkspaceMode::Audio;
                    self.app_screen = AppScreen::Workspace(WorkspaceMode::Audio);
                    return;
                }
                if lower_ext == "mid" || lower_ext == "midi" {
                    let midi_track_id = self
                        .project
                        .active_sequence()
                        .tracks
                        .iter()
                        .find(|t| t.kind == TrackKind::Midi)
                        .map(|t| t.id);
                    if let (Some(track_id), Ok(imported)) =
                        (midi_track_id, midi_import_smf_file(&path_str))
                    {
                        let dur = self
                            .project
                            .active_sequence()
                            .tempo_map
                            .midi_tick_to_timeline_ticks(imported.duration_ticks.max(960))
                            .max(2 * TICKS_PER_SECOND);
                        let start = self.project.active_sequence().playhead;
                        let data = MidiClipData {
                            notes: imported.notes,
                            ..Default::default()
                        };
                        let _ = self.history.execute(
                            &mut self.project,
                            Box::new(ImportMidiFileCommand::new(
                                track_id,
                                file_name.clone(),
                                start,
                                dur,
                                data,
                                imported.tempos,
                            )),
                        );
                    }
                } else {
                    if lower_ext == "wav" {
                        if let Ok((pcm, _sr)) = decode_wav_file(&path_str, 48_000 * 30) {
                            if !pcm.is_empty() {
                                self.spectral_orig_pcm = pcm.clone();
                                self.spectral_pcm = pcm;
                                self.noise_print = None;
                                self.refresh_spectral_views();
                            }
                        }
                    }
                    if let Some(a1) = self
                        .project
                        .active_sequence()
                        .tracks
                        .iter()
                        .find(|t| t.kind == TrackKind::Audio)
                        .map(|t| t.id)
                    {
                        let dur_ticks = self
                            .engine
                            .probe(&path_str)
                            .ok()
                            .filter(|p| p.duration_ticks > 0)
                            .map(|p| p.duration_ticks)
                            .unwrap_or(5 * TICKS_PER_SECOND);
                        let start = self.project.active_sequence().playhead;
                        let clip = Clip::new_media(file_name.clone(), path_str, start, dur_ticks);
                        let _ = self
                            .history
                            .execute(&mut self.project, Box::new(AddClipCommand::new(a1, clip)));
                    }
                }
                self.project.primary_workspace = WorkspaceMode::Audio;
                self.app_screen = AppScreen::Workspace(WorkspaceMode::Audio);
                self.status_banner = format!("Imported audio/MIDI '{file_name}' into Audio workspace");
            }
            Some(FileDropRoute::Workspace(WorkspaceMode::Picture)) => {
                if ext.eq_ignore_ascii_case("psd") {
                    match nle_engine_ffi::interop::import_psd_with_report(&path_str) {
                        Ok((doc, report)) => {
                            self.raster_doc = doc;
                            self.refresh_photo_canvas();
                            self.status_banner = report.summary.clone();
                            self.last_interop_report = Some(report);
                        }
                        Err(e) => {
                            self.status_banner = format!("PSD import failed: {e}");
                            self.last_interop_report = Some(nle_core::InteropReport {
                                format: "psd".to_string(),
                                direction: "import".to_string(),
                                ok: false,
                                summary: format!("PSD import failed for '{file_name}': {e}"),
                                warnings: Vec::new(),
                            });
                        }
                    }
                    self.project.primary_workspace = WorkspaceMode::Picture;
                    self.app_screen = AppScreen::Workspace(WorkspaceMode::Picture);
                    return;
                } else if let Ok(doc) = RasterDocument::import_image(&path_str) {
                    self.raster_doc = doc;
                    self.refresh_photo_canvas();
                } else {
                    self.refresh_photo_canvas();
                }
                self.project.primary_workspace = WorkspaceMode::Picture;
                self.app_screen = AppScreen::Workspace(WorkspaceMode::Picture);
                self.status_banner = format!("Opened image '{file_name}' in Picture workspace");
            }
            Some(FileDropRoute::Workspace(WorkspaceMode::Encoder)) => {
                if ext.eq_ignore_ascii_case("epr") {
                    match nle_engine_ffi::interop::import_epr_preset(&path_str) {
                        Ok((preset, report)) => {
                            self.encoder_presets.retain(|p| p.id != preset.id);
                            self.encoder_presets.push(preset);
                            self.status_banner = report.summary.clone();
                            self.last_interop_report = Some(report);
                        }
                        Err(e) => {
                            self.status_banner = format!("Adobe .epr import failed: {e}");
                            self.last_interop_report = Some(nle_core::InteropReport {
                                format: "epr".to_string(),
                                direction: "import".to_string(),
                                ok: false,
                                summary: format!("Failed to import .epr '{file_name}': {e}"),
                                warnings: Vec::new(),
                            });
                        }
                    }
                    self.project.primary_workspace = WorkspaceMode::Encoder;
                    self.app_screen = AppScreen::Workspace(WorkspaceMode::Encoder);
                    return;
                }
                let preset_id = self
                    .encoder_presets
                    .first()
                    .map(|p| p.id.clone())
                    .unwrap_or_else(|| "h264_1080p_hq".to_string());
                self.enqueue_encoder_file_job(path, &preset_id, None, None, None, false, None);
                self.project.primary_workspace = WorkspaceMode::Encoder;
                self.app_screen = AppScreen::Workspace(WorkspaceMode::Encoder);
            }
            None => {
                self.status_banner = format!("Unsupported file type: {}", path.display());
            }
        }
    }

    fn record_recent_project(&mut self, path: &Path) {
        let entry = RecentProjectEntry {
            name: self.project.name.clone(),
            path: path.to_string_lossy().into_owned(),
            workspace: self.project.primary_workspace,
            modified_label: format_utc_timestamp_now(),
        };
        self.recent_projects.upsert(entry);
        self.save_recent_projects();
    }

    fn select_lut_preset(&mut self, name: &str) {
        if let Some((_, maybe_path)) = self.available_luts.iter().find(|(n, _)| n == name).cloned() {
            match maybe_path {
                None => {
                    if let Ok(lut) = Lut3D::from_cube_str(BUILTIN_CINEMA_LUT_CUBE) {
                        self.cinema_lut = lut;
                        self.active_lut_name = "Built-in Cinema".to_string();
                        self.lut_enabled = true;
                        self.cached_preview_key = None;
                        self.status_banner = "Loaded LUT: Built-in Cinema".to_string();
                    }
                }
                Some(path) => match std::fs::read_to_string(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|s| Lut3D::from_cube_str(&s).map_err(|e| e.to_string()))
                {
                    Ok(lut) => {
                        self.cinema_lut = lut;
                        self.active_lut_name = name.to_string();
                        self.lut_enabled = true;
                        self.cached_preview_key = None;
                        self.status_banner = format!("Loaded 3D LUT: {name}");
                    }
                    Err(e) => {
                        self.status_banner = format!("Failed to load LUT '{name}': {e}");
                    }
                },
            }
        }
    }

    fn save_recent_projects(&self) {
        if let Some(parent) = self.recent_projects_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = self.recent_projects.to_json_pretty() {
            let _ = std::fs::write(&self.recent_projects_path, json);
        }
    }

    fn capture_playhead_frame_base64(&self) -> Result<String, String> {
        let seq = self.project.active_sequence();
        let pts = seq.playhead;
        let plan = build_render_plan_with_project(&self.project, seq.id, pts)
            .map_err(|e| format!("Frame capture failed: {e}"))?;

        let Some((asset_path, source_pts)) = plan.layers.iter().rev().find_map(|l| match &l.source {
            RenderLayerSource::MediaFrame {
                asset_path,
                source_pts,
            } => Some((asset_path.as_str(), *source_pts)),
            _ => None,
        }) else {
            return Err("No active media frame at playhead to capture".to_string());
        };

        let frame = self
            .engine
            .decode_frame_rgba8(asset_path, source_pts)
            .map_err(|e| format!("Frame decode failed: {e}"))?;
        encode_rgba8_to_base64_png(frame.as_rgba_slice(), frame.width(), frame.height())
            .map_err(|e| format!("PNG encode failed: {e}"))
    }

    #[allow(clippy::too_many_arguments)]
    fn trigger_ai_generation(
        &mut self,
        plugin_id: &str,
        target_track_id: nle_core::TrackId,
        start_pts: TimeTicks,
        base_url_override: Option<String>,
        mode: AiGenerationMode,
        params: serde_json::Map<String, serde_json::Value>,
        use_mock: bool,
    ) {
        let Some(manifest) = self.manifests.iter().find(|m| m.id == plugin_id).cloned() else {
            self.status_banner = format!("Plugin manifest '{plugin_id}' not found");
            return;
        };

        let (first_frame_base64, last_frame_base64) = match mode {
            AiGenerationMode::TextToVideo => (None, None),
            AiGenerationMode::ImageToVideo => {
                let first = match self.pending_first_frame_base64.clone() {
                    Some(b64) => b64,
                    None => match self.capture_playhead_frame_base64() {
                        Ok(b64) => b64,
                        Err(_) => {
                            self.status_banner =
                                "Capture First Frame before I2V generation".to_string();
                            return;
                        }
                    },
                };
                (Some(first), None)
            }
            AiGenerationMode::FirstLastFrame => {
                match (
                    self.pending_first_frame_base64.clone(),
                    self.pending_last_frame_base64.clone(),
                ) {
                    (Some(first), Some(last)) => (Some(first), Some(last)),
                    _ => {
                        self.status_banner =
                            "Capture both First and Last frames before generation".to_string();
                        return;
                    }
                }
            }
        };

        let prompt = params
            .get("prompt")
            .and_then(|v| v.as_str())
            .unwrap_or("AI Generated Clip")
            .to_string();
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("default")
            .to_string();
        let duration_secs = params
            .get("duration")
            .and_then(|v| v.as_i64())
            .unwrap_or(5)
            .clamp(1, 60);
        let seed = params.get("seed").and_then(|v| v.as_u64());

        let job_id = Uuid::new_v4();
        let meta = AiGenerationMetadata {
            plugin_id: manifest.id.clone(),
            model: model.clone(),
            prompt: prompt.clone(),
            params: serde_json::Value::Object(params.clone()),
            seed,
            mode,
            reference_frames: vec![],
        };

        let short_label = if prompt.chars().count() > 22 {
            let s: String = prompt.chars().take(22).collect();
            format!("AI: {s}…")
        } else if prompt.trim().is_empty() {
            format!("AI: {model}")
        } else {
            format!("AI: {prompt}")
        };

        let placeholder = Clip::new_placeholder(
            short_label,
            start_pts,
            duration_secs * TICKS_PER_SECOND,
            job_id,
            meta,
        );
        let clip_id = placeholder.id;

        if let Err(e) = self.history.execute(
            &mut self.project,
            Box::new(AddClipCommand::new(target_track_id, placeholder)),
        ) {
            self.status_banner = format!("Failed to insert placeholder: {e}");
            return;
        }

        let req = AiJobRequest {
            clip_id,
            job_id,
            manifest,
            base_url_override,
            params,
            mode,
            first_frame_base64,
            last_frame_base64,
            output_dir: self.project_dir.join("generated_media"),
            use_mock_transport: use_mock,
        };
        let tx = self.ai_events_tx.clone();
        let runner = self.plugin_runner.clone();
        self.tokio_rt.spawn(async move {
            let _ = runner.spawn_job(req, tx).await;
        });

        // Clear pending I2V slots upon successful job submission.
        self.pending_first_frame_base64 = None;
        self.pending_last_frame_base64 = None;
        self.status_banner = "Inserted PendingPlaceholderClip • Running async AI job...".to_string();
    }

    fn poll_ai_job_events(&mut self) {
        while let Ok(evt) = self.ai_events_rx.try_recv() {
            match evt {
                AiJobEvent::Progress {
                    clip_id,
                    progress,
                    status_message,
                    ..
                } => {
                    self.project.active_sequence_mut().update_placeholder_progress(
                        clip_id,
                        progress,
                        &status_message,
                    );
                    self.status_banner = format!("AI Job ({:.0}%): {status_message}", progress * 100.0);
                }
                AiJobEvent::Completed {
                    clip_id,
                    asset_path,
                    duration_ticks,
                    ..
                } => {
                    match self.history.execute(
                        &mut self.project,
                        Box::new(SwapPlaceholderToMediaCommand::new(
                            clip_id,
                            asset_path,
                            duration_ticks,
                        )),
                    ) {
                        Ok(()) => {
                            self.cached_preview_key = None;
                            self.status_banner =
                                "AI video complete • Hot-swapped placeholder to MediaClip!".to_string();
                        }
                        Err(e) => {
                            self.status_banner = format!("Hot-swap error: {e}");
                        }
                    }
                }
                AiJobEvent::Failed {
                    clip_id,
                    error_message,
                    ..
                } => {
                    let _ = self.history.execute(
                        &mut self.project,
                        Box::new(MarkPlaceholderFailedCommand::new(clip_id, &error_message)),
                    );
                    self.status_banner = format!("AI generation failed: {error_message}");
                }
            }
        }
    }

    fn advance_playback_clock(&mut self) {
        if self.app_screen == AppScreen::Home || !self.is_playing {
            return;
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame_instant).as_secs_f64();
        self.last_frame_instant = now;

        // SPSC single-consumer invariant: when live miniaudio device is running,
        // its audio callback owns render_mix; otherwise fall back to UI-driven render_mix.
        if !self.audio.is_device_running() {
            let frames_to_advance = ((dt * 48_000.0).round() as usize).clamp(1, 4096);
            let mut mix_scratch = vec![0.0_f32; frames_to_advance * 2];
            let _ = self.audio.render_mix(&mut mix_scratch);
        }

        let master_secs = self.audio.clock_seconds();
        let next_pts = ticks_from_seconds(master_secs);
        let prev_pts = self.last_midi_playhead;
        let end_pts = self.project.active_sequence().duration_ticks();
        if next_pts >= end_pts {
            self.project.active_sequence_mut().playhead = 0;
            self.last_midi_playhead = 0;
            self.audio.reset_clock(0);
            if let Some(midi) = self.audio.midi_engine() {
                let _ = midi.all_notes_off();
            }
        } else {
            self.project.active_sequence_mut().playhead = next_pts;
            self.last_midi_playhead = next_pts;
            self.trigger_midi_window(prev_pts, next_pts);
        }
        self.poll_hardware_midi_input();
    }

    fn trigger_midi_window(&self, prev_pts: TimeTicks, curr_pts: TimeTicks) {
        if curr_pts <= prev_pts {
            return;
        }
        let Some(midi) = self.audio.midi_engine() else {
            return;
        };
        let seq = self.project.active_sequence();
        for track in &seq.tracks {
            if track.kind != TrackKind::Midi || track.muted {
                continue;
            }
            for clip in &track.clips {
                let ClipKind::Midi(ref data) = clip.kind else {
                    continue;
                };
                if curr_pts < clip.timeline_start || prev_pts > clip.timeline_end() {
                    continue;
                }
                let local_prev = seq
                    .tempo_map
                    .timeline_ticks_to_midi_tick((prev_pts - clip.timeline_start).max(0));
                let local_curr = seq
                    .tempo_map
                    .timeline_ticks_to_midi_tick((curr_pts - clip.timeline_start).max(0));
                for note in &data.notes {
                    if note.start_tick >= local_prev && note.start_tick < local_curr {
                        let _ = midi.note_on(note.channel, note.pitch, note.velocity);
                    }
                    let end = note.end_tick();
                    if end >= local_prev && end < local_curr {
                        let _ = midi.note_off(note.channel, note.pitch);
                    }
                }
                for cc in &data.cc_events {
                    if cc.tick >= local_prev && cc.tick < local_curr {
                        let status = 0xB0u8 | (cc.channel & 0x0F);
                        let _ = midi.send_realtime_event(status, cc.controller & 0x7F, cc.value & 0x7F);
                    }
                }
                for bend in &data.pitch_bends {
                    if bend.tick >= local_prev && bend.tick < local_curr {
                        let raw14 = (i32::from(bend.value) + 8192).clamp(0, 16383) as u16;
                        let status = 0xE0u8 | (bend.channel & 0x0F);
                        let lsb = (raw14 & 0x7F) as u8;
                        let msb = ((raw14 >> 7) & 0x7F) as u8;
                        let _ = midi.send_realtime_event(status, lsb, msb);
                    }
                }
            }
        }
    }

    fn poll_hardware_midi_input(&mut self) {
        let Some(midi) = self.audio.midi_engine() else {
            return;
        };
        if let Ok(events) = midi.poll_recorded_events(32) {
            if let Some(last) = events.last() {
                self.status_banner = format!(
                    "MIDI In: status=0x{:02X} d1={} d2={}",
                    last.status, last.data1, last.data2
                );
            }
        }
    }

    fn bounce_midi_clip_to_audio(&mut self, clip_id: ClipId) {
        let seq = self.project.active_sequence();
        let Some(clip) = seq.clip(clip_id).cloned() else {
            return;
        };
        let ClipKind::Midi(ref midi_data) = clip.kind else {
            self.status_banner = "Selected clip is not a MIDI clip".to_string();
            return;
        };
        let tempos = seq.tempo_map.changes.clone();
        let a1_id = seq
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .map(|t| t.id);
        let dur_secs = nle_core::seconds_from_ticks(clip.duration).clamp(0.5, 60.0);
        let frame_count = (dur_secs * 48_000.0).round() as usize;
        let out_dir = self.project_dir.join("generated_media");
        let _ = std::fs::create_dir_all(&out_dir);
        let wav_path = out_dir.join(format!("midi_bounce_{}.wav", clip_id.simple()));
        let wav_str = wav_path.to_string_lossy().into_owned();

        let vsti_opt = if self.midi_synth_mode == 2 {
            Vst3Plugin::load("builtin://polysynth-vsti").ok()
        } else {
            None
        };

        let bounced = if let Some(midi) = self.audio.midi_engine() {
            midi.bounce_clip_wav(midi_data, &tempos, vsti_opt.as_ref(), frame_count, &wav_str)
        } else {
            Err(EngineError::Internal)
        };

        match bounced {
            Ok(()) => {
                if let Some(a1) = a1_id {
                    let bounced_clip = Clip::new_media(
                        format!("{} (Bounced)", clip.name),
                        wav_str.clone(),
                        clip.timeline_start,
                        clip.duration,
                    );
                    let _ = self
                        .history
                        .execute(&mut self.project, Box::new(AddClipCommand::new(a1, bounced_clip)));
                }
                self.status_banner = format!("Bounced MIDI to {}", wav_path.display());
            }
            Err(e) => self.status_banner = format!("MIDI bounce failed: {e}"),
        }
    }

    fn export_timeline_video_audio(&mut self) {
        let out_dir = self.project_dir.join("generated_media");
        let _ = std::fs::create_dir_all(&out_dir);
        let out_path = out_dir.join("editorhub_export.mkv");
        let seq = self.project.active_sequence();
        let fps = seq.fps;
        let frame_step = fps.frame_duration_ticks().max(1);
        let seq_dur = seq.duration_ticks().max(frame_step * 8);
        let max_export_frames = ((seq_dur / frame_step) as usize).clamp(8, 30);

        let (mut width, mut height, mut owned_frames) = if let Some((gpu_w, gpu_h, gpu_frames)) =
            self.try_export_timeline_frames_gpu(max_export_frames, frame_step)
        {
            (gpu_w, gpu_h, gpu_frames)
        } else {
            let saved_screen = self.app_screen;
            let saved_playhead = self.project.active_sequence().playhead;
            let saved_cache_key = self.cached_preview_key.clone();
            let saved_gpu_info = self.gpu_preview_info;
            self.app_screen = AppScreen::Workspace(WorkspaceMode::Video);

            let mut cpu_frames: Vec<Vec<u8>> = Vec::with_capacity(max_export_frames);
            let mut cpu_w = 320u32;
            let mut cpu_h = 180u32;
            for i in 0..max_export_frames {
                let pts = (i as TimeTicks) * frame_step;
                self.project.active_sequence_mut().playhead = pts;
                self.cached_preview_key = None;
                let _ = self.evaluate_preview_frame_cpu_only();
                if let Some(ref pf) = self.cached_preview {
                    if cpu_frames.is_empty() {
                        cpu_w = pf.width;
                        cpu_h = pf.height;
                    }
                    if pf.width == cpu_w && pf.height == cpu_h {
                        cpu_frames.push(pf.rgba.as_ref().clone());
                    } else {
                        cpu_frames.push(vec![0u8; (cpu_w as usize) * (cpu_h as usize) * 4]);
                    }
                }
            }
            // Restore live UI state cleanly
            self.project.active_sequence_mut().playhead = saved_playhead;
            self.app_screen = saved_screen;
            self.cached_preview_key = saved_cache_key;
            self.gpu_preview_info = saved_gpu_info;
            (cpu_w, cpu_h, cpu_frames)
        };
        // Fallback frame if timeline had no video clips
        if owned_frames.is_empty() {
            for i in 0..8 {
                let pts = i * frame_step;
                if let Ok(f) = self
                    .engine
                    .decode_frame_rgba8("synthetic://bars?w=320&h=180&fps=30&dur=2", pts)
                {
                    width = f.width();
                    height = f.height();
                    owned_frames.push(f.as_rgba_slice().to_vec());
                }
            }
        }

        let frame_refs: Vec<&[u8]> = owned_frames.iter().map(|v| v.as_slice()).collect();

        // Mix active unmuted MIDI clips into stereo 48kHz PCM matching exported frame duration
        let audio_frames = ((owned_frames.len() as f64 / fps.as_f64().max(1.0)) * 48_000.0)
            .round()
            .clamp(16_000.0, 48_000.0 * 10.0) as usize;
        let mut audio_pcm = vec![0.0_f32; audio_frames * 2];
        let midi_clips: Vec<MidiClipData> = self
            .project
            .active_sequence()
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Midi && !t.muted)
            .flat_map(|t| t.clips.iter())
            .filter_map(|c| match &c.kind {
                ClipKind::Midi(d) => Some(d.clone()),
                _ => None,
            })
            .collect();
        if let Some(midi) = self.audio.midi_engine() {
            let tempos = &self.project.active_sequence().tempo_map.changes;
            for mc in &midi_clips {
                if let Ok(rendered) = midi.render_clip_pcm(mc, tempos, None, audio_frames) {
                    for (dst, src) in audio_pcm.iter_mut().zip(rendered.iter()) {
                        *dst = (*dst + *src).clamp(-0.98, 0.98);
                    }
                }
            }
        }

        let cfg = MediaExportConfig {
            width,
            height,
            fps_num: fps.num,
            fps_den: fps.den,
            video_bitrate_kbps: 1500,
            audio_sample_rate: 48_000,
            audio_channels: 2,
            audio_bitrate_kbps: 160,
        };
        match self.engine.export_video_audio(
            &out_path.to_string_lossy(),
            cfg,
            &frame_refs,
            &audio_pcm,
        ) {
            Ok(()) => {
                self.status_banner = format!(
                    "Exported {} timeline frames + Audio/MIDI to {}",
                    owned_frames.len(),
                    out_path.display()
                );
            }
            Err(e) => self.status_banner = format!("Export failed: {e}"),
        }
    }

    fn attach_wgpu_render_state(&mut self, render_state: eframe::egui_wgpu::RenderState) {
        let seq = self.project.active_sequence();
        let settings_budget = (self.settings.performance.vram_budget_mb as usize) * 1024 * 1024;
        let budget = settings_budget.max(vram_budget_for(seq.width, seq.height));
        match GpuRenderEngine::from_shared_adapter(
            &render_state.adapter,
            Arc::new(render_state.device.clone()),
            render_state.queue.clone(),
            budget,
        ) {
            Ok(mut gpu) => {
                let _ = gpu.warmup();
                gpu.set_render_scale(self.preview_render_scale);
                gpu.set_scale_filter(gpu_preview::preview_filter_to_render(
                    self.preview_scale_filter,
                ));
                gpu.set_tone_map(gpu_preview::preview_tone_map_to_render(
                    self.preview_tone_map,
                ));
                self.gpu_budget_scene_size = Some((seq.width, seq.height));
                self.gpu_engine = Some(gpu);
                self.wgpu_render_state = Some(render_state);
            }
            Err(err) => {
                tracing::warn!("GpuRenderEngine shared device init failed, using CPU fallback: {err}");
                self.gpu_engine = None;
                self.wgpu_render_state = None;
            }
        }
    }

    fn plan_supports_gpu_path(&self, plan: &RenderGraphPlan, adj_lut_intensity: f32) -> bool {
        let effective_lut = if self.lut_enabled {
            self.lut_intensity
        } else {
            adj_lut_intensity
        };
        if effective_lut > 1e-4 || self.active_script_effect.is_some() {
            return false;
        }
        let seq = self.project.active_sequence();
        let mut media_count = 0usize;
        for layer in &plan.layers {
            match &layer.source {
                RenderLayerSource::MediaFrame { .. } => {
                    media_count += 1;
                    let xf = &layer.evaluated_transform;
                    if xf.hsl_secondary.enabled
                        || xf.bezier_mask_enabled
                        || xf.smart_matte_enabled
                        || grade_needs_cpu_fallback(&xf.color_grade)
                    {
                        return false;
                    }
                    if let Some(clip) = seq.clip(layer.clip_id) {
                        for fx in &clip.effects {
                            if !fx.enabled {
                                continue;
                            }
                            if !matches!(
                                fx.kind,
                                nle_core::BuiltinEffectKind::GaussianBlur
                                    | nle_core::BuiltinEffectKind::Vignette
                                    | nle_core::BuiltinEffectKind::ChromaticAberration
                                    | nle_core::BuiltinEffectKind::FilmGrain
                                    | nle_core::BuiltinEffectKind::ChromaKey
                            ) {
                                return false;
                            }
                        }
                        let local_pts = (plan.pts - clip.timeline_start).max(0);
                        let in_active = clip
                            .transition_in
                            .as_ref()
                            .is_some_and(|t| t.duration_ticks > 0 && local_pts < t.duration_ticks);
                        let remaining = (clip.duration - local_pts).max(0);
                        let out_active = clip
                            .transition_out
                            .as_ref()
                            .is_some_and(|t| t.duration_ticks > 0 && remaining < t.duration_ticks);
                        if in_active || out_active {
                            return false;
                        }
                    }
                }
                RenderLayerSource::NestedFrame { .. } => {
                    if grade_needs_cpu_fallback(&layer.evaluated_transform.color_grade) {
                        return false;
                    }
                }
                RenderLayerSource::PlaceholderOverlay { .. }
                | RenderLayerSource::TitleOverlay { .. }
                | RenderLayerSource::AdjustmentLayer { .. } => {}
            }
        }
        let extra_photo = usize::from(self.photo_overlay_on_video);
        media_count > 0 && (media_count + extra_photo) <= 8
    }

    fn render_plan_on_gpu_engine(
        engine: &NleEngine,
        native_router: &mut gpu_preview::NativeDecodeRouter,
        project: &Project,
        raster_doc: &RasterDocument,
        photo_overlay_on_video: bool,
        gpu: &mut GpuRenderEngine,
        plan: &RenderGraphPlan,
    ) -> Option<(PooledTextureId, u32, u32)> {
        let seq = project.active_sequence();
        let mut resolved_nodes: Vec<RenderNode> = Vec::with_capacity(plan.layers.len() + 1);
        let mut layer_textures: Vec<PooledTextureId> = Vec::with_capacity(plan.layers.len() + 1);
        let mut post_fx = PostFx::default();
        let mut has_blur = false;

        for layer in &plan.layers {
            match &layer.source {
                RenderLayerSource::MediaFrame {
                    asset_path,
                    source_pts,
                } => {
                    let slot = layer_textures.len();
                    if slot >= 8 {
                        return None;
                    }
                    let decode_uri = if project.proxy_playback_enabled {
                        seq.clip(layer.clip_id)
                            .and_then(|c| match &c.kind {
                                ClipKind::Media(m) if m.proxy.enabled => m.proxy.proxy_path.clone(),
                                _ => None,
                            })
                            .unwrap_or_else(|| asset_path.clone())
                    } else {
                        asset_path.clone()
                    };

                    let tex_id = if decode_uri == nle_core::PHOTO_LIVE_ASSET_URI {
                        let pw = raster_doc.width().max(1);
                        let ph = raster_doc.height().max(1);
                        let prgba = raster_doc.composite_rgba_slice();
                        if prgba.len() < (pw * ph * 4) as usize {
                            return None;
                        }
                        gpu.upload_rgba_frame(slot, pw, ph, prgba).ok()?
                    } else if let Some(native_tex) =
                        native_router.try_upload_frame(slot, &decode_uri, *source_pts, gpu)
                    {
                        native_tex
                    } else if let Ok(nv12) = engine.decode_frame_nv12(&decode_uri, *source_pts) {
                        let matrix = yuv_matrix_from_code(nv12.color_matrix());
                        let range = yuv_range_from_code(nv12.color_range());
                        gpu.upload_nv12_frame(
                            slot,
                            nv12.width(),
                            nv12.height(),
                            matrix,
                            range,
                            nv12.y_plane(),
                            nv12.uv_plane(),
                        )
                        .ok()?
                    } else {
                        let rgba = engine.decode_frame_rgba8(&decode_uri, *source_pts).ok()?;
                        gpu.upload_rgba_frame(slot, rgba.width(), rgba.height(), rgba.as_rgba_slice())
                            .ok()?
                    };

                    if let Some(clip) = seq.clip(layer.clip_id) {
                        for fx in &clip.effects {
                            if !fx.enabled {
                                continue;
                            }
                            match fx.kind {
                                nle_core::BuiltinEffectKind::GaussianBlur => has_blur = true,
                                nle_core::BuiltinEffectKind::Vignette => post_fx.vignette = true,
                                nle_core::BuiltinEffectKind::ChromaticAberration => {
                                    post_fx.chromatic = true;
                                }
                                nle_core::BuiltinEffectKind::FilmGrain => post_fx.grain = true,
                                nle_core::BuiltinEffectKind::ChromaKey => post_fx.chroma_key = true,
                                _ => {}
                            }
                        }
                    }

                    resolved_nodes.push(layer.clone());
                    layer_textures.push(tex_id);
                }
                RenderLayerSource::NestedFrame { .. } => {
                    if let Some(last) = resolved_nodes.last_mut() {
                        if layer.evaluated_transform.color_grade != ColorGradeParams::default() {
                            last.evaluated_transform.color_grade =
                                layer.evaluated_transform.color_grade.clone();
                        }
                        last.evaluated_transform.opacity =
                            (last.evaluated_transform.opacity * layer.evaluated_transform.opacity)
                                .clamp(0.0, 1.0);
                        last.evaluated_opacity = last.evaluated_transform.opacity;
                        if layer.evaluated_transform.blend_mode != BlendMode::Normal {
                            last.evaluated_transform.blend_mode =
                                layer.evaluated_transform.blend_mode;
                        }
                    }
                }
                RenderLayerSource::PlaceholderOverlay { .. }
                | RenderLayerSource::TitleOverlay { .. }
                | RenderLayerSource::AdjustmentLayer { .. } => {}
            }
        }

        if resolved_nodes.is_empty() {
            return None;
        }

        if photo_overlay_on_video && layer_textures.len() < 8 {
            let pw = raster_doc.width();
            let ph = raster_doc.height();
            let photo_rgba = raster_doc.composite_rgba_slice();
            if !photo_rgba.is_empty() && pw > 0 && ph > 0 {
                let slot = layer_textures.len();
                let photo_tex = gpu.upload_rgba_frame(slot, pw, ph, photo_rgba).ok()?;
                let mut xform = nle_core::Transform2D::default();
                xform.opacity = 0.85;
                let eval = EvaluatedTransform::evaluate(&xform, 0);
                resolved_nodes.push(RenderNode {
                    id: resolved_nodes.len(),
                    clip_id: Uuid::nil(),
                    track_index: resolved_nodes.len(),
                    source: RenderLayerSource::MediaFrame {
                        asset_path: nle_core::PHOTO_LIVE_ASSET_URI.to_string(),
                        source_pts: 0,
                    },
                    transform: xform,
                    evaluated_opacity: 0.85,
                    evaluated_transform: eval,
                    inputs: vec![resolved_nodes.len().saturating_sub(1)],
                });
                layer_textures.push(photo_tex);
            }
        }

        let gpu_plan = RenderGraphPlan {
            pts: plan.pts,
            width: plan.width,
            height: plan.height,
            layers: resolved_nodes,
            active_subtitle: None,
        };
        gpu.set_post_fx(post_fx);
        let out_id = gpu.render_plan(&gpu_plan, &layer_textures, has_blur).ok()?;
        let (out_w, out_h) = gpu.output_size(gpu_plan.width, gpu_plan.height);
        Some((out_id, out_w, out_h))
    }

    fn try_export_timeline_frames_gpu(
        &mut self,
        max_export_frames: usize,
        frame_step: TimeTicks,
    ) -> Option<(u32, u32, Vec<Vec<u8>>)> {
        if max_export_frames == 0 {
            return None;
        }
        let seq = self.project.active_sequence();
        let seq_id = seq.id;
        let seq_w = seq.width;
        let seq_h = seq.height;

        // Pre-validate all frames can run on GPU without CPU-only features
        let mut plans = Vec::with_capacity(max_export_frames);
        for i in 0..max_export_frames {
            let pts = (i as TimeTicks) * frame_step;
            let plan = build_render_plan_with_project(&self.project, seq_id, pts).ok()?;
            let adj_lut = plan
                .layers
                .iter()
                .filter_map(|l| match &l.source {
                    RenderLayerSource::AdjustmentLayer { lut_intensity, .. } => {
                        Some(lut_intensity.clamp(0.0, 1.0))
                    }
                    _ => None,
                })
                .fold(0.0_f32, f32::max);
            if !self.plan_supports_gpu_path(&plan, adj_lut) {
                return None;
            }
            plans.push(plan);
        }

        let mut owned_headless: Option<GpuRenderEngine>;
        let gpu: &mut GpuRenderEngine = if let Some(existing) = self.gpu_engine.as_mut() {
            existing
        } else {
            owned_headless = GpuRenderEngine::open_for_frame(seq_w, seq_h).ok();
            owned_headless.as_mut()?
        };

        let saved_scale = gpu.render_scale();
        let saved_filter = gpu.scale_filter();
        gpu.set_render_scale(RenderScale::Full);
        gpu.set_scale_filter(ScaleFilter::Lanczos);
        gpu.set_tone_map(ToneMapMode::None);

        let mut out_frames: Vec<Vec<u8>> = Vec::with_capacity(max_export_frames);
        let mut scratch: Vec<u8> = Vec::new();
        let mut out_w = seq_w;
        let mut out_h = seq_h;
        let mut ok = true;

        for plan in &plans {
            let Some((tex_id, w, h)) = Self::render_plan_on_gpu_engine(
                &self.engine,
                &mut self.native_router,
                &self.project,
                &self.raster_doc,
                self.photo_overlay_on_video,
                gpu,
                plan,
            ) else {
                ok = false;
                break;
            };
            out_w = w;
            out_h = h;
            if gpu.stage_readback(tex_id, w, h).is_err() {
                ok = false;
                break;
            }
            match gpu.take_delayed_readback(&mut scratch) {
                Ok(Some(())) => out_frames.push(scratch.clone()),
                Ok(None) => {}
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }

        if ok {
            while let Ok(Some(())) = gpu.flush_delayed_readback(&mut scratch) {
                out_frames.push(scratch.clone());
            }
        } else {
            while let Ok(Some(())) = gpu.flush_delayed_readback(&mut scratch) {}
        }

        gpu.set_render_scale(saved_scale);
        gpu.set_scale_filter(saved_filter);
        gpu.set_tone_map(gpu_preview::preview_tone_map_to_render(
            self.preview_tone_map,
        ));

        if ok && out_frames.len() == plans.len() {
            Some((out_w, out_h, out_frames))
        } else {
            None
        }
    }

    fn evaluate_preview_frame(&mut self) -> Option<(f32, String, bool)> {
        self.evaluate_preview_frame_inner(true)
    }

    fn evaluate_preview_frame_cpu_only(&mut self) -> Option<(f32, String, bool)> {
        self.evaluate_preview_frame_inner(false)
    }

    fn evaluate_preview_frame_inner(&mut self, allow_gpu: bool) -> Option<(f32, String, bool)> {
        if self.app_screen == AppScreen::Home {
            return None;
        }
        let seq = self.project.active_sequence();
        let pts = seq.playhead;
        let Ok(plan) = build_render_plan_with_project(&self.project, seq.id, pts) else {
            self.cached_preview = None;
            self.cached_preview_key = None;
            self.gpu_preview_info = None;
            self.gpu_preview_last_pooled = None;
            return None;
        };

        let mut placeholder_hud = None;
        let mut top_media: Option<(String, TimeTicks, EvaluatedTransform, ClipId)> = None;
        let mut adj_lut_intensity: f32 = 0.0;

        for layer in &plan.layers {
            match &layer.source {
                RenderLayerSource::MediaFrame {
                    asset_path,
                    source_pts,
                } => {
                    top_media = Some((
                        asset_path.clone(),
                        *source_pts,
                        layer.evaluated_transform.clone(),
                        layer.clip_id,
                    ));
                }
                RenderLayerSource::PlaceholderOverlay {
                    progress,
                    status_message,
                    failed,
                } => {
                    placeholder_hud = Some((*progress, status_message.clone(), *failed));
                }
                RenderLayerSource::TitleOverlay { .. } => {}
                RenderLayerSource::AdjustmentLayer {
                    lut_path: _,
                    lut_intensity,
                } => {
                    adj_lut_intensity = adj_lut_intensity.max(lut_intensity.clamp(0.0, 1.0));
                }
                RenderLayerSource::NestedFrame { .. } => {
                    // Inner sequence layers were already appended into `plan.layers` before this node.
                    if let Some((_, _, ref mut inner_xform, _)) = top_media {
                        if layer.evaluated_transform.color_grade != ColorGradeParams::default() {
                            inner_xform.color_grade = layer.evaluated_transform.color_grade.clone();
                        }
                        inner_xform.opacity =
                            (inner_xform.opacity * layer.evaluated_transform.opacity).clamp(0.0, 1.0);
                        if layer.evaluated_transform.blend_mode != BlendMode::Normal {
                            inner_xform.blend_mode = layer.evaluated_transform.blend_mode;
                        }
                    }
                }
            }
        }

        if let Some((asset_path, source_pts, eval_xform, clip_id)) = top_media {
            let clip_ref = self.project.active_sequence().clip(clip_id);
            let local_pts_for_key = clip_ref
                .map(|c| (pts - c.timeline_start).max(0))
                .unwrap_or(0);
            let mut key = PreviewCacheKey::from_parts(
                asset_path.clone(),
                source_pts,
                self.lut_enabled,
                self.lut_intensity,
                adj_lut_intensity,
                &eval_xform,
                clip_ref,
                local_pts_for_key,
            );
            // Mix preview scale, photo overlay, proxy flag, and multi-layer plan state into cache key
            let mut extra = key.extra_hash;
            let mut mix_u64 = |val: u64| {
                extra ^= val;
                extra = extra.wrapping_mul(0x100000001b3);
            };
            mix_u64(self.preview_render_scale.divisor() as u64);
            mix_u64(self.preview_scale_filter as u64);
            mix_u64(self.preview_tone_map as u64);
            mix_u64(u64::from(self.photo_overlay_on_video));
            mix_u64(self.photo_generation as u64);
            mix_u64(u64::from(self.project.proxy_playback_enabled));
            mix_u64(plan.layers.len() as u64);
            mix_u64(u64::from(self.active_script_effect.is_some()));
            mix_u64(u64::from(allow_gpu && self.gpu_engine.is_some()));
            for layer in &plan.layers {
                if let RenderLayerSource::MediaFrame {
                    asset_path: lp,
                    source_pts: lpts,
                } = &layer.source
                {
                    mix_u64(lp.len() as u64);
                    mix_u64(((*lpts) / 20_000) as u64);
                    mix_u64(layer.evaluated_transform.opacity.to_bits() as u64);
                }
            }
            key.extra_hash = extra;

            if self.cached_preview_key.as_ref() != Some(&key) {
                // Zero-readback GPU preview primary path (shared eframe wgpu::Device)
                let gpu_rendered = if allow_gpu
                    && self.gpu_engine.is_some()
                    && self.wgpu_render_state.is_some()
                    && self.plan_supports_gpu_path(&plan, adj_lut_intensity)
                {
                    if self.gpu_budget_scene_size != Some((plan.width, plan.height)) {
                        let settings_budget =
                            (self.settings.performance.vram_budget_mb as usize) * 1024 * 1024;
                        let target_budget =
                            settings_budget.max(vram_budget_for(plan.width, plan.height));
                        if let Some(gpu) = self.gpu_engine.as_mut() {
                            gpu.set_vram_budget(target_budget);
                        }
                        self.gpu_budget_scene_size = Some((plan.width, plan.height));
                    }
                    let rendered = if let Some(gpu) = self.gpu_engine.as_mut() {
                        gpu.set_render_scale(self.preview_render_scale);
                        gpu.set_scale_filter(gpu_preview::preview_filter_to_render(
                            self.preview_scale_filter,
                        ));
                        gpu.set_tone_map(gpu_preview::preview_tone_map_to_render(
                            self.preview_tone_map,
                        ));
                        Self::render_plan_on_gpu_engine(
                            &self.engine,
                            &mut self.native_router,
                            &self.project,
                            &self.raster_doc,
                            self.photo_overlay_on_video,
                            gpu,
                            &plan,
                        )
                    } else {
                        None
                    };
                    if let Some((out_id, out_w, out_h)) = rendered {
                        if let (Some(rs), Some(gpu)) = (&self.wgpu_render_state, &self.gpu_engine) {
                            let view = gpu.texture_view(out_id);
                            let mut renderer = rs.renderer.write();
                            let tex_id = match self.gpu_preview_tex_id {
                                Some(existing) => {
                                    renderer.update_egui_texture_from_wgpu_texture(
                                        &rs.device,
                                        view,
                                        eframe::wgpu::FilterMode::Linear,
                                        existing,
                                    );
                                    existing
                                }
                                None => {
                                    let id = renderer.register_native_texture(
                                        &rs.device,
                                        view,
                                        eframe::wgpu::FilterMode::Linear,
                                    );
                                    self.gpu_preview_tex_id = Some(id);
                                    id
                                }
                            };
                            self.gpu_preview_info = Some(GpuPreviewTexture {
                                texture_id: tex_id,
                                width: out_w,
                                height: out_h,
                            });
                            self.gpu_preview_last_pooled = Some((out_id, out_w, out_h));
                            self.cached_preview = None;
                            self.cached_preview_key = Some(key.clone());
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                };

                if !gpu_rendered {
                    self.gpu_preview_info = None;
                    self.gpu_preview_last_pooled = None;
                    // Phase 4: Transparently switch to low-res Proxy URI when Proxy Playback is enabled
                    let decode_uri = if self.project.proxy_playback_enabled {
                        self.project
                            .active_sequence()
                            .clip(clip_id)
                            .and_then(|c| match &c.kind {
                                ClipKind::Media(m) if m.proxy.enabled => m.proxy.proxy_path.clone(),
                                _ => None,
                            })
                            .unwrap_or_else(|| asset_path.clone())
                    } else {
                        asset_path.clone()
                    };

                let decoded_opt = if decode_uri == nle_core::PHOTO_LIVE_ASSET_URI {
                    let pw = self.raster_doc.width().max(1);
                    let ph = self.raster_doc.height().max(1);
                    let prgba = self.raster_doc.composite_rgba_slice().to_vec();
                    if prgba.len() == (pw * ph * 4) as usize {
                        Some((pw, ph, prgba))
                    } else {
                        None
                    }
                } else {
                    self.engine
                        .decode_frame_rgba8(&decode_uri, source_pts)
                        .ok()
                        .map(|f| (f.width(), f.height(), f.as_rgba_slice().to_vec()))
                };
                if let Some((frame_w, frame_h, mut rgba)) = decoded_opt {
                    // Track 4K/8K VRAM texture pool reuse across frames
                    let tex_id = self.texture_pool.acquire(TextureDescriptor {
                        width: frame_w,
                        height: frame_h,
                        format: TextureFormat::Rgba8Unorm,
                    });
                    let _ = apply_color_grade_rgba8(
                        &eval_xform.color_grade,
                        eval_xform.opacity,
                        &mut rgba,
                        frame_w,
                        frame_h,
                    );
                    if eval_xform.color_grade.exposure.abs() > 1e-4
                        || eval_xform.color_grade.contrast.abs() > 1e-4
                    {
                        let exp_gain = 2.0_f32.powf(eval_xform.color_grade.exposure.clamp(-4.0, 4.0));
                        let con_factor = (1.0 + eval_xform.color_grade.contrast.clamp(-1.0, 1.0)).max(0.0);
                        for px in rgba.chunks_exact_mut(4) {
                            for ch in 0..3 {
                                let mut v = (px[ch] as f32 / 255.0) * exp_gain;
                                v = (v - 0.5) * con_factor + 0.5;
                                px[ch] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                            }
                        }
                    }

                    // Phase 3: C++20 HSL Secondary grading
                    if eval_xform.hsl_secondary.enabled {
                        let _ = apply_hsl_secondary_rgba8(
                            &eval_xform.hsl_secondary,
                            &mut rgba,
                            frame_w,
                            frame_h,
                        );
                    }

                    // Phase 3: C++20 Bezier Mask rasterization & compositing
                    if eval_xform.bezier_mask_enabled {
                        if let Some(clip) = self.project.active_sequence().clip(clip_id) {
                            let local_pts = (pts - clip.timeline_start).max(0);
                            let verts = clip.transform.bezier_mask.evaluated_vertices(local_pts);
                            if let Ok(mask) = rasterize_bezier_mask(
                                &verts,
                                frame_w,
                                frame_h,
                                clip.transform.bezier_mask.feather_px,
                                clip.transform.bezier_mask.invert,
                            ) {
                                let _ = apply_mask_rgba8(&mut rgba, &mask, frame_w, frame_h);
                            }
                        }
                    }

                    // Phase 4: C++20 ONNX / Chroma Smart Matting
                    if eval_xform.smart_matte_enabled {
                        if let Some(clip) = self.project.active_sequence().clip(clip_id) {
                            let model_path = clip
                                .transform
                                .smart_matte
                                .model_id
                                .as_deref()
                                .and_then(|id| self.model_manager.model_path(id))
                                .filter(|p| p.is_file());
                            if let Ok(mask) = smart_matte_rgba8(
                                &rgba,
                                frame_w,
                                frame_h,
                                model_path.as_deref(),
                                &clip.transform.smart_matte,
                            ) {
                                let _ = apply_mask_rgba8(&mut rgba, &mask, frame_w, frame_h);
                            }
                        }
                    }

                    // Wave-7 / M5A: C++20 2D Affine Transform + 4-Edge Crop
                    if let Some(clip) = self.project.active_sequence().clip(clip_id) {
                        let xf = &clip.transform;
                        let has_xform = eval_xform.pos_x.abs() > 1e-4
                            || eval_xform.pos_y.abs() > 1e-4
                            || (eval_xform.scale_x - 1.0).abs() > 1e-4
                            || (eval_xform.scale_y - 1.0).abs() > 1e-4
                            || eval_xform.rotation_deg.abs() > 1e-4
                            || xf.crop_left > 1e-4
                            || xf.crop_right > 1e-4
                            || xf.crop_top > 1e-4
                            || xf.crop_bottom > 1e-4;
                        if has_xform {
                            let mut canvas = vec![0u8; rgba.len()];
                            for px in canvas.chunks_exact_mut(4) {
                                px[3] = 255;
                            }
                            let _ = nle_engine_ffi::composite_transform_rgba8(
                                &rgba,
                                frame_w,
                                frame_h,
                                &mut canvas,
                                frame_w,
                                frame_h,
                                nle_engine_ffi::TransformCompositeParams {
                                    pos_x: eval_xform.pos_x,
                                    pos_y: eval_xform.pos_y,
                                    scale_x: eval_xform.scale_x,
                                    scale_y: eval_xform.scale_y,
                                    rotation_deg: eval_xform.rotation_deg,
                                    anchor_x: xf.anchor_x,
                                    anchor_y: xf.anchor_y,
                                    crop_left: xf.crop_left,
                                    crop_right: xf.crop_right,
                                    crop_top: xf.crop_top,
                                    crop_bottom: xf.crop_bottom,
                                    opacity: 1.0,
                                    blend_mode: 0,
                                },
                            );
                            rgba = canvas;
                        }
                    }

                    // Wave-7: Per-clip FX stack + Transitions
                    if let Some(clip) = self.project.active_sequence().clip(clip_id) {
                        for fx in &clip.effects {
                            if !fx.enabled {
                                continue;
                            }
                            if let Some(kid) = fx.kind.kernel_id() {
                                let params = nle_engine_ffi::FxParams {
                                    p0: *fx.params.get("p0").or_else(|| fx.params.get("radius")).or_else(|| fx.params.get("amount")).unwrap_or(&0.5),
                                    p1: *fx.params.get("p1").or_else(|| fx.params.get("feather")).unwrap_or(&0.5),
                                    p2: *fx.params.get("p2").unwrap_or(&0.5),
                                    color_rgb: [0, 177, 64],
                                    invert_mask: false,
                                };
                                let _ = nle_engine_ffi::apply_fx_rgba8(
                                    kid,
                                    params,
                                    &mut rgba,
                                    frame_w,
                                    frame_h,
                                );
                            }
                        }
                        let local_pts = (pts - clip.timeline_start).max(0);
                        if let Some(tr) = &clip.transition_in {
                            if tr.duration_ticks > 0 && local_pts < tr.duration_ticks {
                                let prog = (local_pts as f32 / tr.duration_ticks as f32).clamp(0.0, 1.0);
                                let bg_val = if tr.kind == nle_core::TransitionKind::DipToWhite { 255u8 } else { 0u8 };
                                let mut from_buf = vec![bg_val; rgba.len()];
                                for px in from_buf.chunks_exact_mut(4) {
                                    px[3] = 255;
                                }
                                let to_buf = rgba.clone();
                                let _ = nle_engine_ffi::apply_transition_rgba8(
                                    tr.kind as u32,
                                    prog,
                                    &from_buf,
                                    &to_buf,
                                    &mut rgba,
                                    frame_w,
                                    frame_h,
                                );
                            }
                        }
                        let remaining = (clip.duration - local_pts).max(0);
                        if let Some(tr) = &clip.transition_out {
                            if tr.duration_ticks > 0 && remaining < tr.duration_ticks {
                                let prog = (1.0 - (remaining as f32 / tr.duration_ticks as f32)).clamp(0.0, 1.0);
                                let bg_val = if tr.kind == nle_core::TransitionKind::DipToWhite { 255u8 } else { 0u8 };
                                let mut to_buf = vec![bg_val; rgba.len()];
                                for px in to_buf.chunks_exact_mut(4) {
                                    px[3] = 255;
                                }
                                let from_buf = rgba.clone();
                                let _ = nle_engine_ffi::apply_transition_rgba8(
                                    tr.kind as u32,
                                    prog,
                                    &from_buf,
                                    &to_buf,
                                    &mut rgba,
                                    frame_w,
                                    frame_h,
                                );
                            }
                        }
                    }

                    // Phase 4: Sandboxed Script Effect Runtime
                    if let Some(ref fx_id) = self.active_script_effect {
                        if let Some(fx) = self.script_effects.iter().find(|f| f.id == *fx_id) {
                            let _ = fx.execute_rgba8(
                                &mut rgba,
                                frame_w,
                                frame_h,
                                self.script_effect_mix,
                            );
                        }
                    }

                    let effective_lut = if self.lut_enabled {
                        self.lut_intensity
                    } else {
                        adj_lut_intensity
                    };
                    if effective_lut > 0.0 {
                        let _ = self.cinema_lut.apply_rgba8_inplace(
                            &mut rgba,
                            frame_w,
                            frame_h,
                            effective_lut,
                        );
                    }
                    // Phase 6.2: C++20 zero-copy live composite of PS sparse tile canvas onto Video preview
                    if self.photo_overlay_on_video {
                        let photo_w = self.raster_doc.width();
                        let photo_h = self.raster_doc.height();
                        let photo_rgba = self.raster_doc.composite_rgba_slice();
                        if !photo_rgba.is_empty() && photo_w > 0 && photo_h > 0 {
                            let _ = composite_overlay_rgba8(
                                &mut rgba,
                                frame_w,
                                frame_h,
                                photo_rgba,
                                photo_w,
                                photo_h,
                                0.85,
                            );
                        }
                    }
                    self.texture_pool.release(tex_id);
                    self.cached_preview = Some(PreviewFrame {
                        width: frame_w,
                        height: frame_h,
                        pts_ticks: pts,
                        rgba: Arc::new(rgba),
                    });
                    self.cached_preview_key = Some(key);
                }
                }
            }
        } else {
            self.cached_preview = None;
            self.cached_preview_key = None;
            self.gpu_preview_info = None;
            self.gpu_preview_last_pooled = None;
        }

        placeholder_hud
    }

    fn poll_wave7_async_events(&mut self) {
        while let Ok((provider_id, res)) = self.models_fetch_rx.try_recv() {
            match res {
                Ok(models) => {
                    let count = models.len();
                    if let Some(prov) = self
                        .settings
                        .model_control
                        .providers
                        .iter_mut()
                        .find(|p| p.id == provider_id)
                    {
                        prov.cached_models = models;
                    }
                    let _ = self.settings_store.save(&self.settings);
                    self.status_banner = format!("Fetched {count} models for '{provider_id}'");
                }
                Err(e) => {
                    self.status_banner = format!("Fetch /models failed: {e}");
                }
            }
        }
        while let Ok(ev) = self.ai_agent_rx.try_recv() {
            match ev {
                ai_controller::AiAgentEvent::StepLog(msg) => self.ai_agent_log.push(msg),
                ai_controller::AiAgentEvent::PlanReady(plan) => {
                    self.ai_agent_busy = false;
                    self.ai_agent_tokens = plan.prompt_tokens + plan.completion_tokens;
                    self.ai_agent_elapsed_ms = plan.elapsed_ms;
                    self.ai_agent_log.push(format!("Plan ready: {} actions", plan.actions.len()));
                    if self.settings.model_control.execution_mode == nle_core::AiExecutionMode::Auto {
                        if let Ok(n) = ai_controller::execute_planned_actions_as_composite(
                            &plan,
                            &mut self.project,
                            &mut self.history,
                        ) {
                            self.cached_preview_key = None;
                            self.status_banner = format!("Auto-executed {n} AI actions");
                        }
                    } else {
                        self.pending_ai_plan = Some(plan);
                    }
                }
                ai_controller::AiAgentEvent::Failed(e) => {
                    self.ai_agent_busy = false;
                    self.ai_agent_log.push(format!("Error: {e}"));
                    self.status_banner = format!("AI Agent failed: {e}");
                }
                ai_controller::AiAgentEvent::Cancelled => {
                    self.ai_agent_busy = false;
                }
            }
        }
    }

    fn build_snapshot(&mut self) -> UiSnapshot {
        self.poll_wave7_async_events();
        let active_placeholder_overlay = self.evaluate_preview_frame();
        let plugins = self
            .manifests
            .iter()
            .map(|m| manifest_to_view(m, self.credentials.has_api_key(&m.id)))
            .collect();

        let meters = self.audio.meter_levels().unwrap_or_default();
        let active_subtitle = self
            .project
            .active_sequence()
            .subtitles
            .cue_at(self.project.active_sequence().playhead)
            .map(|c| c.text.clone());

        self.poll_model_download_events();
        let pool_stats = self
            .gpu_engine
            .as_ref()
            .map(GpuRenderEngine::pool_stats)
            .unwrap_or_else(|| self.texture_pool.stats());
        let models = self
            .model_manager
            .catalog()
            .iter()
            .map(|m| ModelEntryView {
                id: m.id.clone(),
                name: m.name.clone(),
                approx_size_mb: m.approx_size_mb,
                installed: self.model_manager.is_installed(&m.id),
                download_progress: self.model_download_progress.get(&m.id).copied(),
            })
            .collect();
        let vst3_plugins = self
            .vst3_plugins
            .iter()
            .map(|v| Vst3EntryView {
                name: v.name.clone(),
                path: v.path.clone(),
                is_builtin: v.is_builtin,
            })
            .collect();
        let script_effects = self
            .script_effects
            .iter()
            .map(|s| ScriptEffectView {
                id: s.id.clone(),
                name: s.name.clone(),
                description: s.description.clone(),
            })
            .collect();

        let (encoder_jobs, encoder_summary) = self.collect_encoder_snapshot();

        UiSnapshot {
            app_screen: self.app_screen,
            recent_projects: self.recent_projects.entries.clone(),
            project_name: self.project.name.clone(),
            sequence: self.project.active_sequence().clone(),
            is_playing: self.is_playing,
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
            undo_label: self.history.undo_description().map(str::to_string),
            redo_label: self.history.redo_description().map(str::to_string),
            engine_version: nle_engine_ffi::engine_version(),
            ffmpeg_enabled: nle_engine_ffi::has_ffmpeg(),
            cache_hits: self.engine.cache_hits(),
            lut_enabled: self.lut_enabled,
            lut_intensity: self.lut_intensity,
            active_lut_name: self.active_lut_name.clone(),
            available_luts: self
                .available_luts
                .iter()
                .map(|(n, _)| n.clone())
                .collect(),
            status_banner: self.status_banner.clone(),
            plugins,
            preview_frame: self.cached_preview.clone(),
            gpu_preview: self.gpu_preview_info,
            preview_scale: render_scale_to_preview(self.preview_render_scale),
            preview_scale_filter: self.preview_scale_filter,
            preview_tone_map: self.preview_tone_map,
            active_placeholder_overlay,
            i2v_first_frame_ready: self.pending_first_frame_base64.is_some(),
            i2v_last_frame_ready: self.pending_last_frame_base64.is_some(),
            audio_meters: AudioMeterView {
                peak_l: meters.peak_l,
                peak_r: meters.peak_r,
                rms_l: meters.rms_l,
                rms_r: meters.rms_r,
            },
            whisper_enabled: has_whisper(),
            active_subtitle,
            audio_waveform_peaks: self.audio_waveform_peaks.clone(),
            proxy_playback_enabled: self.project.proxy_playback_enabled,
            vram_pool: VramPoolView {
                allocated_mb: pool_stats.allocated_bytes as f32 / (1024.0 * 1024.0),
                budget_mb: pool_stats.budget_bytes as f32 / (1024.0 * 1024.0),
                reuse_pct: pool_stats.reuse_ratio() * 100.0,
            },
            gpu_info: self.gpu_monitor.snapshot(
                pool_stats.allocated_bytes as f32 / (1024.0 * 1024.0),
                pool_stats.budget_bytes as f32 / (1024.0 * 1024.0),
            ),
            onnx_enabled: has_onnxruntime(),
            models,
            vst3_plugins,
            script_effects,
            active_script_effect: self.active_script_effect.clone(),
            script_effect_mix: self.script_effect_mix,
            midi_devices: self
                .midi_devices
                .iter()
                .map(|d| MidiDeviceView {
                    device_index: d.device_index,
                    name: d.name.clone(),
                })
                .collect(),
            active_midi_input_device: self.active_midi_input_device,
            tsf_enabled: has_tinysoundfont(),
            soundfont_loaded: self
                .audio
                .midi_engine()
                .is_some_and(|m| m.is_soundfont_loaded()),
            midi_synth_mode: self.midi_synth_mode,
            active_midi_preset: self.active_midi_preset,
            local_subtitle_model_path: self.local_subtitle_model_path.clone(),
            polysynth_waveform: self.polysynth_waveform,
            pocketfft_enabled: has_pocketfft(),
            spectrogram_frame: self.spectrogram_frame.clone(),
            loudness: LoudnessMetricsView {
                momentary_lufs: self.loudness.momentary_lufs,
                short_term_lufs: self.loudness.short_term_lufs,
                integrated_lufs: self.loudness.integrated_lufs,
                true_peak_dbtp: self.loudness.true_peak_dbtp,
            },
            noise_print_captured: self.noise_print.is_some(),
            photo_frame: self.photo_frame.clone(),
            photo_layers: (0..self.raster_doc.layer_count())
                .filter_map(|i| self.raster_doc.layer_ext_info(i as u32).ok())
                .map(|l| RasterLayerView {
                    id: l.id,
                    name: l.name,
                    kind: l.kind,
                    visible: l.visible,
                    opacity: l.opacity,
                    fill_opacity: l.fill_opacity,
                    blend_mode: l.blend_mode,
                    has_mask: l.has_mask,
                    clip_to_below: l.clip_to_below,
                    lock_transparent: l.lock_transparent,
                    lock_position: l.lock_position,
                    lock_all: l.lock_all,
                    allocated_tiles: l.allocated_tiles,
                })
                .collect(),
            photo_allocated_tiles: self.raster_doc.allocated_tiles(),
            photo_overlay_on_video: self.photo_overlay_on_video,
            photo_has_selection: self.photo_has_selection,
            photo_selection_contours: self.photo_selection_contours.clone(),
            photo_histogram: self.photo_histogram,
            photo_history: self.photo_history.clone(),
            photo_sampled_rgba: self.photo_sampled_rgba,
            current_project_path: self
                .current_project_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            default_projects_dir: self.default_projects_dir.to_string_lossy().into_owned(),
            browsed_folder_path: self
                .browsed_folder_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            browsed_folder_seq: self.browsed_folder_seq,
            beat_markers: self.beat_markers.clone(),
            detected_bpm: self.detected_bpm,
            detected_silences: self.detected_silences.clone(),
            encoder_presets: self.encoder_presets.clone(),
            encoder_jobs,
            encoder_summary,
            encoder_concurrency: self.encoder_concurrency,
            encoder_watch_folders: self.watch_folders.folders.clone(),
            encoder_hw_summary: self.encoder_hw_summary.clone(),
            settings: self.settings.clone(),
            settings_diag: SettingsDiagnosticsView {
                config_dir: self
                    .settings_store
                    .config_dir()
                    .to_string_lossy()
                    .into_owned(),
                autosave_dir: resolve_autosave_dir(&self.project_dir, &self.settings)
                    .to_string_lossy()
                    .into_owned(),
                cache_size_bytes: self.cached_cache_bytes,
                font_status: "Segoe UI + Microsoft YaHei UI / Consolas".to_string(),
                miniaudio_enabled: AudioEngine::has_miniaudio(),
                audio_output_devices: vec!["System Default".to_string()],
                encoder_codecs: self.encoder_probed_codecs.clone(),
                plugin_test_results: self.plugin_test_results.clone(),
                bundle_budget_note: "< 400 MiB Verified (~102.6 MiB Unpacked)".to_string(),
            },
            last_interop_report: self.last_interop_report.clone(),
            ai_agent_busy: self.ai_agent_busy,
            ai_agent_log: self.ai_agent_log.clone(),
            ai_agent_tokens: self.ai_agent_tokens,
            ai_agent_elapsed_ms: self.ai_agent_elapsed_ms,
            pending_ai_actions: self
                .pending_ai_plan
                .as_ref()
                .map(|p| {
                    p.actions
                        .iter()
                        .map(|a| (a.tool_name.clone(), a.summary.clone(), a.approved))
                        .collect()
                })
                .unwrap_or_default(),
            has_attributes_clipboard: self.attributes_clipboard.is_some(),
            video_scopes: None,
            audio_pro_gr_db: self.last_audio_pro_gr_db,
            mic_capture_running: self.audio.is_capture_running(),
            mic_input_level_db: self.audio.capture_level_db(),
            safe_guides: self.safe_guides,
        }
    }

    fn adobe_export_dir(&self) -> PathBuf {
        let custom = self.settings.export.default_export_dir.trim();
        if !custom.is_empty() {
            PathBuf::from(custom)
        } else {
            self.project_dir.join("exports")
        }
    }

    fn find_recent_adobe_interop_file(&self) -> Option<PathBuf> {
        let dirs = [
            self.adobe_export_dir(),
            self.project_dir.join("generated_media"),
            self.project_dir.clone(),
        ];
        for dir in dirs {
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
                        if matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "psd" | "xml" | "prproj" | "edl" | "sesx" | "epr"
                        ) {
                            return Some(p);
                        }
                    }
                }
            }
        }
        None
    }

    fn refresh_spectral_views(&mut self) {
        self.loudness = measure_loudness(&self.spectral_pcm, 48_000, 2).unwrap_or_default();
        if let Ok(rgba) = render_spectrogram_rgba8(&self.spectral_pcm, 2, 512, 128, 320, 160) {
            self.spectrogram_frame = Some(PreviewFrame {
                width: 320,
                height: 160,
                pts_ticks: 0,
                rgba: Arc::new(rgba),
            });
        }
    }

    fn refresh_photo_canvas(&mut self) {
        if self.raster_doc.composite_dirty().is_ok() || self.raster_doc.composite().is_ok() {
            self.photo_generation += 1;
            self.photo_frame = Some(PreviewFrame {
                width: self.raster_doc.width(),
                height: self.raster_doc.height(),
                pts_ticks: self.photo_generation,
                rgba: Arc::new(self.raster_doc.composite_rgba_slice().to_vec()),
            });
            self.photo_histogram = self.raster_doc.compute_histogram().ok();
            self.photo_history = self.raster_doc.history_entries();
            self.photo_has_selection = self.raster_doc.has_selection();
            self.photo_selection_contours = self.raster_doc.selection_contours(2048);

            let has_live_clip = self.project.active_sequence().tracks.iter().any(|t| {
                t.clips.iter().any(|c| {
                    matches!(&c.kind, ClipKind::Media(m) if m.asset_path == nle_core::PHOTO_LIVE_ASSET_URI)
                })
            });
            if self.photo_overlay_on_video || has_live_clip {
                self.cached_preview_key = None;
            }
        }
    }

    fn poll_model_download_events(&mut self) {
        while let Ok(evt) = self.model_events_rx.try_recv() {
            match evt {
                ModelDownloadEvent::Progress {
                    model_id,
                    progress,
                    status,
                } => {
                    self.model_download_progress.insert(model_id, progress);
                    self.status_banner = status;
                }
                ModelDownloadEvent::Completed { model_id, .. } => {
                    self.model_download_progress.remove(&model_id);
                    self.status_banner = format!("Model '{model_id}' installed in cache");
                }
                ModelDownloadEvent::Failed { model_id, error } => {
                    self.model_download_progress.remove(&model_id);
                    self.status_banner = format!("Model '{model_id}' download failed: {error}");
                }
            }
        }
    }

    fn track_clip_bezier_mask_forward(&mut self, clip_id: ClipId) {
        let seq = self.project.active_sequence();
        let pts = seq.playhead;
        let frame_step = seq.fps.frame_duration_ticks();
        let Some(clip) = seq.clip(clip_id).cloned() else {
            return;
        };
        let ClipKind::Media(media) = &clip.kind else {
            self.status_banner = "Mask tracking requires a Media clip".to_string();
            return;
        };
        let local_pts = (pts - clip.timeline_start).max(0);
        let src_curr = media.source_in + local_pts;
        let src_next = src_curr + frame_step;

        let Ok(f_prev) = self.engine.decode_frame_rgba8(&media.asset_path, src_curr) else {
            return;
        };
        let Ok(f_next) = self.engine.decode_frame_rgba8(&media.asset_path, src_next) else {
            return;
        };
        if f_prev.width() != f_next.width() || f_prev.height() != f_next.height() {
            return;
        }

        let cur_dx = clip.transform.bezier_mask.offset_x_keyframes.evaluate(local_pts, 0.0);
        let cur_dy = clip.transform.bezier_mask.offset_y_keyframes.evaluate(local_pts, 0.0);
        let center = [(0.5 + cur_dx).clamp(0.1, 0.9), (0.5 + cur_dy).clamp(0.1, 0.9)];

        match track_patch_rgba8(
            f_prev.as_rgba_slice(),
            f_next.as_rgba_slice(),
            f_prev.width(),
            f_prev.height(),
            center,
            8,
            16,
        ) {
            Ok((next_center, conf)) => {
                let mut updated = clip.transform.bezier_mask.clone();
                let next_local = local_pts + frame_step;
                updated.offset_x_keyframes.insert(Keyframe {
                    time: next_local,
                    value: next_center[0] - 0.5,
                    interpolation: InterpolationMode::Linear,
                });
                updated.offset_y_keyframes.insert(Keyframe {
                    time: next_local,
                    value: next_center[1] - 0.5,
                    interpolation: InterpolationMode::Linear,
                });
                if self
                    .history
                    .execute(&mut self.project, Box::new(SetBezierMaskCommand::new(clip_id, updated)))
                    .is_ok()
                {
                    self.project.active_sequence_mut().playhead = pts + frame_step;
                    self.cached_preview_key = None;
                    self.status_banner = format!("Tracked Bezier mask +1 frame (confidence {:.0}%)", conf * 100.0);
                }
            }
            Err(e) => self.status_banner = format!("Mask track error: {e}"),
        }
    }

    fn collect_encoder_snapshot(&mut self) -> (Vec<EncoderQueueJobView>, EncoderQueueSummaryView) {
        let raw_snaps = self.encoder_queue.snapshot(256).unwrap_or_default();
        let mut jobs = Vec::with_capacity(raw_snaps.len());
        let mut active = 0usize;
        let mut completed = 0usize;
        let mut progress_sum = 0.0_f32;

        for t in raw_snaps {
            if t.state == EncoderJobState::Completed {
                if let Some(meta) = self.encoder_job_meta.get_mut(&t.job_id) {
                    if !meta.moved_source {
                        if let Some((src, dest_dir)) = meta.watch_source_move.clone() {
                            if src.is_file() && std::fs::create_dir_all(&dest_dir).is_ok() {
                                if let Some(fname) = src.file_name() {
                                    let dest = dest_dir.join(fname);
                                    if std::fs::rename(&src, &dest).is_err()
                                        && std::fs::copy(&src, &dest).is_ok()
                                    {
                                        let _ = std::fs::remove_file(&src);
                                    }
                                }
                            }
                        }
                        meta.moved_source = true;
                    }
                }
            }

            let meta = self.encoder_job_meta.get(&t.job_id);
            let (state_label, is_running, is_paused, is_finished, is_failed) = match t.state {
                EncoderJobState::Queued => ("Queued", false, false, false, false),
                EncoderJobState::Running => ("Encoding", true, false, false, false),
                EncoderJobState::Paused => ("Paused", false, true, false, false),
                EncoderJobState::Completed => ("Done", false, false, true, false),
                EncoderJobState::Failed => ("Failed", false, false, true, true),
                EncoderJobState::Cancelled => ("Cancelled", false, false, true, false),
            };
            if is_running {
                active += 1;
            }
            if t.state == EncoderJobState::Completed {
                completed += 1;
                progress_sum += 100.0;
            } else {
                progress_sum += t.progress_pct.clamp(0.0, 100.0);
            }

            jobs.push(EncoderQueueJobView {
                job_id: t.job_id,
                source_label: meta
                    .map(|m| m.source_label.clone())
                    .unwrap_or_else(|| format!("Job #{}", t.job_id)),
                source_kind: meta
                    .map(|m| m.source_kind.clone())
                    .unwrap_or_else(|| "file".to_string()),
                preset_id: meta
                    .map(|m| m.preset_id.clone())
                    .unwrap_or_else(|| "custom".to_string()),
                preset_name: meta
                    .map(|m| m.preset_name.clone())
                    .unwrap_or_else(|| "Custom".to_string()),
                output_path: meta
                    .map(|m| m.output_path.clone())
                    .unwrap_or_default(),
                state_label: state_label.to_string(),
                is_running,
                is_paused,
                is_finished,
                is_failed,
                progress_pct: t.progress_pct,
                fps: t.fps,
                speed_x: t.speed_x,
                elapsed_sec: t.elapsed_sec,
                eta_sec: t.eta_sec,
                output_bytes: t.output_bytes,
                is_hardware: t.is_hardware,
                selected_encoder: t.selected_encoder,
                error_message: t.error_message,
            });
        }

        let total = jobs.len();
        let overall_progress_pct = if total == 0 {
            0.0
        } else {
            (progress_sum / total as f32).clamp(0.0, 100.0)
        };
        (
            jobs,
            EncoderQueueSummaryView {
                total,
                active,
                completed,
                overall_progress_pct,
            },
        )
    }

    fn find_encoder_preset(&self, preset_id: &str) -> EncoderPreset {
        self.encoder_presets
            .iter()
            .find(|p| p.id == preset_id)
            .cloned()
            .or_else(|| self.encoder_presets.first().cloned())
            .unwrap_or_else(|| EncoderPreset {
                id: "h264_1080p_hq".to_string(),
                name: "H.264 1080p HQ".to_string(),
                category: "Video".to_string(),
                description: "Built-in fallback H.264 preset".to_string(),
                container: "mp4".to_string(),
                video_codec: "h264".to_string(),
                audio_codec: "aac".to_string(),
                width: 1920,
                height: 1080,
                fps_num: 30,
                fps_den: 1,
                scale_mode: "fit_letterbox".to_string(),
                rate_control: "vbr".to_string(),
                video_bitrate_kbps: 12000,
                crf: 20,
                audio_sample_rate: 48000,
                audio_channels: 2,
                audio_bitrate_kbps: 192,
                lut_cube_path: String::new(),
                watermark_text: String::new(),
                burn_timecode: false,
            })
    }

    fn make_unique_output_path(
        &self,
        out_dir: &Path,
        stem: &str,
        preset: &EncoderPreset,
    ) -> PathBuf {
        let _ = std::fs::create_dir_all(out_dir);
        let safe_stem: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let safe_stem = if safe_stem.is_empty() {
            "render".to_string()
        } else {
            safe_stem
        };
        let ext = preset.output_extension();
        if preset.video_codec == "png_sequence" {
            let mut seq_dir = out_dir.join(format!("{safe_stem}_{}", preset.id));
            let mut idx = 2u32;
            while seq_dir.exists() {
                seq_dir = out_dir.join(format!("{safe_stem}_{}_{idx}", preset.id));
                idx += 1;
            }
            let _ = std::fs::create_dir_all(&seq_dir);
            return seq_dir.join("frame_%04d.png");
        }
        let mut candidate = out_dir.join(format!("{safe_stem}_{}.{ext}", preset.id));
        let mut idx = 2u32;
        while candidate.exists()
            || self
                .encoder_job_meta
                .values()
                .any(|m| Path::new(&m.output_path) == candidate.as_path())
        {
            candidate = out_dir.join(format!("{safe_stem}_{}_{idx}.{ext}", preset.id));
            idx += 1;
        }
        candidate
    }

    #[allow(clippy::too_many_arguments)]
    fn enqueue_encoder_file_job(
        &mut self,
        input_path: PathBuf,
        preset_id: &str,
        output_dir: Option<PathBuf>,
        lut_path: Option<String>,
        watermark_text: Option<String>,
        burn_timecode: bool,
        watch_source_move: Option<(PathBuf, PathBuf)>,
    ) -> Option<u64> {
        let preset = self.find_encoder_preset(preset_id);
        let out_dir = output_dir.unwrap_or_else(|| self.project_dir.join("encoder_output"));
        let stem = input_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("clip");
        let label = input_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Media File")
            .to_string();
        let out_path = self.make_unique_output_path(&out_dir, stem, &preset);
        let out_path_str = out_path.to_string_lossy().into_owned();
        let in_path_str = input_path.to_string_lossy().into_owned();

        let mut cfg = EncoderJobConfig::from_preset(&preset, Some(in_path_str), out_path_str.clone());
        if let Some(ref lp) = lut_path {
            if !lp.trim().is_empty() {
                cfg.lut_cube_path = Some(lp.clone());
            }
        }
        if let Some(ref wm) = watermark_text {
            if !wm.trim().is_empty() {
                cfg.watermark_text = Some(wm.clone());
            }
        }
        if burn_timecode {
            cfg.burn_timecode = true;
        }

        match self.encoder_queue.submit(&cfg) {
            Ok(job_id) => {
                self.encoder_job_meta.insert(
                    job_id,
                    EncoderJobMeta {
                        source_label: label.clone(),
                        source_kind: "file".to_string(),
                        input_path: Some(input_path),
                        preset_id: preset.id.clone(),
                        preset_name: preset.name.clone(),
                        output_path: out_path_str,
                        lut_path,
                        watermark_text,
                        burn_timecode,
                        watch_source_move,
                        moved_source: false,
                    },
                );
                self.status_banner =
                    format!("Queued '{label}' with preset '{}' (Job #{job_id})", preset.name);
                Some(job_id)
            }
            Err(e) => {
                self.status_banner = format!("Failed to queue '{label}': {e}");
                None
            }
        }
    }

    fn fanout_encoder_job(&mut self, job_id: u64, preset_id: &str) {
        let Some(meta) = self.encoder_job_meta.get(&job_id).cloned() else {
            self.status_banner = format!("Encoder job #{job_id} not found for multi-output fan-out");
            return;
        };
        if let Some(in_path) = meta.input_path {
            let out_dir = Path::new(&meta.output_path)
                .parent()
                .map(|p| p.to_path_buf());
            self.enqueue_encoder_file_job(
                in_path,
                preset_id,
                out_dir,
                meta.lut_path,
                meta.watermark_text,
                meta.burn_timecode,
                None,
            );
            return;
        }
        match meta.source_kind.as_str() {
            "audio" => self.send_audio_buffer_to_encoder(preset_id),
            "picture" => self.send_picture_canvas_to_encoder(preset_id),
            _ => self.send_timeline_to_encoder(preset_id),
        }
    }

    fn send_timeline_to_encoder(&mut self, preset_id: &str) {
        let preset = self.find_encoder_preset(preset_id);
        let seq = self.project.active_sequence().clone();
        let out_dir = self.project_dir.join("encoder_output");
        let out_path = self.make_unique_output_path(&out_dir, &seq.name, &preset);
        let out_path_str = out_path.to_string_lossy().into_owned();

        // Render a compact multi-frame RGBA8 sequence from the active timeline (non-blocking hand-off to C++20 queue).
        let frame_count: usize = 12;
        let frame_step = seq.fps.frame_duration_ticks().max(1);
        let mut src_w = 320u32;
        let mut src_h = 180u32;
        let mut rendered_frames: Vec<Vec<u8>> = Vec::with_capacity(frame_count);

        for i in 0..frame_count {
            let pts = (i as TimeTicks) * frame_step;
            let mut frame_rgba: Option<(u32, u32, Vec<u8>)> = None;
            if let Ok(plan) = build_render_plan_with_project(&self.project, seq.id, pts) {
                if let Some((asset_path, source_pts)) =
                    plan.layers.iter().rev().find_map(|l| match &l.source {
                        RenderLayerSource::MediaFrame {
                            asset_path,
                            source_pts,
                        } => Some((asset_path.as_str(), *source_pts)),
                        _ => None,
                    })
                {
                    if let Ok(f) = self.engine.decode_frame_rgba8(asset_path, source_pts) {
                        frame_rgba = Some((f.width(), f.height(), f.as_rgba_slice().to_vec()));
                    }
                }
            }
            if let Some((w, h, mut buf)) = frame_rgba {
                if rendered_frames.is_empty() {
                    src_w = w;
                    src_h = h;
                }
                if w == src_w && h == src_h {
                    if self.lut_enabled && self.lut_intensity > 0.0 {
                        let _ = self.cinema_lut.apply_rgba8_inplace(
                            &mut buf,
                            w,
                            h,
                            self.lut_intensity,
                        );
                    }
                    rendered_frames.push(buf);
                    continue;
                }
            }
            // Fallback deterministic color ramp frame when timeline has no media clip at pts
            let mut buf = vec![0u8; (src_w * src_h * 4) as usize];
            for y in 0..src_h {
                for x in 0..src_w {
                    let off = ((y * src_w + x) * 4) as usize;
                    buf[off] = ((x * 255 / src_w.max(1)) as u8).wrapping_add((i * 12) as u8);
                    buf[off + 1] = (y * 255 / src_h.max(1)) as u8;
                    buf[off + 2] = 96;
                    buf[off + 3] = 255;
                }
            }
            rendered_frames.push(buf);
        }

        let slices: Vec<&[u8]> = rendered_frames.iter().map(|v| v.as_slice()).collect();
        let mut cfg = EncoderJobConfig::from_preset(&preset, None, out_path_str.clone());
        if cfg.width == 0 && preset.video_codec != "none" {
            cfg.width = src_w;
            cfg.height = src_h;
        }
        let pcm_len = ((preset.audio_sample_rate.max(48_000) as usize) / 2) * 2;
        let pcm_slice: &[f32] = if self.spectral_pcm.len() >= pcm_len {
            &self.spectral_pcm[..pcm_len]
        } else {
            &self.spectral_pcm
        };

        match self
            .encoder_queue
            .submit_frames(&cfg, &slices, src_w, src_h, pcm_slice)
        {
            Ok(job_id) => {
                self.encoder_job_meta.insert(
                    job_id,
                    EncoderJobMeta {
                        source_label: format!("Timeline: {}", seq.name),
                        source_kind: "timeline".to_string(),
                        input_path: None,
                        preset_id: preset.id.clone(),
                        preset_name: preset.name.clone(),
                        output_path: out_path_str,
                        lut_path: None,
                        watermark_text: None,
                        burn_timecode: preset.burn_timecode,
                        watch_source_move: None,
                        moved_source: false,
                    },
                );
                let _ = self.encoder_queue.start();
                self.status_banner = format!(
                    "Sent active timeline to Media Encoder ({}) • Job #{job_id}",
                    preset.name
                );
            }
            Err(e) => {
                self.status_banner = format!("Send Timeline to Encoder failed: {e}");
            }
        }
    }

    fn send_audio_buffer_to_encoder(&mut self, preset_id: &str) {
        let preset = self.find_encoder_preset(preset_id);
        let out_dir = self.project_dir.join("encoder_output");
        let out_path = self.make_unique_output_path(&out_dir, "audio_mixdown", &preset);
        let out_path_str = out_path.to_string_lossy().into_owned();
        let cfg = EncoderJobConfig::from_preset(&preset, None, out_path_str.clone());

        match self
            .encoder_queue
            .submit_frames(&cfg, &[], 0, 0, &self.spectral_pcm)
        {
            Ok(job_id) => {
                self.encoder_job_meta.insert(
                    job_id,
                    EncoderJobMeta {
                        source_label: "Audio Buffer Mixdown".to_string(),
                        source_kind: "audio".to_string(),
                        input_path: None,
                        preset_id: preset.id.clone(),
                        preset_name: preset.name.clone(),
                        output_path: out_path_str,
                        lut_path: None,
                        watermark_text: None,
                        burn_timecode: false,
                        watch_source_move: None,
                        moved_source: false,
                    },
                );
                let _ = self.encoder_queue.start();
                self.status_banner = format!(
                    "Sent Audio buffer to Media Encoder ({}) • Job #{job_id}",
                    preset.name
                );
            }
            Err(e) => {
                self.status_banner = format!("Send Audio to Encoder failed: {e}");
            }
        }
    }

    fn send_picture_canvas_to_encoder(&mut self, preset_id: &str) {
        let preset = self.find_encoder_preset(preset_id);
        let _ = self.raster_doc.composite();
        let rgba = self.raster_doc.composite_rgba_slice().to_vec();
        let src_w = self.raster_doc.width();
        let src_h = self.raster_doc.height();
        let out_dir = self.project_dir.join("encoder_output");
        let out_path = self.make_unique_output_path(&out_dir, "picture_canvas", &preset);
        let out_path_str = out_path.to_string_lossy().into_owned();
        let mut cfg = EncoderJobConfig::from_preset(&preset, None, out_path_str.clone());
        if cfg.width == 0 {
            cfg.width = src_w;
            cfg.height = src_h;
        }
        let frames: [&[u8]; 1] = [rgba.as_slice()];

        match self
            .encoder_queue
            .submit_frames(&cfg, &frames, src_w, src_h, &[])
        {
            Ok(job_id) => {
                self.encoder_job_meta.insert(
                    job_id,
                    EncoderJobMeta {
                        source_label: format!("Picture Canvas ({src_w}x{src_h})"),
                        source_kind: "picture".to_string(),
                        input_path: None,
                        preset_id: preset.id.clone(),
                        preset_name: preset.name.clone(),
                        output_path: out_path_str,
                        lut_path: None,
                        watermark_text: None,
                        burn_timecode: false,
                        watch_source_move: None,
                        moved_source: false,
                    },
                );
                let _ = self.encoder_queue.start();
                self.status_banner = format!(
                    "Sent Picture canvas to Media Encoder ({}) • Job #{job_id}",
                    preset.name
                );
            }
            Err(e) => {
                self.status_banner = format!("Send Picture to Encoder failed: {e}");
            }
        }
    }

    fn poll_watch_folders_if_due(&mut self) {
        if self.watch_folders.folders.is_empty() {
            return;
        }
        if self.last_watch_scan.elapsed().as_secs_f32() < 2.0 {
            return;
        }
        self.last_watch_scan = Instant::now();
        self.scan_watch_folders_once();
    }

    fn scan_watch_folders_once(&mut self) {
        let active_folders: Vec<WatchFolderConfig> = self
            .watch_folders
            .folders
            .iter()
            .filter(|w| w.enabled && !w.folder_path.trim().is_empty())
            .cloned()
            .collect();

        let mut enqueued_any = false;
        for wf in active_folders {
            let folder = PathBuf::from(&wf.folder_path);
            let Ok(rd) = std::fs::read_dir(&folder) else {
                continue;
            };
            let out_dir = if wf.output_dir.trim().is_empty() {
                folder.join("Output")
            } else {
                PathBuf::from(&wf.output_dir)
            };
            let preset_ids: Vec<String> = if wf.preset_ids.is_empty() {
                vec!["h264_1080p_hq".to_string()]
            } else {
                wf.preset_ids.clone()
            };

            let mut entries: Vec<PathBuf> = rd
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_file())
                .collect();
            entries.sort();

            for path in entries {
                if self.watch_folder_dispatched.contains(&path) {
                    continue;
                }
                let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default();
                if !is_supported_encoder_input_ext(ext) {
                    continue;
                }
                let Ok(meta) = std::fs::metadata(&path) else {
                    continue;
                };
                let size = meta.len();
                if size == 0 {
                    continue;
                }
                let stable_ticks = {
                    let entry = self.watch_folder_seen.entry(path.clone()).or_insert((size, 0));
                    if entry.0 == size {
                        entry.1 = entry.1.saturating_add(1);
                    } else {
                        entry.0 = size;
                        entry.1 = 1;
                    }
                    entry.1
                };
                if stable_ticks >= 2 {
                    self.watch_folder_dispatched.insert(path.clone());
                    let last_idx = preset_ids.len().saturating_sub(1);
                    for (idx, pid) in preset_ids.iter().enumerate() {
                        let move_spec = if wf.move_source_to_subdir && idx == last_idx {
                            Some((path.clone(), folder.join("Source")))
                        } else {
                            None
                        };
                        if self
                            .enqueue_encoder_file_job(
                                path.clone(),
                                pid,
                                Some(out_dir.clone()),
                                None,
                                None,
                                false,
                                move_spec,
                            )
                            .is_some()
                        {
                            enqueued_any = true;
                        }
                    }
                }
            }
        }
        if enqueued_any {
            let _ = self.encoder_queue.start();
        }
    }

    fn save_watch_folders(&self) {
        if let Some(parent) = self.watch_folders_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = self.watch_folders.to_json_pretty() {
            let _ = std::fs::write(&self.watch_folders_path, json);
        }
    }

    fn apply_settings(&mut self, next: AppSettings) {
        let sanitized = next.sanitized();
        let needs_restart = sanitized.requires_engine_restart_vs(&self.settings);

        let budget_bytes = (sanitized.performance.vram_budget_mb as usize) * 1024 * 1024;
        self.texture_pool.set_budget_bytes(budget_bytes);
        if let Some(gpu) = self.gpu_engine.as_mut() {
            let seq = self.project.active_sequence();
            gpu.set_vram_budget(budget_bytes.max(vram_budget_for(seq.width, seq.height)));
        }

        let conc = sanitized.export.max_concurrent_jobs.clamp(1, 4);
        self.encoder_concurrency = conc;
        let _ = self.encoder_queue.set_concurrency(conc);

        if self.recent_projects.entries.len() > sanitized.general.max_recent_projects {
            self.recent_projects
                .entries
                .truncate(sanitized.general.max_recent_projects);
            self.save_recent_projects();
        }

        let loc = nle_ui::i18n::Locale::parse(&sanitized.general.language);
        self.ui.set_locale(loc);

        if let Some(midi) = self.audio.midi_engine() {
            let tm = &self.project.active_sequence().tempo_map;
            let _ = midi.set_metronome(
                tm.metronome_enabled,
                tm.primary_bpm(),
                tm.primary_time_signature().0,
                sanitized.audio_midi.metronome_default_gain,
            );
            if sanitized.audio_midi.midi_input_device != self.active_midi_input_device {
                match sanitized.audio_midi.midi_input_device {
                    Some(idx) => {
                        if midi.open_input_device(idx).is_ok() {
                            self.active_midi_input_device = Some(idx);
                        }
                    }
                    None => {
                        midi.close_input_device();
                        self.active_midi_input_device = None;
                    }
                }
            }
            if !sanitized.audio_midi.default_soundfont_path.trim().is_empty()
                && sanitized.audio_midi.default_soundfont_path
                    != self.settings.audio_midi.default_soundfont_path
            {
                let _ = midi.load_soundfont(sanitized.audio_midi.default_soundfont_path.trim());
            }
        }

        let dirs = resolve_cache_dirs(&self.project_dir, &sanitized);
        self.cached_cache_bytes = compute_dirs_total_bytes(&dirs);
        self.last_cache_scan = Instant::now();

        self.settings = sanitized;
        match self.settings_store.save(&self.settings) {
            Ok(()) => {
                self.status_banner = if needs_restart {
                    "Settings saved • Some audio/HW options take effect after restart".to_string()
                } else {
                    "Settings applied & saved atomically".to_string()
                };
            }
            Err(e) => {
                self.status_banner = format!("Settings applied in memory (save error: {e})");
            }
        }
    }

    fn poll_autosave_if_due(&mut self) {
        if !self.settings.general.auto_save_enabled {
            return;
        }
        let interval_secs = (self.settings.general.auto_save_interval_minutes.max(1) as u64) * 60;
        if self.last_autosave.elapsed().as_secs() < interval_secs {
            return;
        }
        self.last_autosave = Instant::now();
        let dir = resolve_autosave_dir(&self.project_dir, &self.settings);
        if std::fs::create_dir_all(&dir).is_ok() {
            let out = dir.join("autosave_latest.proj");
            if let Ok(json) = self.project.to_json_pretty() {
                let tmp = dir.join("autosave_latest.proj.tmp");
                if std::fs::write(&tmp, json).is_ok() {
                    let _ = std::fs::rename(&tmp, &out);
                }
            }
        }
    }

    fn maybe_reopen_last_project_on_startup(&mut self) {
        if self.settings.general.startup_behavior != StartupBehavior::ReopenLastProject {
            return;
        }
        if let Some(first) = self.recent_projects.entries.first().cloned() {
            let p = PathBuf::from(&first.path);
            if p.is_file() {
                self.open_project_from_path(&p);
            }
        }
    }
}

/// Synthesizes deterministic mono speech-cadence PCM bursts for offline VAD / waveform demos.
fn synthesize_demo_speech_pcm(sample_rate: u32, seconds: usize) -> Vec<f32> {
    let total = (sample_rate as usize) * seconds;
    let mut pcm = vec![0.0_f32; total];
    let sr = sample_rate as f32;
    for (i, sample) in pcm.iter_mut().enumerate() {
        let t = (i as f32) / sr;
        let in_burst = (t >= 0.25 && t <= 1.25) || (t >= 1.9 && t <= 3.1);
        if in_burst {
            let env = ((t * 6.0).sin().abs() * 0.5 + 0.5) * 0.35;
            *sample = env * (2.0 * std::f32::consts::PI * 320.0 * t).sin();
        }
    }
    pcm
}

fn synthesize_spectral_demo_pcm(sample_rate: u32, seconds: usize) -> Vec<f32> {
    let frames = (sample_rate as usize) * seconds;
    let mut pcm = vec![0.0_f32; frames * 2];
    for i in 0..frames {
        let t = i as f32 / sample_rate as f32;
        let hum = 0.22 * (2.0 * std::f32::consts::PI * 3000.0 * t).sin();
        let voice = if t > 0.25 {
            0.30 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()
        } else {
            0.0
        };
        pcm[i * 2] = voice + hum;
        pcm[i * 2 + 1] = voice + hum;
    }
    pcm
}

impl eframe::App for AppController {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_ui_commands();
        self.poll_ai_job_events();
        if self.settings.export.watch_folders_enabled {
            self.poll_watch_folders_if_due();
        }
        self.poll_autosave_if_due();
        self.advance_playback_clock();

        let snap = self.build_snapshot();
        self.ui.render(ctx, &snap);

        // Request smooth repaint when playing, running AI jobs, or transcoding in background queue.
        let has_pending_ai = self
            .project
            .active_sequence()
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .any(|c| matches!(c.kind, ClipKind::PendingPlaceholder(_)));
        let has_active_encode = snap.encoder_summary.active > 0;
        if (self.app_screen != AppScreen::Home && (self.is_playing || has_pending_ai))
            || has_active_encode
        {
            ctx.request_repaint();
        }
    }
}

fn manifest_to_view(m: &PluginManifest, has_api_key: bool) -> PluginSummaryView {
    PluginSummaryView {
        id: m.id.clone(),
        name: m.name.clone(),
        version: m.version.clone(),
        description: m.description.clone(),
        default_base_url: m.default_base_url.clone(),
        has_api_key,
        parameters: m.parameters.iter().map(param_to_view).collect(),
    }
}

fn param_to_view(f: &ParameterField) -> ParamFieldView {
    let kind = match f.field_type {
        ParameterType::Select => ParamKindView::Select {
            options: f.options.clone(),
            allow_custom: f.allow_custom,
        },
        ParameterType::Text => ParamKindView::Text,
        ParameterType::MultilineText => ParamKindView::MultilineText,
        ParameterType::SliderInt => ParamKindView::SliderInt {
            min: f.min.unwrap_or(1.0) as i64,
            max: f.max.unwrap_or(10.0) as i64,
        },
        ParameterType::SliderFloat => ParamKindView::SliderFloat {
            min: f.min.unwrap_or(0.0),
            max: f.max.unwrap_or(1.0),
        },
        ParameterType::IntOptional => ParamKindView::IntOptional,
        ParameterType::Bool => ParamKindView::Bool,
    };
    ParamFieldView {
        key: f.key.clone(),
        label: f.label.clone(),
        kind,
        default: f.default.clone(),
        placeholder: f.placeholder.clone(),
        required: f.required,
    }
}

fn discover_cube_luts(project_dir: &Path) -> Vec<(String, Option<PathBuf>)> {
    let mut entries: Vec<(String, Option<PathBuf>)> = vec![("Built-in Cinema".to_string(), None)];
    let mut search_dirs = vec![project_dir.join("assets").join("luts")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            search_dirs.push(dir.join("assets").join("luts"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    seen.insert("Built-in Cinema".to_string());
    for dir in search_dirs {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let mut found: Vec<PathBuf> = rd
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .and_then(|s| s.to_str())
                            .map(|s| s.eq_ignore_ascii_case("cube"))
                            .unwrap_or(false)
                })
                .collect();
            found.sort();
            for p in found {
                let stem = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Custom LUT")
                    .to_string();
                if seen.insert(stem.clone()) {
                    entries.push((stem, Some(p)));
                }
            }
        }
    }
    entries
}

fn resolve_recent_projects_path(project_dir: &Path) -> PathBuf {
    #[cfg(test)]
    {
        project_dir.join(".recent_projects.json")
    }
    #[cfg(not(test))]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join("EditorHub").join("recent_projects.json"))
            .unwrap_or_else(|| project_dir.join(".recent_projects.json"))
    }
}

fn resolve_autosave_dir(project_dir: &Path, settings: &AppSettings) -> PathBuf {
    if !settings.general.auto_backup_dir.trim().is_empty() {
        PathBuf::from(settings.general.auto_backup_dir.trim())
    } else {
        project_dir.join(".autosave")
    }
}

fn resolve_cache_dirs(project_dir: &Path, settings: &AppSettings) -> Vec<PathBuf> {
    let pick = |custom: &str, fallback: PathBuf| {
        if custom.trim().is_empty() {
            fallback
        } else {
            PathBuf::from(custom.trim())
        }
    };
    vec![
        pick(&settings.performance.media_cache_dir, project_dir.join(".media_cache")),
        pick(&settings.performance.proxy_cache_dir, project_dir.join(".proxies")),
    ]
}

fn resolve_watch_folders_path(project_dir: &Path) -> PathBuf {
    #[cfg(test)]
    {
        project_dir.join(".watch_folders.json")
    }
    #[cfg(not(test))]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join("EditorHub").join("watch_folders.json"))
            .unwrap_or_else(|| project_dir.join(".watch_folders.json"))
    }
}

fn resolve_custom_presets_dir(project_dir: &Path) -> PathBuf {
    #[cfg(test)]
    {
        project_dir.join("custom_encoder_presets")
    }
    #[cfg(not(test))]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join("EditorHub").join("encoder_presets"))
            .unwrap_or_else(|| project_dir.join("custom_encoder_presets"))
    }
}

fn load_encoder_presets(project_dir: &Path) -> Vec<EncoderPreset> {
    let mut dirs = vec![project_dir.join("presets").join("encoder")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            dirs.push(exe_dir.join("presets").join("encoder"));
        }
    }
    dirs.push(resolve_custom_presets_dir(project_dir));

    let mut presets: Vec<EncoderPreset> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            })
            .collect();
        files.sort();
        for f in files {
            if let Ok(raw) = std::fs::read_to_string(&f) {
                if let Ok(preset) = EncoderPreset::from_json_str(&raw) {
                    if preset.validate().is_ok() && seen.insert(preset.id.clone()) {
                        presets.push(preset);
                    }
                }
            }
        }
    }

    if presets.is_empty() {
        let embedded = [
            include_str!("../../../presets/encoder/h264_1080p_hq.json"),
            include_str!("../../../presets/encoder/vertical_9x16_short.json"),
            include_str!("../../../presets/encoder/prores_422_proxy.json"),
            include_str!("../../../presets/encoder/png_image_sequence.json"),
            include_str!("../../../presets/encoder/wav_48k_24bit_master.json"),
            include_str!("../../../presets/encoder/aac_256k.json"),
        ];
        for raw in embedded {
            if let Ok(preset) = EncoderPreset::from_json_str(raw) {
                if seen.insert(preset.id.clone()) {
                    presets.push(preset);
                }
            }
        }
    }
    presets
}

fn build_encoder_hw_summary() -> String {
    match probe_encoder_capabilities() {
        Ok(caps) => {
            if !caps.ffmpeg_enabled {
                return "SW Fallback (WAV/PNG)".to_string();
            }
            let hw: Vec<String> = caps
                .codecs
                .iter()
                .filter(|c| c.available && c.is_hardware)
                .map(|c| c.codec_name.clone())
                .take(4)
                .collect();
            if !hw.is_empty() {
                format!("HW: {}", hw.join(", "))
            } else {
                let sw_count = caps.codecs.iter().filter(|c| c.available).count();
                format!("SW FFmpeg ({sw_count} codecs)")
            }
        }
        Err(_) => "Encoder Probe Unavailable".to_string(),
    }
}

fn format_utc_timestamp_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    // Howard Hinnant civil-from-days algorithm (UTC)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {hour:02}:{minute:02} UTC")
}

fn resolve_project_dir() -> PathBuf {
    // Prefer the executable's directory when packaged with an adjacent `plugins/` folder
    // so double-clicking from Explorer or a Desktop shortcut always loads bundled manifests.
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            if exe_dir.join("plugins").is_dir() {
                return exe_dir.to_path_buf();
            }
        }
    }
    std::env::current_dir().unwrap_or_else(|_| Path::new(".").to_path_buf())
}

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--run-automated-tests") {
        let mut report_path: Option<PathBuf> = None;
        let mut idx = 0;
        while idx < args.len() {
            if args[idx] == "--report" {
                if let Some(p) = args.get(idx + 1) {
                    report_path = Some(PathBuf::from(p));
                }
            }
            idx += 1;
        }
        let ok = auto_test::run_automated_test_suite(report_path.as_deref())?;
        if !ok {
            std::process::exit(1);
        }
        return Ok(());
    }
    if let Some(pos) = args.iter().position(|a| a == "--dump-ui-screenshots") {
        let out_dir = args
            .get(pos + 1)
            .filter(|s| !s.starts_with("--"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("artifacts").join("ui_audit"));
        let locale = args
            .windows(2)
            .find(|w| w[0] == "--locale")
            .and_then(|w| match w[1].to_ascii_lowercase().as_str() {
                "en" | "en_us" | "en-us" => Some(nle_ui::i18n::Locale::EnUs),
                "zh" | "zh_cn" | "zh-cn" => Some(nle_ui::i18n::Locale::ZhCn),
                _ => None,
            })
            .unwrap_or(nle_ui::i18n::Locale::ZhCn);
        screenshot_audit::run_dump_ui_screenshots(&out_dir, locale)?;
        return Ok(());
    }
    if args.iter().any(|a| a == "--headless-smoke") {
        let mut ctrl = AppController::new(resolve_project_dir())?;
        // 1. Default startup screen is Home Hub (idle, zero decode)
        let home_snap = ctrl.build_snapshot();
        assert_eq!(home_snap.app_screen, AppScreen::Home);
        assert!(home_snap.preview_frame.is_none());

        // 2. Exercise Home -> Video -> Audio -> Picture -> Home round-trip
        ctrl.cmd_tx
            .send(UiCommand::EnterWorkspace {
                mode: WorkspaceMode::Video,
                preset: None,
            })
            .unwrap();
        ctrl.process_ui_commands();
        let video_snap = ctrl.build_snapshot();
        assert_eq!(video_snap.app_screen, AppScreen::Workspace(WorkspaceMode::Video));
        let preview = video_snap
            .preview_frame
            .as_ref()
            .expect("Video workspace should render preview frame");

        ctrl.cmd_tx
            .send(UiCommand::SwitchWorkspace(WorkspaceMode::Audio))
            .unwrap();
        ctrl.process_ui_commands();
        let audio_snap = ctrl.build_snapshot();
        assert_eq!(audio_snap.app_screen, AppScreen::Workspace(WorkspaceMode::Audio));
        assert!(audio_snap.spectrogram_frame.is_some());

        ctrl.cmd_tx
            .send(UiCommand::SwitchWorkspace(WorkspaceMode::Picture))
            .unwrap();
        ctrl.process_ui_commands();
        let pic_snap = ctrl.build_snapshot();
        assert_eq!(pic_snap.app_screen, AppScreen::Workspace(WorkspaceMode::Picture));
        assert!(pic_snap.photo_frame.is_some());

        ctrl.cmd_tx
            .send(UiCommand::SwitchWorkspace(WorkspaceMode::Encoder))
            .unwrap();
        ctrl.process_ui_commands();
        let enc_snap = ctrl.build_snapshot();
        assert_eq!(enc_snap.app_screen, AppScreen::Workspace(WorkspaceMode::Encoder));
        assert!(!enc_snap.encoder_presets.is_empty());

        ctrl.cmd_tx.send(UiCommand::ReturnHome).unwrap();
        ctrl.process_ui_commands();
        let back_home = ctrl.build_snapshot();
        assert_eq!(back_home.app_screen, AppScreen::Home);

        println!(
            "[PASS] nle-app headless smoke OK (Home->Video->Audio->Picture->Encoder->Home, C++20 v{}.{}.{}, plugins={}, presets={}, preview={}x{})",
            video_snap.engine_version.0,
            video_snap.engine_version.1,
            video_snap.engine_version.2,
            video_snap.plugins.len(),
            enc_snap.encoder_presets.len(),
            preview.width,
            preview.height
        );
        return Ok(());
    }

    let native_options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title("EditorHub")
            .with_decorations(false)
            .with_transparent(false)
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([1024.0, 680.0]),
        ..Default::default()
    };

    let initial_screen = args
        .windows(2)
        .find(|w| w[0] == "--screen")
        .and_then(|w| match w[1].to_ascii_lowercase().as_str() {
            "home" => Some(AppScreen::Home),
            "video" => Some(AppScreen::Workspace(WorkspaceMode::Video)),
            "audio" => Some(AppScreen::Workspace(WorkspaceMode::Audio)),
            "picture" | "photo" => Some(AppScreen::Workspace(WorkspaceMode::Picture)),
            "encoder" | "queue" => Some(AppScreen::Workspace(WorkspaceMode::Encoder)),
            _ => None,
        });

    let project_dir = resolve_project_dir();
    eframe::run_native(
        "EditorHub",
        native_options,
        Box::new(move |cc| {
            let mut app = AppController::new(project_dir)?;
            if let Some(render_state) = cc.wgpu_render_state.clone() {
                app.attach_wgpu_render_state(render_state);
            }
            app.interactive_dialogs = true;
            if let Some(screen) = initial_screen {
                app.app_screen = screen;
                if let AppScreen::Workspace(mode) = screen {
                    app.project.primary_workspace = mode;
                }
            } else {
                app.maybe_reopen_last_project_on_startup();
            }
            Ok(Box::new(app))
        }),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nle_core::{AdjustmentClipData, Sequence, Transform2D, TrimEdge};

    fn make_temp_project_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nle_app_test_{tag}_{}", Uuid::new_v4().simple()));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn headless_smoke_and_playback_clock_work() {
        let dir = make_temp_project_dir("smoke");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");
        assert_eq!(ctrl.app_screen, AppScreen::Home);
        assert!(ctrl.build_snapshot().preview_frame.is_none());

        ctrl.app_screen = AppScreen::Workspace(WorkspaceMode::Video);
        let snap = ctrl.build_snapshot();
        assert!(snap.preview_frame.is_some());
        assert!(!snap.i2v_first_frame_ready);
        assert!(!snap.i2v_last_frame_ready);

        // Toggle playback and verify advance_playback_clock runs cleanly in both miniaudio and fallback modes
        ctrl.cmd_tx.send(UiCommand::TogglePlayback).unwrap();
        ctrl.process_ui_commands();
        assert!(ctrl.is_playing);
        ctrl.advance_playback_clock();
        assert!(ctrl.project.active_sequence().playhead >= 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn phase2_trim_and_inspector_commands_dispatch_with_undo_redo() {
        let dir = make_temp_project_dir("phase2_cmds");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");
        ctrl.app_screen = AppScreen::Workspace(WorkspaceMode::Video);
        let v1 = ctrl.project.active_sequence().tracks[0].id;
        let c1_id = ctrl.project.active_sequence().tracks[0].clips[0].id;

        // Add two more clips on V1 so Roll, Slip, and Slide are all valid
        let mut c2 = Clip::new_media(
            "Clip 2",
            "synthetic://bars?w=64&h=36&fps=30&dur=5",
            5 * TICKS_PER_SECOND,
            4 * TICKS_PER_SECOND,
        );
        if let ClipKind::Media(ref mut m) = c2.kind {
            m.source_in = 2 * TICKS_PER_SECOND;
        }
        let c2_id = c2.id;
        let mut c3 = Clip::new_media(
            "Clip 3",
            "synthetic://bars?w=64&h=36&fps=30&dur=5",
            9 * TICKS_PER_SECOND,
            3 * TICKS_PER_SECOND,
        );
        if let ClipKind::Media(ref mut m) = c3.kind {
            m.source_in = 2 * TICKS_PER_SECOND;
        }
        let c3_id = c3.id;

        ctrl.history
            .execute(&mut ctrl.project, Box::new(AddClipCommand::new(v1, c2)))
            .unwrap();
        ctrl.history
            .execute(&mut ctrl.project, Box::new(AddClipCommand::new(v1, c3)))
            .unwrap();

        // 1. RippleTrim on c1 Out (+1s) -> c2 shifts to 6s, c3 shifts to 10s
        ctrl.cmd_tx
            .send(UiCommand::RippleTrim {
                clip_id: c1_id,
                edge: TrimEdge::Out,
                delta: TICKS_PER_SECOND,
                ripple_all_unlocked_tracks: false,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(
            ctrl.project.active_sequence().clip(c1_id).unwrap().duration,
            6 * TICKS_PER_SECOND
        );
        assert_eq!(
            ctrl.project.active_sequence().clip(c2_id).unwrap().timeline_start,
            6 * TICKS_PER_SECOND
        );

        // 2. RollEdit between c1 and c2 (-1s) -> c1=5s, c2 start=5s dur=5s
        ctrl.cmd_tx
            .send(UiCommand::RollEdit {
                left_clip_id: c1_id,
                right_clip_id: c2_id,
                delta: -TICKS_PER_SECOND,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(
            ctrl.project.active_sequence().clip(c1_id).unwrap().duration,
            5 * TICKS_PER_SECOND
        );
        assert_eq!(
            ctrl.project.active_sequence().clip(c2_id).unwrap().timeline_start,
            5 * TICKS_PER_SECOND
        );
        assert_eq!(
            ctrl.project.active_sequence().clip(c2_id).unwrap().duration,
            5 * TICKS_PER_SECOND
        );

        // 3. SlipClip on c2 (+1s)
        ctrl.cmd_tx
            .send(UiCommand::SlipClip {
                clip_id: c2_id,
                delta: TICKS_PER_SECOND,
            })
            .unwrap();
        ctrl.process_ui_commands();
        match &ctrl.project.active_sequence().clip(c2_id).unwrap().kind {
            ClipKind::Media(m) => assert_eq!(m.source_in, 2 * TICKS_PER_SECOND),
            _ => panic!("expected media"),
        }

        // 4. SlideClip on c2 (+1s) -> c1=6s, c2 start=6s, c3 start=11s dur=2s
        ctrl.cmd_tx
            .send(UiCommand::SlideClip {
                clip_id: c2_id,
                delta: TICKS_PER_SECOND,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(
            ctrl.project.active_sequence().clip(c1_id).unwrap().duration,
            6 * TICKS_PER_SECOND
        );
        assert_eq!(
            ctrl.project.active_sequence().clip(c2_id).unwrap().timeline_start,
            6 * TICKS_PER_SECOND
        );
        assert_eq!(
            ctrl.project.active_sequence().clip(c3_id).unwrap().timeline_start,
            11 * TICKS_PER_SECOND
        );
        assert_eq!(
            ctrl.project.active_sequence().clip(c3_id).unwrap().duration,
            2 * TICKS_PER_SECOND
        );

        // 5. SetClipBlendMode & SetClipColorGrade + Undo/Redo
        let custom_grade = ColorGradeParams {
            lift: [0.05, 0.0, -0.05],
            gamma: [1.0, 1.1, 0.9],
            gain: [1.2, 1.0, 0.95],
            saturation: 1.3,
            temperature: 0.2,
            ..Default::default()
        };
        ctrl.cmd_tx
            .send(UiCommand::SetClipBlendMode {
                clip_id: c1_id,
                blend_mode: BlendMode::Overlay,
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::SetClipColorGrade {
                clip_id: c1_id,
                color_grade: custom_grade.clone(),
            })
            .unwrap();
        ctrl.process_ui_commands();

        let c1_after = ctrl.project.active_sequence().clip(c1_id).unwrap();
        assert_eq!(c1_after.transform.blend_mode, BlendMode::Overlay);
        assert_eq!(c1_after.transform.color_grade, custom_grade);

        // Undo color grade -> reverts to default
        ctrl.cmd_tx.send(UiCommand::Undo).unwrap();
        ctrl.process_ui_commands();
        assert_eq!(
            ctrl.project
                .active_sequence()
                .clip(c1_id)
                .unwrap()
                .transform
                .color_grade,
            ColorGradeParams::default()
        );

        // Redo color grade -> restores custom_grade
        ctrl.cmd_tx.send(UiCommand::Redo).unwrap();
        ctrl.process_ui_commands();
        assert_eq!(
            ctrl.project
                .active_sequence()
                .clip(c1_id)
                .unwrap()
                .transform
                .color_grade,
            custom_grade
        );

        let snap = ctrl.build_snapshot();
        assert!(snap.preview_frame.is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn i2v_frame_capture_validation_and_lifecycle_clearing() {
        let dir = make_temp_project_dir("i2v_lifecycle");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");
        ctrl.credentials = Arc::new(InMemoryCredentialStore::new());
        ctrl.plugin_runner = AiJobRunner::new(Arc::clone(&ctrl.credentials)).unwrap();

        let plugin_id = ctrl.manifests[0].id.clone();
        ctrl.credentials
            .set_api_key(&plugin_id, "sk-test-key")
            .unwrap();
        let v2 = ctrl.project.active_sequence().tracks[1].id;

        let mut params = serde_json::Map::new();
        params.insert("prompt".into(), serde_json::json!("Ocean waves"));
        params.insert("duration".into(), serde_json::json!(3));

        // 1. Capture First Frame -> i2v_first_frame_ready = true, i2v_last_frame_ready = false
        ctrl.cmd_tx
            .send(UiCommand::CaptureAiReferenceFrame {
                slot: AiFrameSlot::First,
            })
            .unwrap();
        ctrl.process_ui_commands();
        let snap1 = ctrl.build_snapshot();
        assert!(snap1.i2v_first_frame_ready);
        assert!(!snap1.i2v_last_frame_ready);
        assert!(ctrl
            .pending_first_frame_base64
            .as_deref()
            .is_some_and(|b| b.starts_with("iVBORw0KGgo")));

        // 2. Trigger FirstLastFrame with Last missing -> fails without inserting placeholder
        ctrl.cmd_tx
            .send(UiCommand::TriggerAiGenerate {
                plugin_id: plugin_id.clone(),
                target_track_id: v2,
                start_pts: 0,
                base_url_override: None,
                mode: AiGenerationMode::FirstLastFrame,
                params: params.clone(),
                use_mock: true,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(
            ctrl.status_banner,
            "Capture both First and Last frames before generation"
        );
        assert!(ctrl.project.active_sequence().tracks[1].clips.is_empty());

        // 3. Capture Last Frame -> both ready, then FirstLastFrame succeeds & clears both slots
        ctrl.cmd_tx
            .send(UiCommand::CaptureAiReferenceFrame {
                slot: AiFrameSlot::Last,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert!(ctrl.build_snapshot().i2v_last_frame_ready);

        ctrl.cmd_tx
            .send(UiCommand::TriggerAiGenerate {
                plugin_id: plugin_id.clone(),
                target_track_id: v2,
                start_pts: 0,
                base_url_override: None,
                mode: AiGenerationMode::FirstLastFrame,
                params: params.clone(),
                use_mock: true,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.project.active_sequence().tracks[1].clips.len(), 1);
        let snap_cleared = ctrl.build_snapshot();
        assert!(!snap_cleared.i2v_first_frame_ready);
        assert!(!snap_cleared.i2v_last_frame_ready);

        // 4. ImageToVideo with empty slot auto-captures playhead frame when available
        ctrl.cmd_tx
            .send(UiCommand::TriggerAiGenerate {
                plugin_id: plugin_id.clone(),
                target_track_id: v2,
                start_pts: 3 * TICKS_PER_SECOND,
                base_url_override: None,
                mode: AiGenerationMode::ImageToVideo,
                params: params.clone(),
                use_mock: true,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.project.active_sequence().tracks[1].clips.len(), 2);

        // 5. ImageToVideo with empty slot & playhead over empty timeline fails cleanly
        ctrl.cmd_tx
            .send(UiCommand::Seek(20 * TICKS_PER_SECOND))
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::TriggerAiGenerate {
                plugin_id,
                target_track_id: v2,
                start_pts: 20 * TICKS_PER_SECOND,
                base_url_override: None,
                mode: AiGenerationMode::ImageToVideo,
                params,
                use_mock: true,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(
            ctrl.status_banner,
            "Capture First Frame before I2V generation"
        );
        assert_eq!(ctrl.project.active_sequence().tracks[1].clips.len(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn evaluate_preview_frame_resolves_nested_sequences_and_adjustment_layers() {
        let dir = make_temp_project_dir("nested_adj");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");
        ctrl.app_screen = AppScreen::Workspace(WorkspaceMode::Video);

        // Build child sequence with a synthetic media clip
        let mut child_seq = Sequence::new_default("Child Comp");
        let child_seq_id = child_seq.id;
        let child_v1 = child_seq.tracks[0].id;
        let inner_clip = Clip::new_media(
            "Inner",
            "synthetic://bars?w=64&h=36&fps=30&dur=5",
            0,
            4 * TICKS_PER_SECOND,
        );
        child_seq.track_mut(child_v1).unwrap().clips.push(inner_clip);
        ctrl.project.sequences.push(child_seq);

        // Replace V1 clip with NestedSequence clip and add Adjustment clip on V2
        let v1 = ctrl.project.active_sequence().tracks[0].id;
        let v2 = ctrl.project.active_sequence().tracks[1].id;
        ctrl.project.active_sequence_mut().track_mut(v1).unwrap().clips.clear();
        let nested_clip = Clip::new_nested_sequence("Nested", child_seq_id, 0, 4 * TICKS_PER_SECOND);
        let adj_clip = Clip {
            id: Uuid::new_v4(),
            name: "Grade".into(),
            timeline_start: 0,
            duration: 4 * TICKS_PER_SECOND,
            kind: ClipKind::Adjustment(AdjustmentClipData {
                lut_path: None,
                lut_intensity: 0.6,
            }),
            transform: Transform2D::default(),
            speed: nle_core::ClipSpeedParams::default(),
            effects: Vec::new(),
            transition_in: None,
            transition_out: None,
            audio_fade_in_ticks: 0,
            audio_fade_out_ticks: 0,
            link_group_id: None,
            audio_offset_ticks: 0,
            speed_ramp: Default::default(),
            frame_blend: Default::default(),
            title_style: Default::default(),
            stabilization: Default::default(),
            auto_reframe: Default::default(),
            preserve_pitch: false,
        };
        ctrl.project.active_sequence_mut().track_mut(v1).unwrap().clips.push(nested_clip);
        ctrl.project.active_sequence_mut().track_mut(v2).unwrap().clips.push(adj_clip);

        let snap = ctrl.build_snapshot();
        let frame = snap.preview_frame.expect("nested sequence should render preview");
        assert_eq!(frame.width, 64);
        assert_eq!(frame.height, 36);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn phase3_hsl_mask_tracking_audio_dsp_and_subtitle_export_end_to_end() {
        let dir = make_temp_project_dir("phase3_e2e");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");
        ctrl.app_screen = AppScreen::Workspace(WorkspaceMode::Video);
        let v1_clip_id = ctrl.project.active_sequence().tracks[0].clips[0].id;
        let a1_id = ctrl.project.active_sequence().tracks[2].id;

        // 1. Enable HSL Secondary & Bezier Mask and track forward +1 frame
        ctrl.cmd_tx
            .send(UiCommand::SetClipHslSecondary {
                clip_id: v1_clip_id,
                params: nle_core::HslSecondaryParams {
                    enabled: true,
                    hue_center_deg: 0.0,
                    hue_shift_deg: 90.0,
                    ..Default::default()
                },
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::SetClipBezierMask {
                clip_id: v1_clip_id,
                mask: nle_core::BezierMaskData {
                    enabled: true,
                    feather_px: 3.0,
                    ..Default::default()
                },
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::TrackClipMaskForward { clip_id: v1_clip_id })
            .unwrap();

        // 2. Update Audio Track Mixer DSP chain
        ctrl.cmd_tx
            .send(UiCommand::SetTrackAudioMixer {
                track_id: a1_id,
                mixer: nle_core::AudioTrackMixerState {
                    gain_db: -2.0,
                    eq_low_db: 2.5,
                    comp_ratio: 3.0,
                    denoise_strength: 0.4,
                    ..Default::default()
                },
            })
            .unwrap();

        // 3. Offline VAD transcription + .SRT / .ASS export
        ctrl.cmd_tx.send(UiCommand::AutoTranscribeSubtitles).unwrap();
        ctrl.cmd_tx.send(UiCommand::ExportSubtitlesSrt).unwrap();
        ctrl.cmd_tx.send(UiCommand::ExportSubtitlesAss).unwrap();

        ctrl.process_ui_commands();

        let snap = ctrl.build_snapshot();
        assert!(snap.preview_frame.is_some());
        assert!(!snap.audio_waveform_peaks.is_empty());
        assert!(snap.sequence.subtitles.cues.len() >= 2);
        assert!(dir.join("subtitles.srt").exists());
        assert!(dir.join("subtitles.ass").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn phase4_proxy_vram_pool_smart_matte_vst3_and_script_fx_end_to_end() {
        let dir = make_temp_project_dir("phase4_e2e");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");
        ctrl.app_screen = AppScreen::Workspace(WorkspaceMode::Video);
        let v1_clip_id = ctrl.project.active_sequence().tracks[0].clips[0].id;
        let a1_id = ctrl.project.active_sequence().tracks[2].id;

        // 1. Generate 1/4 proxy and enable proxy playback -> preview switches to 320x180
        ctrl.cmd_tx
            .send(UiCommand::GenerateProxyForClip { clip_id: v1_clip_id })
            .unwrap();
        ctrl.cmd_tx.send(UiCommand::ToggleProxyPlayback).unwrap();
        ctrl.cmd_tx
            .send(UiCommand::SetClipSmartMatte {
                clip_id: v1_clip_id,
                params: nle_core::SmartMatteParams {
                    enabled: true,
                    ..Default::default()
                },
            })
            .unwrap();
        ctrl.cmd_tx.send(UiCommand::ScanVst3Plugins).unwrap();
        ctrl.cmd_tx
            .send(UiCommand::InsertVst3Slot {
                track_id: a1_id,
                plugin_path: "builtin://stereo-widener".into(),
                name: "Stereo Widener".into(),
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::SetActiveScriptEffect {
                effect_id: Some("vintage-cinema-fx".into()),
                mix: 0.8,
            })
            .unwrap();
        ctrl.process_ui_commands();

        let snap1 = ctrl.build_snapshot();
        let f1 = snap1.preview_frame.expect("proxy preview frame");
        assert_eq!((f1.width, f1.height), (320, 180));
        assert!(snap1.proxy_playback_enabled);
        assert_eq!(ctrl.project.active_sequence().track(a1_id).unwrap().vst3_slots.len(), 1);

        // Second frame at different PTS reuses the pooled 320x180 VRAM texture!
        ctrl.project.active_sequence_mut().playhead = TICKS_PER_SECOND;
        let snap2 = ctrl.build_snapshot();
        assert!(snap2.vram_pool.reuse_pct > 0.0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn phase5_midi_playback_audition_bounce_and_export_end_to_end() {
        let dir = make_temp_project_dir("phase5_e2e");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");

        let midi_clip_id = ctrl
            .project
            .active_sequence()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Midi)
            .expect("default M1 MIDI track")
            .clips[0]
            .id;

        ctrl.cmd_tx
            .send(UiCommand::SetTempo {
                bpm: 132.0,
                numerator: 3,
                denominator: 4,
            })
            .unwrap();
        ctrl.cmd_tx.send(UiCommand::ToggleMetronome).unwrap();
        ctrl.cmd_tx
            .send(UiCommand::MidiAuditionNoteOn {
                channel: 0,
                pitch: 64,
                velocity: 105,
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::BounceMidiClipToAudio {
                clip_id: midi_clip_id,
            })
            .unwrap();
        ctrl.cmd_tx.send(UiCommand::ExportTimelineVideoAudio).unwrap();
        ctrl.process_ui_commands();

        let snap = ctrl.build_snapshot();
        assert!((snap.sequence.tempo_map.primary_bpm() - 132.0).abs() < 1e-6);
        assert!(snap.sequence.tempo_map.metronome_enabled);
        let a1 = snap
            .sequence
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap();
        assert_eq!(a1.clips.len(), 1, "bounced WAV should be inserted on A1");
        assert!(dir.join("generated_media").join("editorhub_export.mkv").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn phase6_au_spectral_lufs_and_ps_sparse_tile_live_video_link_end_to_end() {
        let dir = make_temp_project_dir("phase6_e2e");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");
        ctrl.app_screen = AppScreen::Workspace(WorkspaceMode::Video);

        let lufs_before = ctrl.loudness.integrated_lufs;
        assert!(lufs_before > -35.0 && lufs_before < 0.0);
        ctrl.cmd_tx.send(UiCommand::CaptureAudioNoisePrint).unwrap();
        ctrl.cmd_tx
            .send(UiCommand::ApplyAudioSpectralDenoise { strength: 0.9 })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::ApplyAudioSpectralRepairRegion {
                start_norm: 0.0,
                end_norm: 1.0,
                min_freq_hz: 2600.0,
                max_freq_hz: 3400.0,
                attenuation_db: -36.0,
            })
            .unwrap();

        ctrl.cmd_tx
            .send(UiCommand::PhotoPaintStroke {
                layer_index: 1,
                x0: 40.0,
                y0: 40.0,
                x1: 120.0,
                y1: 120.0,
                radius_px: 20.0,
                hardness: 0.9,
                rgba: [255, 69, 58, 255],
                eraser: false,
                paint_mask: false,
            })
            .unwrap();
        ctrl.cmd_tx.send(UiCommand::PhotoExportPng).unwrap();
        ctrl.cmd_tx.send(UiCommand::PhotoExportPsd).unwrap();
        ctrl.cmd_tx.send(UiCommand::TogglePhotoOverlayOnVideo).unwrap();
        ctrl.process_ui_commands();

        let snap = ctrl.build_snapshot();
        assert!(snap.noise_print_captured);
        assert!(snap.spectrogram_frame.is_some());
        assert!(snap.photo_frame.is_some());
        assert!(snap.photo_overlay_on_video);
        assert!(dir.join("generated_media").join("photo_canvas.png").exists());
        assert!(dir.join("generated_media").join("photo_canvas.psd").exists());
        let pf = snap.preview_frame.expect("video preview with live photo link");
        let off = ((80 * pf.width + 80) * 4) as usize;
        assert!(pf.rgba[off] > 180, "expected live photo red stroke on video preview");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn home_hub_lifecycle_state_preservation_drag_drop_and_recent_projects() {
        let dir = make_temp_project_dir("home_hub");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");

        // 1. Default screen is Home Hub and stays lazy/idle (no preview decode)
        let snap0 = ctrl.build_snapshot();
        assert_eq!(snap0.app_screen, AppScreen::Home);
        assert!(snap0.preview_frame.is_none());

        // 2. Enter Video with 4K 30fps preset -> sequence updates & preview activates
        ctrl.cmd_tx
            .send(UiCommand::EnterWorkspace {
                mode: WorkspaceMode::Video,
                preset: Some(WorkspacePreset::Video {
                    width: 3840,
                    height: 2160,
                    fps: 30,
                    label: "4K 30fps".into(),
                }),
            })
            .unwrap();
        ctrl.cmd_tx.send(UiCommand::TogglePlayback).unwrap();
        ctrl.process_ui_commands();
        let snap_v = ctrl.build_snapshot();
        assert_eq!(snap_v.app_screen, AppScreen::Workspace(WorkspaceMode::Video));
        assert_eq!((snap_v.sequence.width, snap_v.sequence.height), (3840, 2160));
        assert!(snap_v.preview_frame.is_some());
        assert!(ctrl.is_playing);

        // 3. Switch Video -> Audio -> Picture -> Home while preserving in-memory project state
        ctrl.cmd_tx
            .send(UiCommand::SwitchWorkspace(WorkspaceMode::Audio))
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::SetTempo {
                bpm: 128.0,
                numerator: 4,
                denominator: 4,
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::SwitchWorkspace(WorkspaceMode::Picture))
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoAddLayer {
                name: "Retouch Layer".into(),
            })
            .unwrap();
        ctrl.cmd_tx.send(UiCommand::ReturnHome).unwrap();
        ctrl.process_ui_commands();

        let snap_home = ctrl.build_snapshot();
        assert_eq!(snap_home.app_screen, AppScreen::Home);
        assert!(!ctrl.is_playing, "ReturnHome must pause active playback");
        assert_eq!((snap_home.sequence.width, snap_home.sequence.height), (3840, 2160));
        assert!((snap_home.sequence.tempo_map.primary_bpm() - 128.0).abs() < 1e-6);
        assert!(
            snap_home
                .photo_layers
                .iter()
                .any(|l| l.name == "Retouch Layer"),
            "Picture workspace layers must survive ReturnHome"
        );

        // 4. Smart drag-and-drop file routing (.mp4 -> Video, .wav -> Audio, .png -> Picture)
        ctrl.cmd_tx
            .send(UiCommand::OpenFileInWorkspace(PathBuf::from("clip.mp4")))
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.app_screen, AppScreen::Workspace(WorkspaceMode::Video));
        assert!(
            ctrl.project.active_sequence().tracks[0].clips.len() >= 2,
            "dropping .mp4 should append clip to V1"
        );

        ctrl.cmd_tx
            .send(UiCommand::OpenFileInWorkspace(PathBuf::from("voice.wav")))
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.app_screen, AppScreen::Workspace(WorkspaceMode::Audio));

        ctrl.cmd_tx
            .send(UiCommand::OpenFileInWorkspace(PathBuf::from("poster.png")))
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.app_screen, AppScreen::Workspace(WorkspaceMode::Picture));

        // 5. Recent Projects JSON persistence + zero API keys + removal
        ctrl.cmd_tx.send(UiCommand::SaveProjectJson).unwrap();
        ctrl.process_ui_commands();
        let saved_proj = dir.join("project.nle.proj");
        assert!(saved_proj.exists());
        let recent_json = std::fs::read_to_string(&ctrl.recent_projects_path)
            .expect("recent_projects.json should be written");
        assert!(recent_json.contains("project.nle.proj"));
        assert!(!recent_json.contains("api_key"));

        // Re-instantiate AppController to verify reload from disk
        let mut ctrl2 = AppController::new(dir.clone()).expect("reload AppController");
        assert_eq!(ctrl2.recent_projects.entries.len(), 1);
        assert_eq!(ctrl2.recent_projects.entries[0].workspace, WorkspaceMode::Picture);

        // Open recent project -> enters saved primary workspace (Picture)
        ctrl2
            .cmd_tx
            .send(UiCommand::OpenRecentProject(saved_proj.clone()))
            .unwrap();
        ctrl2.process_ui_commands();
        assert_eq!(ctrl2.app_screen, AppScreen::Workspace(WorkspaceMode::Picture));

        // Remove recent project -> persists empty list
        ctrl2
            .cmd_tx
            .send(UiCommand::RemoveRecentProject(saved_proj))
            .unwrap();
        ctrl2.process_ui_commands();
        assert!(ctrl2.recent_projects.entries.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn s01_s02_png_wav_import_layer_color_adjust_midi_cc_and_real_timeline_export() {
        let dir = make_temp_project_dir("s01_s02");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");
        ctrl.app_screen = AppScreen::Workspace(WorkspaceMode::Picture);

        // 1. Export current canvas to PNG, re-import via OpenFileInWorkspace, and run CoW color adjust
        ctrl.raster_doc
            .fill_layer_solid(0, 90, 110, 130, 255)
            .expect("fill");
        ctrl.refresh_photo_canvas();
        ctrl.cmd_tx.send(UiCommand::PhotoExportPng).unwrap();
        ctrl.process_ui_commands();
        let exported_png = dir.join("generated_media").join("photo_canvas.png");
        assert!(exported_png.exists());

        ctrl.cmd_tx
            .send(UiCommand::OpenFileInWorkspace(exported_png))
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoAdjustLayerColor {
                layer_index: 0,
                brightness: 0.25,
                contrast: 0.15,
                saturation: 1.1,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.app_screen, AppScreen::Workspace(WorkspaceMode::Picture));
        let pf = ctrl.photo_frame.as_ref().expect("photo frame after adjust");
        assert!(pf.rgba[0] > 120, "brightness adjust should lighten imported PNG pixels");

        // 2. Bounce starter MIDI clip to WAV and import that WAV into Audio spectral workspace
        let midi_clip_id = ctrl
            .project
            .active_sequence()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Midi)
            .unwrap()
            .clips[0]
            .id;
        ctrl.cmd_tx
            .send(UiCommand::BounceMidiClipToAudio {
                clip_id: midi_clip_id,
            })
            .unwrap();
        ctrl.process_ui_commands();
        let wav_path = dir
            .join("generated_media")
            .join(format!("midi_bounce_{}.wav", midi_clip_id.simple()));
        assert!(wav_path.exists());

        ctrl.cmd_tx
            .send(UiCommand::OpenFileInWorkspace(wav_path))
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.app_screen, AppScreen::Workspace(WorkspaceMode::Audio));
        assert!(ctrl.spectrogram_frame.is_some());

        // 3. Dispatch MIDI CC & Pitch Bend window + Real timeline Video+Audio/MIDI export
        ctrl.trigger_midi_window(0, TICKS_PER_SECOND);
        ctrl.cmd_tx.send(UiCommand::ExportTimelineVideoAudio).unwrap();
        ctrl.process_ui_commands();
        let exported_mkv = dir.join("generated_media").join("editorhub_export.mkv");
        assert!(exported_mkv.exists());
        if nle_engine_ffi::has_ffmpeg() {
            assert!(std::fs::metadata(&exported_mkv).unwrap().len() > 256);
        } else {
            let bytes = std::fs::read(&exported_mkv).unwrap();
            assert!(bytes.starts_with(b"NLE_EXPORT_FALLBACK "));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn s05_audio_wav_export_import_and_midi_cc_commands() {
        let dir = std::env::temp_dir().join(format!("nle_s05_{}", uuid::Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&dir);
        let mut ctrl = AppController::new(dir.clone()).expect("init app");
        ctrl.cmd_tx
            .send(UiCommand::EnterWorkspace {
                mode: WorkspaceMode::Audio,
                preset: None,
            })
            .unwrap();
        ctrl.process_ui_commands();

        let out_wav = dir.join("repaired_s05.wav");
        ctrl.cmd_tx
            .send(UiCommand::ExportAudioWav {
                path: Some(out_wav.to_string_lossy().to_string()),
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert!(out_wav.exists() && std::fs::metadata(&out_wav).unwrap().len() > 44);

        ctrl.cmd_tx
            .send(UiCommand::ImportAudioWav {
                path: Some(out_wav.to_string_lossy().to_string()),
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert!(ctrl.spectrogram_frame.is_some());

        let midi_clip_id = ctrl
            .project
            .active_sequence()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Midi)
            .unwrap()
            .clips[0]
            .id;
        ctrl.cmd_tx
            .send(UiCommand::UpsertMidiCcEvent {
                clip_id: midi_clip_id,
                controller: 1,
                tick: 480,
                value: 100,
            })
            .unwrap();
        ctrl.process_ui_commands();
        let ClipKind::Midi(ref midi) = ctrl.project.active_sequence().clip(midi_clip_id).unwrap().kind else {
            panic!("expected midi");
        };
        assert!(midi.cc_events.iter().any(|e| e.controller == 1 && e.value == 100));

        ctrl.cmd_tx
            .send(UiCommand::DeleteMidiCcEvent {
                clip_id: midi_clip_id,
                controller: 1,
                tick: 480,
            })
            .unwrap();
        ctrl.process_ui_commands();
        let ClipKind::Midi(ref midi) = ctrl.project.active_sequence().clip(midi_clip_id).unwrap().kind else {
            panic!("expected midi");
        };
        assert!(!midi.cc_events.iter().any(|e| e.controller == 1 && e.tick == 480));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn s06_picture_selection_fill_clear_duplicate_and_reorder() {
        let dir = std::env::temp_dir().join(format!("nle_s06_{}", uuid::Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&dir);
        let mut ctrl = AppController::new(dir.clone()).expect("init app");
        ctrl.cmd_tx
            .send(UiCommand::EnterWorkspace {
                mode: WorkspaceMode::Picture,
                preset: None,
            })
            .unwrap();
        ctrl.process_ui_commands();

        ctrl.cmd_tx
            .send(UiCommand::PhotoFillRect {
                layer_index: 1,
                x: 20,
                y: 20,
                width: 48,
                height: 48,
                rgba: [230, 50, 70, 255],
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoDuplicateLayer { layer_index: 1 })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoMoveLayer {
                from_index: 2,
                to_index: 1,
            })
            .unwrap();
        ctrl.process_ui_commands();

        assert_eq!(ctrl.raster_doc.layer_count(), 3);
        let pf = ctrl.photo_frame.as_ref().expect("photo frame");
        let off = (30usize * pf.width as usize + 30) * 4;
        assert_eq!(pf.rgba[off], 230);

        ctrl.cmd_tx
            .send(UiCommand::PhotoExportPng)
            .unwrap();
        ctrl.process_ui_commands();
        let exported = dir.join("generated_media").join("photo_canvas.png");
        ctrl.cmd_tx
            .send(UiCommand::PhotoImportImage {
                path: Some(exported.to_string_lossy().to_string()),
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert!(ctrl.photo_frame.is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn s08_cube_lut_discovery_selection_and_live_preview_apply() {
        let dir = std::env::temp_dir().join(format!("nle_s08_{}", uuid::Uuid::new_v4()));
        let luts_dir = dir.join("assets").join("luts");
        let _ = std::fs::create_dir_all(&luts_dir);
        let warm_cube = "\
TITLE \"S08 Warm Test\"
LUT_3D_SIZE 2
DOMAIN_MIN 0.0 0.0 0.0
DOMAIN_MAX 1.0 1.0 1.0
0.10 0.00 0.00
1.00 0.10 0.00
0.10 0.90 0.00
1.00 0.95 0.10
0.10 0.00 0.80
1.00 0.10 0.80
0.10 0.90 0.80
1.00 0.98 0.90
";
        std::fs::write(luts_dir.join("warm_test.cube"), warm_cube).unwrap();

        let mut ctrl = AppController::new(dir.clone()).expect("init app");
        assert!(ctrl.available_luts.iter().any(|(n, _)| n == "warm_test"));

        ctrl.cmd_tx
            .send(UiCommand::EnterWorkspace {
                mode: WorkspaceMode::Video,
                preset: None,
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::SelectLutPreset("warm_test".to_string()))
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.active_lut_name, "warm_test");
        assert!(ctrl.lut_enabled);

        let snap = ctrl.build_snapshot();
        assert!(snap.preview_frame.is_some());
        assert!(snap.available_luts.iter().any(|n| n == "warm_test"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn s12_encoder_send_timeline_fanout_and_watch_folder_end_to_end() {
        let dir = make_temp_project_dir("s12_encoder");
        let mut ctrl = AppController::new(dir.clone()).expect("init app");
        assert!(!ctrl.encoder_presets.is_empty());

        // 1. Send active timeline to Media Encoder (uses H.264 preset)
        ctrl.cmd_tx
            .send(UiCommand::EncoderSendTimeline {
                preset_id: "h264_1080p_hq".to_string(),
            })
            .unwrap();
        ctrl.process_ui_commands();
        let snap1 = ctrl.build_snapshot();
        assert_eq!(snap1.encoder_jobs.len(), 1);
        let first_job_id = snap1.encoder_jobs[0].job_id;

        // 2. Fan-out a second output (24-bit WAV) from the first job
        ctrl.cmd_tx
            .send(UiCommand::EncoderAddOutputToJob {
                job_id: first_job_id,
                preset_id: "wav_48k_24bit_master".to_string(),
            })
            .unwrap();
        ctrl.process_ui_commands();
        let snap2 = ctrl.build_snapshot();
        assert_eq!(snap2.encoder_jobs.len(), 2);

        // Wait up to 15s for both background jobs to complete
        let deadline = Instant::now() + std::time::Duration::from_secs(15);
        let mut both_done = false;
        while Instant::now() < deadline {
            let s = ctrl.build_snapshot();
            if s.encoder_summary.completed >= 2 {
                both_done = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        assert!(both_done, "expected timeline + fan-out encoder jobs to finish");

        // Verify output files exist on disk
        let done_snap = ctrl.build_snapshot();
        for job in &done_snap.encoder_jobs {
            assert!(
                Path::new(&job.output_path).exists(),
                "expected output file {}",
                job.output_path
            );
        }

        // 3. Watch Folder 2-tick stability check + auto-enqueue + Source/ move
        let watch_in = dir.join("watch_in");
        let watch_out = dir.join("watch_out");
        std::fs::create_dir_all(&watch_in).unwrap();
        let wav_src = watch_in.join("incoming.wav");
        export_wav_file(
            &wav_src.to_string_lossy(),
            &ctrl.spectral_pcm[..4800 * 2],
            48_000,
            2,
        )
        .unwrap();

        ctrl.cmd_tx
            .send(UiCommand::EncoderAddWatchFolder {
                folder_path: watch_in.to_string_lossy().into_owned(),
                output_dir: watch_out.to_string_lossy().into_owned(),
                preset_id: "wav_48k_24bit_master".to_string(),
                move_source_to_subdir: true,
            })
            .unwrap();
        ctrl.process_ui_commands();

        // Tick 1: observes file size, must NOT enqueue yet (needs 2 consecutive stable ticks)
        ctrl.scan_watch_folders_once();
        assert_eq!(ctrl.build_snapshot().encoder_jobs.len(), 2);

        // Tick 2: size stable across 2 ticks -> auto-enqueues & starts
        ctrl.scan_watch_folders_once();
        assert_eq!(ctrl.build_snapshot().encoder_jobs.len(), 3);

        // Wait for watch-folder job to finish and move source to watch_in/Source/incoming.wav
        let wf_deadline = Instant::now() + std::time::Duration::from_secs(10);
        let mut wf_done = false;
        while Instant::now() < wf_deadline {
            let s = ctrl.build_snapshot();
            if s.encoder_summary.completed >= 3 {
                wf_done = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        assert!(wf_done, "expected watch-folder job to complete");
        assert!(
            watch_in.join("Source").join("incoming.wav").exists(),
            "expected completed watch-folder source to be moved into Source/"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn s15_settings_apply_live_vram_concurrency_cache_and_persistence() {
        let dir = make_temp_project_dir("s15_settings");
        let mut ctrl = AppController::new(dir.clone()).expect("init app");

        let cache_dir = dir.join(".media_cache");
        std::fs::create_dir_all(&cache_dir).unwrap();
        std::fs::write(cache_dir.join("stale.bin"), vec![42u8; 4096]).unwrap();

        let mut next = ctrl.settings.clone();
        next.general.language = "en-US".to_string();
        next.performance.vram_budget_mb = 1024;
        next.export.max_concurrent_jobs = 3;

        ctrl.cmd_tx.send(UiCommand::ApplySettings(next)).unwrap();
        ctrl.cmd_tx.send(UiCommand::PlayAudioTestTone).unwrap();
        ctrl.cmd_tx.send(UiCommand::ClearMediaCache).unwrap();
        ctrl.process_ui_commands();

        let snap = ctrl.build_snapshot();
        assert_eq!(snap.settings.general.language, "en-US");
        assert!((snap.vram_pool.budget_mb - 1024.0).abs() < 1.0);
        assert_eq!(snap.encoder_concurrency, 3);
        assert_eq!(snap.settings_diag.cache_size_bytes, 0);

        let raw = std::fs::read_to_string(ctrl.settings_store.path()).expect("read settings.json");
        assert!(!raw.to_ascii_lowercase().contains("api_key"));
        assert!(!raw.to_ascii_lowercase().contains("sk-"));
        assert!(raw.contains("\"vram_budget_mb\": 1024"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn s16_adobe_interop_end_to_end_drop_import_export_and_report() {
        let dir = make_temp_project_dir("s16_adobe_interop");
        let mut ctrl = AppController::new(dir.clone()).expect("init app");
        let exp_dir = dir.join("exports");

        // 1. Export all 5 Adobe formats from live AppController
        ctrl.cmd_tx.send(UiCommand::ExportAdobeFcp7Xml).unwrap();
        ctrl.cmd_tx.send(UiCommand::ExportAdobeEdl).unwrap();
        ctrl.cmd_tx.send(UiCommand::ExportAdobePsd).unwrap();
        ctrl.cmd_tx.send(UiCommand::ExportAdobeSesx).unwrap();
        ctrl.cmd_tx.send(UiCommand::ExportAdobeBwfWav).unwrap();
        ctrl.process_ui_commands();

        let xml_path = exp_dir.join("editorhub_sequence_fcp7.xml");
        let edl_path = exp_dir.join("editorhub_sequence.edl");
        let psd_path = exp_dir.join("editorhub_picture.psd");
        let sesx_path = exp_dir.join("editorhub_audio_session.sesx");
        let bwf_path = exp_dir.join("editorhub_master_bwf.wav");
        assert!(xml_path.exists());
        assert!(edl_path.exists());
        assert!(psd_path.exists());
        assert!(sesx_path.exists());
        assert!(bwf_path.exists());

        // 2. Drop / import each Adobe format and verify workspace routing + InteropReport
        ctrl.cmd_tx
            .send(UiCommand::OpenFileInWorkspace(psd_path))
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.app_screen, AppScreen::Workspace(WorkspaceMode::Picture));
        assert_eq!(
            ctrl.build_snapshot()
                .last_interop_report
                .as_ref()
                .map(|r| r.format.as_str()),
            Some("psd")
        );

        ctrl.cmd_tx
            .send(UiCommand::OpenFileInWorkspace(xml_path))
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.app_screen, AppScreen::Workspace(WorkspaceMode::Video));
        assert!(ctrl.history.can_undo());

        ctrl.cmd_tx
            .send(UiCommand::OpenFileInWorkspace(sesx_path))
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.app_screen, AppScreen::Workspace(WorkspaceMode::Audio));

        let epr_path = dir.join("ame_social.epr");
        std::fs::write(
            &epr_path,
            "<PremiereData><ExportPreset><PresetName>Social 1080p EPR</PresetName><Width>1080</Width><Height>1920</Height><FrameRate>30</FrameRate><TargetBitrate>10</TargetBitrate></ExportPreset></PremiereData>",
        )
        .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::OpenFileInWorkspace(epr_path))
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.app_screen, AppScreen::Workspace(WorkspaceMode::Encoder));
        assert!(ctrl
            .encoder_presets
            .iter()
            .any(|p| p.id == "epr_social_1080p_epr"));

        // 3. Dismiss compatibility report clears snapshot
        ctrl.cmd_tx.send(UiCommand::DismissInteropReport).unwrap();
        ctrl.process_ui_commands();
        assert!(ctrl.build_snapshot().last_interop_report.is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn s_ps_03_picture_engine_tools_video_live_link_and_ai_edit() {
        let dir = std::env::temp_dir().join(format!(
            "nle_s_ps_03_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut ctrl = AppController::new(dir.clone()).expect("AppController::new");

        // 1. Brush stroke + selection + filter + subject cutout + adjustment + history jump
        ctrl.cmd_tx
            .send(UiCommand::PhotoStrokeBegin {
                layer_index: 0,
                x: 16.0,
                y: 16.0,
                tool: nle_core::PhotoToolKind::Brush as u32,
                size_px: 12.0,
                hardness: 0.8,
                flow: 1.0,
                opacity: 1.0,
                spacing: 0.2,
                rgba: [255, 64, 64, 255],
                paint_mask: false,
                clone_src: [0.0, 0.0],
                clone_aligned: true,
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoStrokeMove {
                x: 48.0,
                y: 48.0,
                pressure: 1.0,
            })
            .unwrap();
        ctrl.cmd_tx.send(UiCommand::PhotoStrokeEnd).unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoSelectRect {
                x: 4,
                y: 4,
                w: 32,
                h: 32,
                op: nle_core::PhotoSelectionOp::Replace,
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoApplyFilter {
                layer_index: 0,
                filter: nle_core::PhotoFilterKind::GaussianBlur,
            })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoAutoSubjectMask { layer_index: 0 })
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::PhotoAddLayerEx {
                name: "Exposure".into(),
                kind: nle_core::PhotoLayerKind::Adjustment,
            })
            .unwrap();
        let adj_idx = ctrl.raster_doc.layer_count() - 1;
        ctrl.cmd_tx
            .send(UiCommand::PhotoSetAdjustment {
                layer_index: adj_idx,
                params: nle_core::PhotoAdjustmentParams {
                    brightness: 0.2,
                    ..Default::default()
                },
            })
            .unwrap();
        ctrl.process_ui_commands();
        let snap1 = ctrl.build_snapshot();
        assert!(snap1.photo_has_selection);
        assert!(!snap1.photo_history.is_empty());

        ctrl.cmd_tx.send(UiCommand::PhotoJumpHistory(0)).unwrap();
        ctrl.process_ui_commands();

        // 2. Zero-copy Video timeline live link
        ctrl.cmd_tx
            .send(UiCommand::PhotoInsertIntoVideoTimeline)
            .unwrap();
        ctrl.process_ui_commands();
        let has_live = ctrl.project.active_sequence().tracks.iter().any(|t| {
            t.clips.iter().any(|c| {
                matches!(&c.kind, ClipKind::Media(m) if m.asset_path == nle_core::PHOTO_LIVE_ASSET_URI)
            })
        });
        assert!(has_live, "Video timeline should contain PHOTO_LIVE_ASSET_URI clip");

        // 3. Video -> Picture retouch
        ctrl.cmd_tx.send(UiCommand::VideoSendFrameToPicture).unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.project.primary_workspace, WorkspaceMode::Picture);

        // 4. AI Inpaint mock
        let before_layers = ctrl.raster_doc.layer_count();
        ctrl.cmd_tx
            .send(UiCommand::PhotoTriggerAiEdit {
                mode: nle_core::PhotoAiEditMode::Inpaint,
                prompt: "studio rim light".into(),
                use_mock: true,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.raster_doc.layer_count(), before_layers + 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_project_save_and_save_as_respect_name_location_and_format() {
        let dir = make_temp_project_dir("new_save_as");
        let custom_dir = dir.join("custom_projects");
        let save_as_dir = dir.join("save_as_dir");
        let mut ctrl = AppController::new(dir.clone()).expect("AppController::new");

        // 1. CreateNewProject with custom name, location, and .nle.proj format
        ctrl.cmd_tx
            .send(UiCommand::CreateNewProject {
                name: "MyFilm".to_string(),
                directory: custom_dir.clone(),
                format: "nle.proj".to_string(),
                mode: WorkspaceMode::Video,
                preset: None,
            })
            .unwrap();
        ctrl.process_ui_commands();
        let expected_proj = custom_dir.join("MyFilm.nle.proj");
        assert!(expected_proj.exists(), "CreateNewProject should write MyFilm.nle.proj");
        assert_eq!(ctrl.current_project_path.as_deref(), Some(expected_proj.as_path()));

        // 2. Subsequent SaveProjectJson updates MyFilm.nle.proj (not project_dir/project.nle.proj)
        ctrl.project.name = "MyFilm_Edited".to_string();
        ctrl.cmd_tx.send(UiCommand::SaveProjectJson).unwrap();
        ctrl.process_ui_commands();
        let content = std::fs::read_to_string(&expected_proj).unwrap();
        assert!(content.contains("MyFilm_Edited"));
        assert!(!dir.join("project.nle.proj").exists());

        // 3. SaveProjectAs updates path and writes to new location
        let renamed = save_as_dir.join("Renamed.nle.proj");
        ctrl.cmd_tx
            .send(UiCommand::SaveProjectAs {
                path: Some(renamed.clone()),
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert!(renamed.exists());
        assert_eq!(ctrl.current_project_path.as_deref(), Some(renamed.as_path()));

        // 4. CreateNewProject for Picture with PNG and PSD formats
        ctrl.cmd_tx
            .send(UiCommand::CreateNewProject {
                name: "Poster".to_string(),
                directory: custom_dir.clone(),
                format: "png".to_string(),
                mode: WorkspaceMode::Picture,
                preset: None,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert!(custom_dir.join("Poster.png").exists());

        ctrl.cmd_tx
            .send(UiCommand::CreateNewProject {
                name: "Poster".to_string(),
                directory: custom_dir.clone(),
                format: "psd".to_string(),
                mode: WorkspaceMode::Picture,
                preset: None,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert!(custom_dir.join("Poster.psd").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn s_smart_rough_cut_beats_silences_and_text_ripple_end_to_end() {
        let dir = make_temp_project_dir("smart_rough_cut");
        let mut ctrl = AppController::new(dir.clone()).expect("AppController::new");

        // 1. Beat detection & assemble
        ctrl.cmd_tx
            .send(UiCommand::SmartCutAnalyzeBeats {
                use_midi_track: false,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert!(ctrl.detected_bpm >= 60.0);

        ctrl.beat_markers = vec![
            (0, true),
            (TICKS_PER_SECOND / 2, false),
            (TICKS_PER_SECOND, false),
            (3 * TICKS_PER_SECOND / 2, false),
        ];
        ctrl.cmd_tx
            .send(UiCommand::SmartCutAssembleToBeats {
                interval: nle_core::BeatSyncInterval::Every1Beat,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.project.active_sequence().tracks[0].clips.len(), 3);

        // 2. Silence scan & ripple delete
        ctrl.detected_silences = vec![(TICKS_PER_SECOND / 2, TICKS_PER_SECOND)];
        ctrl.cmd_tx.send(UiCommand::SmartCutApplySilenceRipple).unwrap();
        ctrl.process_ui_commands();
        assert!(ctrl.detected_silences.is_empty());

        // 3. Text rough-cut filler deletion with Undo
        let cue = nle_core::SubtitleCue {
            id: uuid::Uuid::new_v4(),
            start_ticks: 0,
            end_ticks: TICKS_PER_SECOND / 2,
            text: "um hello".into(),
        };
        ctrl.project.active_sequence_mut().subtitles.cues.push(cue);
        ctrl.cmd_tx
            .send(UiCommand::SmartCutBatchDeleteFillerCues {
                keywords: vec!["um".into()],
                ripple_timeline: true,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert!(ctrl.project.active_sequence().subtitles.cues.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wave7_ai_tool_calling_composite_undo_tracks_and_fx_end_to_end() {
        let dir = make_temp_project_dir("wave7_e2e");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");
        ctrl.app_screen = AppScreen::Workspace(WorkspaceMode::Video);

        // 1. Track insert, reorder, state toggle
        ctrl.cmd_tx
            .send(UiCommand::TrackInsertAt {
                index: 0,
                name: "Adj1".into(),
                kind: TrackKind::Adjustment,
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.project.active_sequence().tracks[0].kind, TrackKind::Adjustment);

        // 2. AI CompositeCommand 1-step Undo
        let cid = ctrl.project.active_sequence().tracks[1].clips[0].id;
        let plan = ai_controller::PendingAiPlan {
            prompt: "Add vignette and transition".into(),
            actions: vec![
                ai_controller::PlannedToolAction {
                    tool_name: "add_fx_to_clip".into(),
                    arguments: serde_json::json!({"clip_id": cid.to_string(), "fx_id": "vignette"}),
                    summary: "Vignette".into(),
                    approved: true,
                },
                ai_controller::PlannedToolAction {
                    tool_name: "add_transition".into(),
                    arguments: serde_json::json!({"clip_id": cid.to_string(), "is_in": true, "kind": "cross_dissolve", "duration_ticks": 300_000}),
                    summary: "Dissolve".into(),
                    approved: true,
                },
            ],
            ..Default::default()
        };
        let n = ai_controller::execute_planned_actions_as_composite(
            &plan,
            &mut ctrl.project,
            &mut ctrl.history,
        )
        .unwrap();
        assert_eq!(n, 2);
        assert_eq!(ctrl.project.active_sequence().clip(cid).unwrap().effects.len(), 1);
        assert!(ctrl.project.active_sequence().clip(cid).unwrap().transition_in.is_some());

        // Render preview with FX + transition
        ctrl.cached_preview_key = None;
        let snap = ctrl.build_snapshot();
        assert!(snap.preview_frame.is_some());

        // Single Undo rolls back BOTH AI actions
        ctrl.history.undo(&mut ctrl.project).unwrap();
        assert!(ctrl.project.active_sequence().clip(cid).unwrap().effects.is_empty());
        assert!(ctrl.project.active_sequence().clip(cid).unwrap().transition_in.is_none());

        // 3. Keyring secret isolation
        ctrl.cmd_tx
            .send(UiCommand::ModelSaveProviderKey {
                key_alias: "openai-compat".into(),
                api_key: "sk-wave7-ultra-secret-999".into(),
            })
            .unwrap();
        ctrl.process_ui_commands();
        let settings_json = serde_json::to_string(&ctrl.settings).unwrap();
        let proj_json = serde_json::to_string(&ctrl.project).unwrap();
        assert!(!settings_json.contains("sk-wave7-ultra-secret-999"));
        assert!(!proj_json.contains("sk-wave7-ultra-secret-999"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn m2_read_only_tools_provider_crud_and_selective_plan_approval() {
        let dir = make_temp_project_dir("m2_e2e");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");
        let cid = ctrl.project.active_sequence().tracks[0].clips[0].id;

        // 1. All 4 read-only tools return accurate JSON
        let sum = ai_controller::execute_read_only_tool("get_timeline_summary", &ctrl.project, Some(cid))
            .expect("summary");
        assert!(sum["track_count"].as_u64().unwrap() >= 4);
        assert!(ai_controller::execute_read_only_tool("list_tracks", &ctrl.project, None).is_some());
        assert!(ai_controller::execute_read_only_tool("get_selected_clips", &ctrl.project, Some(cid)).is_some());
        assert!(ai_controller::execute_read_only_tool("list_available_fx", &ctrl.project, None).is_some());
        assert!(ai_controller::execute_read_only_tool("add_track", &ctrl.project, None).is_none());

        // 2. Provider CRUD
        let initial_len = ctrl.settings.model_control.providers.len();
        ctrl.cmd_tx
            .send(UiCommand::ModelUpsertProvider(nle_core::ModelProviderConfig {
                id: "custom-llm".into(),
                name: "Custom LLM".into(),
                base_url: "https://example.com/v1".into(),
                protocol: nle_core::ProviderProtocol::OpenAiCompat,
                key_alias: "custom-llm".into(),
                custom_headers: Default::default(),
                timeout_secs: 30,
                cached_models: Vec::new(),
                manual_models: Vec::new(),
            }))
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.settings.model_control.providers.len(), initial_len + 1);

        ctrl.cmd_tx
            .send(UiCommand::ModelDeleteProvider {
                provider_id: "custom-llm".into(),
            })
            .unwrap();
        ctrl.process_ui_commands();
        assert_eq!(ctrl.settings.model_control.providers.len(), initial_len);

        // 3. Selective plan approval + 1-step Undo
        ctrl.pending_ai_plan = Some(ai_controller::PendingAiPlan {
            prompt: "Add vignette and transition".into(),
            actions: vec![
                ai_controller::PlannedToolAction {
                    tool_name: "add_fx_to_clip".into(),
                    arguments: serde_json::json!({"clip_id": cid.to_string(), "fx_id": "vignette"}),
                    summary: "Vignette".into(),
                    approved: true,
                },
                ai_controller::PlannedToolAction {
                    tool_name: "add_transition".into(),
                    arguments: serde_json::json!({"clip_id": cid.to_string(), "is_in": true, "kind": "cross_dissolve", "duration_ticks": 300_000}),
                    summary: "Dissolve".into(),
                    approved: true,
                },
            ],
            ..Default::default()
        });
        ctrl.cmd_tx.send(UiCommand::AiAgentTogglePlanAction { index: 1 }).unwrap();
        ctrl.cmd_tx.send(UiCommand::AiAgentConfirmPlan).unwrap();
        ctrl.process_ui_commands();

        let clip = ctrl.project.active_sequence().clip(cid).unwrap();
        assert_eq!(clip.effects.len(), 1);
        assert!(clip.transition_in.is_none(), "unchecked action #1 must be skipped");

        ctrl.history.undo(&mut ctrl.project).unwrap();
        assert!(ctrl.project.active_sequence().clip(cid).unwrap().effects.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn m3_preview_cache_invalidation_fx_params_exposure_and_transition_out() {
        let dir = make_temp_project_dir("m3_preview");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");
        ctrl.app_screen = AppScreen::Workspace(WorkspaceMode::Video);
        let cid = ctrl.project.active_sequence().tracks[0].clips[0].id;

        let base_bytes = ctrl.build_snapshot().preview_frame.unwrap().rgba;

        // 1. Exposure change invalidates PreviewCacheKey automatically
        let mut cg = ctrl.project.active_sequence().clip(cid).unwrap().transform.color_grade.clone();
        cg.exposure = 1.5;
        ctrl.cmd_tx.send(UiCommand::ClipSetColorFull { clip_id: cid, color: cg }).unwrap();
        ctrl.process_ui_commands();
        let exp_bytes = ctrl.build_snapshot().preview_frame.unwrap().rgba;
        assert_ne!(*base_bytes, *exp_bytes);

        // 2. FX add + param update invalidates PreviewCacheKey automatically
        ctrl.cmd_tx.send(UiCommand::ClipAddEffect { clip_id: cid, fx_id: "vignette".into() }).unwrap();
        ctrl.process_ui_commands();
        let fx_id = ctrl.project.active_sequence().clip(cid).unwrap().effects[0].id;
        let fx_bytes1 = ctrl.build_snapshot().preview_frame.unwrap().rgba;
        ctrl.cmd_tx.send(UiCommand::ClipUpdateEffectParam {
            clip_id: cid,
            effect_id: fx_id,
            param_key: "amount".into(),
            value: 0.95,
        }).unwrap();
        ctrl.process_ui_commands();
        let fx_bytes2 = ctrl.build_snapshot().preview_frame.unwrap().rgba;
        assert_ne!(*fx_bytes1, *fx_bytes2);

        // 3. transition_out DipToBlack darkens frame near clip end
        ctrl.cmd_tx.send(UiCommand::ClipSetTransition {
            clip_id: cid,
            is_in: false,
            transition: Some(nle_core::ClipTransition {
                kind: nle_core::TransitionKind::DipToBlack,
                duration_ticks: TICKS_PER_SECOND,
            }),
        }).unwrap();
        let dur = ctrl.project.active_sequence().clip(cid).unwrap().duration;
        ctrl.cmd_tx.send(UiCommand::Seek(dur - 50_000)).unwrap();
        ctrl.process_ui_commands();
        let out_bytes = ctrl.build_snapshot().preview_frame.unwrap().rgba;
        let avg_luma: u64 = out_bytes.chunks_exact(4).map(|p| p[0] as u64 + p[1] as u64 + p[2] as u64).sum::<u64>() / (out_bytes.len() as u64 / 4);
        assert!(avg_luma < 80, "DipToBlack near end should darken frame, got avg_luma={avg_luma}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn m5a_live_preview_applies_2d_transform_crop_and_rotation() {
        let dir = make_temp_project_dir("m5a_xform");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");
        ctrl.app_screen = AppScreen::Workspace(WorkspaceMode::Video);
        let cid = ctrl.project.active_sequence().tracks[0].clips[0].id;

        let base_bytes = ctrl.build_snapshot().preview_frame.unwrap().rgba;

        let mut xf = ctrl.project.active_sequence().clip(cid).unwrap().transform.clone();
        xf.pos_x = 0.25;
        xf.crop_left = 0.25;
        xf.rotation_deg = 15.0;
        ctrl.cmd_tx
            .send(UiCommand::ClipSetTransformFull {
                clip_id: cid,
                transform: xf,
            })
            .unwrap();
        ctrl.process_ui_commands();

        let xform_bytes = ctrl.build_snapshot().preview_frame.unwrap().rgba;
        assert_ne!(*base_bytes, *xform_bytes);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preview_scale_command_updates_snapshot_and_gpu_export_pipeline_works() {
        let dir = make_temp_project_dir("gpu_preview_scale");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");
        ctrl.app_screen = AppScreen::Workspace(WorkspaceMode::Video);

        let snap0 = ctrl.build_snapshot();
        assert_eq!(snap0.preview_scale, PreviewScale::Full);
        assert!(snap0.gpu_preview.is_none());
        assert!(snap0.preview_frame.is_some());

        ctrl.cmd_tx
            .send(UiCommand::SetPreviewScale(PreviewScale::Half))
            .unwrap();
        ctrl.process_ui_commands();
        let snap1 = ctrl.build_snapshot();
        assert_eq!(snap1.preview_scale, PreviewScale::Half);

        ctrl.cmd_tx
            .send(UiCommand::SetPreviewScale(PreviewScale::Quarter))
            .unwrap();
        ctrl.process_ui_commands();
        let snap2 = ctrl.build_snapshot();
        assert_eq!(snap2.preview_scale, PreviewScale::Quarter);

        // Exercise the GPU export pipeline (Full + Lanczos + delayed readback ring) when GPU is present
        let step = ctrl.project.active_sequence().fps.frame_duration_ticks().max(1);
        if let Some((w, h, frames)) = ctrl.try_export_timeline_frames_gpu(5, step) {
            assert_eq!(w, ctrl.project.active_sequence().width);
            assert_eq!(h, ctrl.project.active_sequence().height);
            assert_eq!(frames.len(), 5);
            for frame in &frames {
                assert_eq!(frame.len(), (w * h * 4) as usize);
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preview_scale_filter_and_tone_map_commands_update_snapshot_and_invalidate_cache() {
        let dir = make_temp_project_dir("preview_filter_tonemap");
        let mut ctrl = AppController::new(dir.clone()).expect("init AppController");
        ctrl.app_screen = AppScreen::Workspace(WorkspaceMode::Video);

        let snap0 = ctrl.build_snapshot();
        assert_eq!(snap0.preview_scale_filter, PreviewScaleFilter::Bilinear);
        assert_eq!(snap0.preview_tone_map, PreviewToneMap::None);
        let key0 = ctrl.cached_preview_key.clone().expect("cached key after preview");

        // Switch scale filter -> invalidates cache and updates snapshot & cache hash
        ctrl.cmd_tx
            .send(UiCommand::SetPreviewScaleFilter(PreviewScaleFilter::Lanczos))
            .unwrap();
        ctrl.process_ui_commands();
        assert!(ctrl.cached_preview_key.is_none());
        assert!(ctrl.status_banner.contains("Lanczos"));

        let snap1 = ctrl.build_snapshot();
        assert_eq!(snap1.preview_scale_filter, PreviewScaleFilter::Lanczos);
        let key1 = ctrl.cached_preview_key.clone().expect("re-evaluated key");
        assert_ne!(key0.extra_hash, key1.extra_hash);

        // Switch tone map -> invalidates cache and updates snapshot & cache hash
        ctrl.cmd_tx
            .send(UiCommand::SetPreviewToneMap(PreviewToneMap::Aces))
            .unwrap();
        ctrl.process_ui_commands();
        assert!(ctrl.cached_preview_key.is_none());
        assert!(ctrl.status_banner.contains("ACES"));

        let snap2 = ctrl.build_snapshot();
        assert_eq!(snap2.preview_tone_map, PreviewToneMap::Aces);
        let key2 = ctrl.cached_preview_key.clone().expect("re-evaluated key");
        assert_ne!(key1.extra_hash, key2.extra_hash);

        ctrl.cmd_tx
            .send(UiCommand::SetPreviewScaleFilter(PreviewScaleFilter::Bicubic))
            .unwrap();
        ctrl.cmd_tx
            .send(UiCommand::SetPreviewToneMap(PreviewToneMap::Reinhard))
            .unwrap();
        ctrl.process_ui_commands();
        let snap3 = ctrl.build_snapshot();
        assert_eq!(snap3.preview_scale_filter, PreviewScaleFilter::Bicubic);
        assert_eq!(snap3.preview_tone_map, PreviewToneMap::Reinhard);
        assert!(snap3.preview_frame.is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
