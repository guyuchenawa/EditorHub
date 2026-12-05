//! Application entry point, thread orchestration, and bridge between
//! the `eframe` (`wgpu`) UI loop, C++20 `nle-engine` FFI layer, and `tokio` async runtime.

#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use crossbeam_channel::{unbounded, Receiver};
use eframe::egui;
use nle_core::{
    ticks_from_seconds, AddClipCommand, AddVst3SlotCommand, AiGenerationMetadata, AiGenerationMode,
    BlendMode, Clip, ClipId, ClipKind, ColorGradeParams, CoreError, DeleteClipCommand, EditCommand,
    InterpolationMode, Keyframe, MarkPlaceholderFailedCommand, MoveClipCommand, Project,
    ProxyMediaState, ProxyResolution, ReplaceSubtitlesCommand, RippleTrimCommand, RollEditCommand,
    SetBezierMaskCommand, SetHslSecondaryCommand, SetProxyMediaCommand, SetSmartMatteCommand,
    SetTrackAudioMixerCommand, SlideEditCommand, SlipEditCommand, SplitClipCommand,
    SwapPlaceholderToMediaCommand, TimeTicks, UndoStack, Vst3PluginSlot, TICKS_PER_SECOND,
};
use nle_engine_ffi::{
    apply_hsl_secondary_rgba8, apply_mask_rgba8, compute_peaks, has_onnxruntime, has_whisper,
    rasterize_bezier_mask, smart_matte_rgba8, track_patch_rgba8, transcribe_pcm_subtitles,
    vst3_scan_directory, AudioEngine, DspChainParams, EngineConfig, EngineError, Lut3D, NleEngine,
    Vst3PluginDescriptor,
};
use nle_plugin::{
    encode_rgba8_to_base64_png, load_manifests_from_dir, load_script_effects_from_dir, AiJobEvent,
    AiJobRequest, AiJobRunner, CredentialStore, InMemoryCredentialStore, ModelDownloadEvent,
    ModelManager, OsKeyringStore, ParameterField, ParameterType, PluginManifest,
    ScriptEffectManifest,
};
use nle_render::{
    build_render_plan_with_project, EvaluatedTransform, GpuTexturePool, RenderLayerSource,
    TextureDescriptor, TextureFormat,
};
use nle_ui::{
    AiFrameSlot, AudioMeterView, ModelEntryView, NleWorkspaceUi, ParamFieldView, ParamKindView,
    PluginSummaryView, PreviewFrame, ScriptEffectView, UiCommand, UiSnapshot, VramPoolView,
    Vst3EntryView,
};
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
}

