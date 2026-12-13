//! Non-blocking channel DTOs isolating `nle-ui` from engine crates.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use nle_core::{
    AiGenerationMode, AppSettings, AudioTrackMixerState, BezierMaskData, BlendMode, ClipId,
    ColorGradeParams, EncoderPreset, HslSecondaryParams, MidiNote, MidiNoteId, MidiQuantizeGrid,
    RecentProjectEntry, Sequence, SmartMatteParams, TimeTicks, TrackId, TrimEdge,
    WatchFolderConfig, WorkspaceMode,
};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppScreen {
    #[default]
    Home,
    Workspace(WorkspaceMode),
}

#[derive(Debug, Clone, PartialEq)]
pub enum WorkspacePreset {
    Video {
        width: u32,
        height: u32,
        fps: u32,
        label: String,
    },
    Audio {
        sample_rate: u32,
        bpm: f64,
        focus_midi: bool,
        focus_denoise: bool,
        label: String,
    },
    Picture {
        width: u32,
        height: u32,
        label: String,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LoudnessMetricsView {
    pub momentary_lufs: f32,
    pub short_term_lufs: f32,
    pub integrated_lufs: f32,
    pub true_peak_dbtp: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RasterLayerView {
    pub id: u32,
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
    pub blend_mode: u32,
    pub has_mask: bool,
    pub allocated_tiles: u32,
    pub kind: nle_core::PhotoLayerKind,
    pub fill_opacity: f32,
    pub clip_to_below: bool,
    pub lock_transparent: bool,
    pub lock_position: bool,
    pub lock_all: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GpuInfoView {
    pub adapter_name: String,
    pub backend: String,
    pub vram_used_mb: f32,
    pub vram_total_mb: f32,
    pub is_hardware: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EncoderQueueJobView {
    pub job_id: u64,
    pub source_label: String,
    pub source_kind: String,
    pub preset_id: String,
    pub preset_name: String,
    pub output_path: String,
    pub state_label: String,
    pub is_running: bool,
    pub is_paused: bool,
    pub is_finished: bool,
    pub is_failed: bool,
    pub progress_pct: f32,
    pub fps: f32,
    pub speed_x: f32,
    pub elapsed_sec: f64,
    pub eta_sec: f64,
    pub output_bytes: u64,
    pub is_hardware: bool,
    pub selected_encoder: String,
    pub error_message: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EncoderQueueSummaryView {
    pub total: usize,
    pub active: usize,
    pub completed: usize,
    pub overall_progress_pct: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncoderCodecInfoView {
    pub codec_name: String,
    pub family: String,
    pub is_hardware: bool,
    pub available: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsDiagnosticsView {
    pub config_dir: String,
    pub autosave_dir: String,
    pub cache_size_bytes: u64,
    pub font_status: String,
    pub miniaudio_enabled: bool,
    pub audio_output_devices: Vec<String>,
    pub encoder_codecs: Vec<EncoderCodecInfoView>,
    pub plugin_test_results: BTreeMap<String, (bool, String)>,
    pub bundle_budget_note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiDeviceView {
    pub device_index: u32,
    pub name: String,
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

/// Preview composite resolution scale mirrored to `nle_render::RenderScale`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewScale {
    #[default]
    Full,
    Half,
    Quarter,
}

/// Preview GPU scaling filter mirrored to `nle_render::ScaleFilter`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewScaleFilter {
    #[default]
    Bilinear,
    Bicubic,
    Lanczos,
}

/// Preview GPU tone mapping mode mirrored to `nle_render::ToneMapMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewToneMap {
    #[default]
    None,
    Aces,
    Reinhard,
}

/// Zero-readback GPU preview texture registered directly with `egui_wgpu::Renderer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuPreviewTexture {
    pub texture_id: egui::TextureId,
    pub width: u32,
    pub height: u32,
}

/// Immutable state snapshot pushed from `nle-app` into `nle-ui` each frame.
#[derive(Debug, Clone, Default)]
pub struct VideoScopesSnapshot {
    pub luma_waveform: Vec<u32>,
    pub rgb_parade: Vec<u32>,
    pub vectorscope: Vec<u32>,
    pub histogram: Vec<u32>,
}

#[derive(Debug, Clone)]
pub struct UiSnapshot {
    pub app_screen: AppScreen,
    pub recent_projects: Vec<RecentProjectEntry>,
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
    pub active_lut_name: String,
    pub available_luts: Vec<String>,
    pub status_banner: String,
    pub plugins: Vec<PluginSummaryView>,
    pub preview_frame: Option<PreviewFrame>,
    pub gpu_preview: Option<GpuPreviewTexture>,
    pub preview_scale: PreviewScale,
    pub preview_scale_filter: PreviewScaleFilter,
    pub preview_tone_map: PreviewToneMap,
    pub active_placeholder_overlay: Option<(f32, String, bool)>,
    pub i2v_first_frame_ready: bool,
    pub i2v_last_frame_ready: bool,
    pub audio_meters: AudioMeterView,
    pub whisper_enabled: bool,
    pub active_subtitle: Option<String>,
    pub audio_waveform_peaks: Vec<f32>,
    pub proxy_playback_enabled: bool,
    pub vram_pool: VramPoolView,
    pub gpu_info: GpuInfoView,
    pub local_subtitle_model_path: String,
    pub active_midi_preset: u32,
    pub onnx_enabled: bool,
    pub models: Vec<ModelEntryView>,
    pub vst3_plugins: Vec<Vst3EntryView>,
    pub script_effects: Vec<ScriptEffectView>,
    pub active_script_effect: Option<String>,
    pub script_effect_mix: f32,
    pub midi_devices: Vec<MidiDeviceView>,
    pub active_midi_input_device: Option<u32>,
    pub tsf_enabled: bool,
    pub soundfont_loaded: bool,
    pub midi_synth_mode: u32,
    pub polysynth_waveform: u32,
    pub pocketfft_enabled: bool,
    pub spectrogram_frame: Option<PreviewFrame>,
    pub loudness: LoudnessMetricsView,
    pub noise_print_captured: bool,
    pub photo_frame: Option<PreviewFrame>,
    pub photo_layers: Vec<RasterLayerView>,
    pub photo_allocated_tiles: usize,
    pub photo_overlay_on_video: bool,
    pub encoder_presets: Vec<EncoderPreset>,
    pub encoder_jobs: Vec<EncoderQueueJobView>,
    pub encoder_summary: EncoderQueueSummaryView,
    pub encoder_concurrency: u32,
    pub encoder_watch_folders: Vec<WatchFolderConfig>,
    pub encoder_hw_summary: String,
    pub settings: AppSettings,
    pub settings_diag: SettingsDiagnosticsView,
    pub last_interop_report: Option<nle_core::InteropReport>,
    pub photo_histogram: Option<[[u32; 256]; 4]>,
    pub photo_history: Vec<nle_core::PhotoHistoryEntry>,
    pub photo_selection_contours: Vec<[f32; 4]>,
    pub photo_has_selection: bool,
    pub photo_sampled_rgba: Option<[u8; 4]>,
    pub current_project_path: Option<String>,
    pub default_projects_dir: String,
    pub browsed_folder_path: Option<String>,
    pub browsed_folder_seq: u64,
    pub beat_markers: Vec<(i64, bool)>,
    pub detected_bpm: f32,
    pub detected_silences: Vec<(i64, i64)>,
    pub ai_agent_busy: bool,
    pub ai_agent_log: Vec<String>,
    pub ai_agent_tokens: u32,
    pub ai_agent_elapsed_ms: u64,
    pub pending_ai_actions: Vec<(String, String, bool)>,
    pub has_attributes_clipboard: bool,
    pub video_scopes: Option<VideoScopesSnapshot>,
    pub audio_pro_gr_db: f32,
    pub mic_capture_running: bool,
    pub mic_input_level_db: f32,
    pub safe_guides: nle_core::video_pro::SafeGuideConfig,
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
    SelectLutPreset(String),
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
    SetTempo {
        bpm: f64,
        numerator: u32,
        denominator: u32,
    },
    ToggleMetronome,
    AddMidiTrack,
    AddDemoMidiClip {
        track_id: TrackId,
        start: TimeTicks,
    },
    ImportMidiFile {
        track_id: TrackId,
        path: String,
    },
    ExportMidiFile {
        clip_id: ClipId,
    },
    AddMidiNote {
        clip_id: ClipId,
        note: MidiNote,
    },
    MoveResizeMidiNote {
        clip_id: ClipId,
        note_id: MidiNoteId,
        start_tick: i64,
        duration_tick: i64,
        pitch: u8,
        velocity: u8,
    },
    DeleteMidiNote {
        clip_id: ClipId,
        note_id: MidiNoteId,
    },
    UpsertMidiCcEvent {
        clip_id: ClipId,
        controller: u8,
        tick: i64,
        value: u8,
    },
    DeleteMidiCcEvent {
        clip_id: ClipId,
        controller: u8,
        tick: i64,
    },
    QuantizeMidiClip {
        clip_id: ClipId,
        grid: MidiQuantizeGrid,
        strength: f32,
    },
    MidiAuditionNoteOn {
        channel: u8,
        pitch: u8,
        velocity: u8,
    },
    MidiAuditionNoteOff {
        channel: u8,
        pitch: u8,
    },
    SetMidiSynthMode {
        mode: u32,
        waveform: u32,
    },
    LoadSoundFont {
        path: String,
    },
    SelectMidiInputDevice {
        device_index: Option<u32>,
    },
    SelectMidiInstrumentPreset {
        preset_index: u32,
    },
    SelectLocalSubtitleModel,
    BounceMidiClipToAudio {
        clip_id: ClipId,
    },
    ExportTimelineVideoAudio,
    CaptureAudioNoisePrint,
    ApplyAudioSpectralDenoise {
        strength: f32,
    },
    ApplyAudioSpectralRepairRegion {
        start_norm: f32,
        end_norm: f32,
        min_freq_hz: f32,
        max_freq_hz: f32,
        attenuation_db: f32,
    },
    ResetAudioSpectralBuffer,
    ImportAudioWav {
        path: Option<String>,
    },
    ExportAudioWav {
        path: Option<String>,
    },
    PhotoAddLayer {
        name: String,
    },
    PhotoRemoveLayer {
        layer_index: usize,
    },
    PhotoSetLayerProps {
        layer_index: usize,
        visible: bool,
        opacity: f32,
        blend_mode: u32,
    },
    PhotoPaintStroke {
        layer_index: usize,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        radius_px: f32,
        hardness: f32,
        rgba: [u8; 4],
        eraser: bool,
        paint_mask: bool,
    },
    PhotoUndo,
    PhotoRedo,
    PhotoExportPng,
    PhotoExportPsd,
    PhotoAdjustLayerColor {
        layer_index: usize,
        brightness: f32,
        contrast: f32,
        saturation: f32,
    },
    PhotoMoveLayer {
        from_index: usize,
        to_index: usize,
    },
    PhotoDuplicateLayer {
        layer_index: usize,
    },
    PhotoFillRect {
        layer_index: usize,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        rgba: [u8; 4],
    },
    PhotoImportImage {
        path: Option<String>,
    },
    TogglePhotoOverlayOnVideo,
    EnterWorkspace {
        mode: WorkspaceMode,
        preset: Option<WorkspacePreset>,
    },
    SwitchWorkspace(WorkspaceMode),
    ReturnHome,
    OpenProjectFile(PathBuf),
    OpenRecentProject(PathBuf),
    RemoveRecentProject(PathBuf),
    OpenFileInWorkspace(PathBuf),
    DropFileIntoWorkspace {
        path: PathBuf,
        target_mode: WorkspaceMode,
    },
    CreateDemoProject,
    EncoderAddFileJob {
        input_path: PathBuf,
        preset_id: String,
        output_dir: Option<PathBuf>,
        lut_path: Option<String>,
        watermark_text: Option<String>,
        burn_timecode: bool,
    },
    EncoderAddOutputToJob {
        job_id: u64,
        preset_id: String,
    },
    EncoderSendTimeline {
        preset_id: String,
    },
    EncoderSendAudioBuffer {
        preset_id: String,
    },
    EncoderSendPictureCanvas {
        preset_id: String,
    },
    EncoderStartQueue,
    EncoderPauseAll,
    EncoderResumeAll,
    EncoderPauseJob(u64),
    EncoderResumeJob(u64),
    EncoderCancelJob(u64),
    EncoderRetryJob(u64),
    EncoderMoveJob {
        job_id: u64,
        target_index: usize,
    },
    EncoderClearFinished,
    EncoderSetConcurrency(u32),
    EncoderOpenOutputFolder(String),
    EncoderSaveCustomPreset(EncoderPreset),
    EncoderAddWatchFolder {
        folder_path: String,
        output_dir: String,
        preset_id: String,
        move_source_to_subdir: bool,
    },
    EncoderToggleWatchFolder(uuid::Uuid),
    EncoderRemoveWatchFolder(uuid::Uuid),
    ApplySettings(AppSettings),
    ClearRecentProjects,
    PlayAudioTestTone,
    ClearMediaCache,
    TestPluginConnection {
        plugin_id: String,
        base_url_override: Option<String>,
    },
    OpenConfigDirectory,
    OpenDirectoryPath(String),
    ToggleAllWatchFolders(bool),
    /// Imports an Adobe file (`.psd`, `.xml`, `.prproj`, `.edl`, `.sesx`, `.epr`).
    /// Empty string opens the native OS file picker.
    ImportAdobeFile(String),
    ExportAdobeFcp7Xml,
    ExportAdobeEdl,
    ExportAdobePsd,
    ExportAdobeSesx,
    ExportAdobeBwfWav,
    DismissInteropReport,
    // S_ps_03: Photoshop-Class Picture Engine & Video/AI Linkage
    PhotoStrokeBegin {
        layer_index: usize,
        x: f32,
        y: f32,
        tool: u32,
        size_px: f32,
        hardness: f32,
        flow: f32,
        opacity: f32,
        spacing: f32,
        rgba: [u8; 4],
        paint_mask: bool,
        clone_src: [f32; 2],
        clone_aligned: bool,
    },
    PhotoStrokeMove {
        x: f32,
        y: f32,
        pressure: f32,
    },
    PhotoStrokeEnd,
    PhotoFloodFill {
        layer_index: usize,
        x: u32,
        y: u32,
        rgba: [u8; 4],
        tolerance: u8,
        contiguous: bool,
    },
    PhotoApplyGradient {
        layer_index: usize,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        c0: [u8; 4],
        c1: [u8; 4],
        radial: bool,
    },
    PhotoSampleEyedropper {
        x: u32,
        y: u32,
        sample_size: u32,
    },
    PhotoSelectRect {
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        op: nle_core::PhotoSelectionOp,
    },
    PhotoSelectEllipse {
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        op: nle_core::PhotoSelectionOp,
    },
    PhotoSelectLasso {
        pts: Vec<[f32; 2]>,
        op: nle_core::PhotoSelectionOp,
    },
    PhotoSelectMagicWand {
        x: u32,
        y: u32,
        tolerance: u8,
        contiguous: bool,
        op: nle_core::PhotoSelectionOp,
    },
    PhotoSelectionModify {
        feather_px: f32,
        expand_delta_px: i32,
        invert: bool,
        clear: bool,
    },
    PhotoCrop {
        x: u32,
        y: u32,
        w: u32,
        h: u32,
    },
    PhotoTransformLayer {
        layer_index: usize,
        dx: f32,
        dy: f32,
        scale_x: f32,
        scale_y: f32,
        angle_deg: f32,
        flip_h: bool,
        flip_v: bool,
    },
    PhotoApplyFilter {
        layer_index: usize,
        filter: nle_core::PhotoFilterKind,
    },
    PhotoAutoSubjectMask {
        layer_index: usize,
    },
    PhotoAddLayerEx {
        name: String,
        kind: nle_core::PhotoLayerKind,
    },
    PhotoSetLayerExt {
        layer_index: usize,
        visible: bool,
        opacity: f32,
        fill_opacity: f32,
        blend_mode: u32,
        clip_to_below: bool,
        lock_transparent: bool,
        lock_position: bool,
        lock_all: bool,
    },
    PhotoSetAdjustment {
        layer_index: usize,
        params: nle_core::PhotoAdjustmentParams,
    },
    PhotoSetTextLayer {
        layer_index: usize,
        text: String,
        font_size_px: f32,
        pos_x: f32,
        pos_y: f32,
        rgba: [u8; 4],
    },
    PhotoAddMask {
        layer_index: usize,
        default_white: bool,
    },
    PhotoRemoveMask {
        layer_index: usize,
    },
    PhotoJumpHistory(usize),
    PhotoExportImage {
        format: u32,
        quality: i32,
    },
    PhotoInsertIntoVideoTimeline,
    VideoSendFrameToPicture,
    PhotoTriggerAiEdit {
        mode: nle_core::PhotoAiEditMode,
        prompt: String,
        use_mock: bool,
    },
    SaveProjectAs {
        path: Option<PathBuf>,
    },
    BrowseOpenProject,
    BrowseNewProjectDir,
    CreateNewProject {
        name: String,
        directory: PathBuf,
        format: String,
        mode: WorkspaceMode,
        preset: Option<WorkspacePreset>,
    },
    SmartCutAnalyzeBeats {
        use_midi_track: bool,
    },
    SmartCutAssembleToBeats {
        interval: nle_core::BeatSyncInterval,
    },
    SmartCutScanSilences {
        threshold_db: f32,
        min_silence_ms: f32,
        padding_ms: f32,
    },
    SmartCutApplySilenceRipple,
    SmartCutDeleteSubtitleCue {
        cue_id: uuid::Uuid,
        ripple_timeline: bool,
    },
    SmartCutBatchDeleteFillerCues {
        keywords: Vec<String>,
        ripple_timeline: bool,
    },
    ModelFetchList {
        provider_id: String,
    },
    ModelAddManualId {
        provider_id: String,
        model_id: String,
    },
    ModelSaveProviderKey {
        key_alias: String,
        api_key: String,
    },
    ModelBindSlot {
        role: nle_core::ModelRole,
        provider_id: String,
        model_id: String,
    },
    ModelSetExecutionMode(nle_core::AiExecutionMode),
    ModelUpsertProvider(nle_core::ModelProviderConfig),
    ModelDeleteProvider {
        provider_id: String,
    },
    AiAgentTogglePlanAction {
        index: usize,
    },
    AiAgentSendPrompt {
        prompt: String,
    },
    AiAgentStop,
    AiAgentConfirmPlan,
    AiAgentCancelPlan,
    TrackInsertAt {
        index: usize,
        name: String,
        kind: nle_core::TrackKind,
    },
    TrackDelete {
        track_id: TrackId,
        force: bool,
    },
    TrackRename {
        track_id: TrackId,
        new_name: String,
    },
    TrackReorder {
        from_index: usize,
        to_index: usize,
    },
    TrackSetState {
        track_id: TrackId,
        visible: Option<bool>,
        muted: Option<bool>,
        solo: Option<bool>,
        locked: Option<bool>,
        sync_locked: Option<bool>,
        patch_target: Option<bool>,
        height_px: Option<f32>,
    },
    ClipSetTransformFull {
        clip_id: ClipId,
        transform: nle_core::Transform2D,
    },
    ClipSetSpeed {
        clip_id: ClipId,
        speed: nle_core::ClipSpeedParams,
    },
    ClipSetColorFull {
        clip_id: ClipId,
        color: nle_core::ColorGradeParams,
    },
    ClipUpsertKeyframe {
        clip_id: ClipId,
        param_name: String,
        time_ticks: TimeTicks,
        value: f32,
        interpolation: nle_core::InterpolationMode,
    },
    ClipAddEffect {
        clip_id: ClipId,
        fx_id: String,
    },
    ClipToggleEffectBypass {
        clip_id: ClipId,
        effect_id: uuid::Uuid,
    },
    ClipRemoveEffect {
        clip_id: ClipId,
        effect_id: uuid::Uuid,
    },
    ClipReorderEffect {
        clip_id: ClipId,
        from_index: usize,
        to_index: usize,
    },
    ClipUpdateEffectParam {
        clip_id: ClipId,
        effect_id: uuid::Uuid,
        param_key: String,
        value: f32,
    },
    ClipRemoveKeyframe {
        clip_id: ClipId,
        param_name: String,
        time_ticks: TimeTicks,
    },
    ClipSetTransition {
        clip_id: ClipId,
        is_in: bool,
        transition: Option<nle_core::ClipTransition>,
    },
    ClipCopyAttributes {
        clip_id: ClipId,
    },
    ClipPasteAttributes {
        clip_id: ClipId,
    },
    // S_video_pro_enrich
    ToggleClipLink {
        clip_id: ClipId,
    },
    JlCutTrim {
        clip_id: ClipId,
        delta_audio_offset: TimeTicks,
    },
    CreateCompoundClip {
        clip_ids: Vec<ClipId>,
        name: String,
    },
    AddTimelineMarker {
        position: TimeTicks,
        label: String,
    },
    DeleteTimelineMarker {
        marker_id: uuid::Uuid,
    },
    ToggleSafeGuides {
        title_action_safe: bool,
        rule_of_thirds: bool,
    },
    SetClipAutoReframe {
        clip_id: ClipId,
        preset: nle_core::video_pro::AutoReframePreset,
    },
    SetClipStabilization {
        clip_id: ClipId,
        enabled: bool,
        smoothness: f32,
    },
    SetClipTitleStyle {
        clip_id: ClipId,
        style: nle_core::video_pro::TitleStyleConfig,
    },
    // S_audio_pro_enrich
    SetTrackAudioProRack {
        track_id: TrackId,
        rack: nle_core::audio_pro::AudioProRackState,
    },
    ApplyAutoDucking {
        voice_track_id: TrackId,
        target_track_id: TrackId,
        duck_db: f32,
        attack_sec: f64,
        release_sec: f64,
    },
    ApplyVocalPolishNormalize {
        track_id: TrackId,
        target: nle_core::audio_pro::LoudnessTarget,
    },
    ToggleTrackRecordArm {
        track_id: TrackId,
    },
    ToggleMicCapture {
        start: bool,
    },
    SetClipPreservePitch {
        clip_id: ClipId,
        preserve_pitch: bool,
    },
    /// Switches Program Monitor GPU preview composite scale (`Full` / `1/2` / `1/4`).
    SetPreviewScale(PreviewScale),
    /// Switches Program Monitor GPU scaling filter (`Bilinear` / `Bicubic` / `Lanczos`).
    SetPreviewScaleFilter(PreviewScaleFilter),
    /// Switches Program Monitor GPU tone mapping (`None` / `ACES` / `Reinhard`).
    SetPreviewToneMap(PreviewToneMap),
}