impl PreviewCacheKey {
    fn from_parts(
        asset_path: String,
        source_pts: TimeTicks,
        lut_enabled: bool,
        lut_intensity: f32,
        adj_intensity: f32,
        transform: &EvaluatedTransform,
    ) -> Self {
        let g = &transform.color_grade;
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
                self.prev_color_grade = Some(clip.transform.color_grade);
                clip.transform.color_grade = self.color_grade;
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

struct AppController {
    project: Project,
    history: UndoStack,
    engine: NleEngine,
    audio: AudioEngine,
    cinema_lut: Lut3D,
    lut_enabled: bool,
    lut_intensity: f32,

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
    audio_waveform_peaks: Vec<f32>,
    texture_pool: GpuTexturePool,
    model_manager: ModelManager,
    model_events_tx: mpsc::UnboundedSender<ModelDownloadEvent>,
    model_events_rx: mpsc::UnboundedReceiver<ModelDownloadEvent>,
    model_download_progress: HashMap<String, f32>,
    vst3_plugins: Vec<Vst3PluginDescriptor>,
    script_effects: Vec<ScriptEffectManifest>,
    active_script_effect: Option<String>,
    script_effect_mix: f32,
    status_banner: String,
    project_dir: PathBuf,

    // UI bridge
    ui: NleWorkspaceUi,
    #[cfg_attr(not(test), allow(dead_code))]
    cmd_tx: crossbeam_channel::Sender<UiCommand>,
    cmd_rx: Receiver<UiCommand>,
}

impl Drop for AppController {
    fn drop(&mut self) {
        self.audio.stop_device();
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

        Ok(Self {
            project,
            history,
            engine,
            audio,
            cinema_lut,
            lut_enabled: false,
            lut_intensity: 0.75,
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
            audio_waveform_peaks,
            texture_pool: GpuTexturePool::new(512 * 1024 * 1024),
            model_manager,
            model_events_tx,
            model_events_rx,
            model_download_progress: HashMap::new(),
            vst3_plugins,
            script_effects,
            active_script_effect: None,
            script_effect_mix: 0.75,
            status_banner: format!("Ready • C++20 Engine + {audio_status} + Rust AI Plugin Host"),
            project_dir,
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
                    if self.is_playing {
                        let sample_pos =
                            (nle_core::seconds_from_ticks(self.project.active_sequence().playhead)
                                * 48_000.0) as u64;
                        self.audio.reset_clock(sample_pos);
                    }
                }
                UiCommand::Seek(pts) => {
                    let clamped = pts.max(0);
                    self.project.active_sequence_mut().playhead = clamped;
                    let sample_pos = (nle_core::seconds_from_ticks(clamped) * 48_000.0) as u64;
                    self.audio.reset_clock(sample_pos);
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
                UiCommand::SaveProjectJson => {
                    let path = self.project_dir.join("project.nle.proj");
                    match self.project.to_json_pretty() {
                        Ok(json) => {
                            if let Err(e) = std::fs::write(&path, json) {
                                self.status_banner = format!("Save failed: {e}");
                            } else {
                                self.status_banner = format!("Saved {}", path.display());
                            }
                        }
                        Err(e) => self.status_banner = format!("Serialize failed: {e}"),
                    }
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
            }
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
        if !self.is_playing {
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
        let end_pts = self.project.active_sequence().duration_ticks();
        if next_pts >= end_pts {
            self.project.active_sequence_mut().playhead = 0;
            self.audio.reset_clock(0);
        } else {
            self.project.active_sequence_mut().playhead = next_pts;
        }
    }

    fn evaluate_preview_frame(&mut self) -> Option<(f32, String, bool)> {
        let seq = self.project.active_sequence();
        let pts = seq.playhead;
        let Ok(plan) = build_render_plan_with_project(&self.project, seq.id, pts) else {
            self.cached_preview = None;
            self.cached_preview_key = None;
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
                            inner_xform.color_grade = layer.evaluated_transform.color_grade;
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
            let key = PreviewCacheKey::from_parts(
                asset_path.clone(),
                source_pts,
                self.lut_enabled,
                self.lut_intensity,
                adj_lut_intensity,
                &eval_xform,
            );

            if self.cached_preview_key.as_ref() != Some(&key) {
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

                if let Ok(frame) = self.engine.decode_frame_rgba8(&decode_uri, source_pts) {
                    // Track 4K/8K VRAM texture pool reuse across frames
                    let tex_id = self.texture_pool.acquire(TextureDescriptor {
                        width: frame.width(),
                        height: frame.height(),
                        format: TextureFormat::Rgba8Unorm,
                    });
                    let mut rgba = frame.as_rgba_slice().to_vec();
                    apply_evaluated_transform_rgba8(&mut rgba, &eval_xform);

                    // Phase 3: C++20 HSL Secondary grading
                    if eval_xform.hsl_secondary.enabled {
                        let _ = apply_hsl_secondary_rgba8(
                            &eval_xform.hsl_secondary,
                            &mut rgba,
                            frame.width(),
                            frame.height(),
                        );
                    }

                    // Phase 3: C++20 Bezier Mask rasterization & compositing
                    if eval_xform.bezier_mask_enabled {
                        if let Some(clip) = self.project.active_sequence().clip(clip_id) {
                            let local_pts = (pts - clip.timeline_start).max(0);
                            let verts = clip.transform.bezier_mask.evaluated_vertices(local_pts);
                            if let Ok(mask) = rasterize_bezier_mask(
                                &verts,
                                frame.width(),
                                frame.height(),
                                clip.transform.bezier_mask.feather_px,
                                clip.transform.bezier_mask.invert,
                            ) {
                                let _ = apply_mask_rgba8(&mut rgba, &mask, frame.width(), frame.height());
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
                                frame.width(),
                                frame.height(),
                                model_path.as_deref(),
                                &clip.transform.smart_matte,
                            ) {
                                let _ = apply_mask_rgba8(&mut rgba, &mask, frame.width(), frame.height());
                            }
                        }
                    }

                    // Phase 4: Sandboxed Script Effect Runtime
                    if let Some(ref fx_id) = self.active_script_effect {
                        if let Some(fx) = self.script_effects.iter().find(|f| f.id == *fx_id) {
                            let _ = fx.execute_rgba8(
                                &mut rgba,
                                frame.width(),
                                frame.height(),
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
                            frame.width(),
                            frame.height(),
                            effective_lut,
                        );
                    }
                    self.texture_pool.release(tex_id);
                    self.cached_preview = Some(PreviewFrame {
                        width: frame.width(),
                        height: frame.height(),
                        pts_ticks: pts,
                        rgba: Arc::new(rgba),
                    });
                    self.cached_preview_key = Some(key);
                }
            }
        } else {
            self.cached_preview = None;
            self.cached_preview_key = None;
        }

        placeholder_hud
    }

    fn build_snapshot(&mut self) -> UiSnapshot {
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
        let pool_stats = self.texture_pool.stats();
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

        UiSnapshot {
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
            status_banner: self.status_banner.clone(),
            plugins,
            preview_frame: self.cached_preview.clone(),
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
            onnx_enabled: has_onnxruntime(),
            models,
            vst3_plugins,
            script_effects,
            active_script_effect: self.active_script_effect.clone(),
            script_effect_mix: self.script_effect_mix,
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

fn apply_evaluated_transform_rgba8(rgba: &mut [u8], xform: &EvaluatedTransform) {
    let grade = &xform.color_grade;
    let has_grade = *grade != ColorGradeParams::default();
    let has_opacity = (xform.opacity - 1.0).abs() > 1e-4;
    if !has_grade && !has_opacity {
        return;
    }

    for px in rgba.chunks_exact_mut(4) {
        if has_grade {
            let mut r = px[0] as f32 / 255.0;
            let mut g = px[1] as f32 / 255.0;
            let mut b = px[2] as f32 / 255.0;

            r = (r + grade.lift[0]).clamp(0.0, 1.0).powf(1.0 / grade.gamma[0].max(0.1)) * grade.gain[0];
            g = (g + grade.lift[1]).clamp(0.0, 1.0).powf(1.0 / grade.gamma[1].max(0.1)) * grade.gain[1];
            b = (b + grade.lift[2]).clamp(0.0, 1.0).powf(1.0 / grade.gamma[2].max(0.1)) * grade.gain[2];

            let luma = r * 0.2126 + g * 0.7152 + b * 0.0722;
            r = luma + (r - luma) * grade.saturation;
            g = luma + (g - luma) * grade.saturation;
            b = luma + (b - luma) * grade.saturation;

            r += grade.temperature * 0.1;
            b -= grade.temperature * 0.1;

            px[0] = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
            px[1] = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
            px[2] = (b.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        if has_opacity {
            px[3] = ((px[3] as f32) * xform.opacity.clamp(0.0, 1.0)).round() as u8;
        }
    }
}

impl eframe::App for AppController {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_ui_commands();
        self.poll_ai_job_events();
        self.advance_playback_clock();

        let snap = self.build_snapshot();
        self.ui.render(ctx, &snap);

        // Request smooth repaint during active playback or live AI placeholder progress
        let has_pending_ai = self
            .project
            .active_sequence()
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .any(|c| matches!(c.kind, ClipKind::PendingPlaceholder(_)));
        if self.is_playing || has_pending_ai {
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
    if args.iter().any(|a| a == "--headless-smoke") {
        let mut ctrl = AppController::new(resolve_project_dir())?;
        let snap = ctrl.build_snapshot();
        assert!(snap.preview_frame.is_some());
        println!(
            "[PASS] nle-app headless smoke OK (C++20 v{}.{}.{}, plugins={}, preview={}x{})",
            snap.engine_version.0,
            snap.engine_version.1,
            snap.engine_version.2,
            snap.plugins.len(),
            snap.preview_frame.as_ref().unwrap().width,
            snap.preview_frame.as_ref().unwrap().height
        );
        return Ok(());
    }

    let native_options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title("Antigravity NLE — C++20 Engine + AI Plugin Studio")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([1024.0, 680.0]),
        ..Default::default()
    };

    let project_dir = resolve_project_dir();
    eframe::run_native(
        "Antigravity NLE",
        native_options,
        Box::new(move |_cc| Ok(Box::new(AppController::new(project_dir)?))),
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
                color_grade: custom_grade,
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
}
