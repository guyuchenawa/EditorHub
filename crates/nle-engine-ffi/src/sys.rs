//! Raw C ABI bindings mirroring `cpp/nle-engine/include/nle_engine_c_api.h`.

use std::ffi::c_char;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NleStatus {
    Ok = 0,
    ErrInvalidArg = 1,
    ErrOutOfMemory = 2,
    ErrIo = 3,
    ErrUnsupported = 4,
    ErrDecode = 5,
    ErrParse = 6,
    ErrInternal = 7,
}

#[repr(C)]
pub struct NleEngineHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct NleFrameBuffer {
    _private: [u8; 0],
}

#[repr(C)]
pub struct NleNv12FrameBuffer {
    _private: [u8; 0],
}

#[repr(C)]
pub struct NleAudioEngineHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct NleLutHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct NleVst3PluginHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct NleMidiEngineHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct NleRasterDocHandle {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleEngineConfig {
    pub frame_cache_max_bytes: usize,
    pub decode_threads: u32,
    pub prefer_hw_decode: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NleMediaInfo {
    pub width: u32,
    pub height: u32,
    pub duration_ticks: i64,
    pub fps_num: u32,
    pub fps_den: u32,
    pub audio_sample_rate: u32,
    pub audio_channels: u32,
    pub has_video: u32,
    pub has_audio: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NleFrameInfo {
    pub width: u32,
    pub height: u32,
    pub stride_bytes: u32,
    pub pts_ticks: i64,
    pub byte_len: usize,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NleNv12FrameInfo {
    pub width: u32,
    pub height: u32,
    pub y_stride: u32,
    pub uv_stride: u32,
    pub color_matrix: u32,
    pub color_range: u32,
    pub pts_ticks: i64,
    pub y_byte_len: usize,
    pub uv_byte_len: usize,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleDecodeBackendInfo {
    pub is_hardware: u32,
    pub decode_threads: u32,
    pub backend_name: [c_char; 64],
    pub codec_name: [c_char; 64],
}

impl Default for NleDecodeBackendInfo {
    fn default() -> Self {
        Self {
            is_hardware: 0,
            decode_threads: 0,
            backend_name: [0; 64],
            codec_name: [0; 64],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NlePeakBin {
    pub min_sample: f32,
    pub max_sample: f32,
    pub rms: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NleDspParams {
    pub gain_db: f32,
    pub limiter_ceiling: f32,
    pub muted: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NleVec2 {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NleBezierVertex {
    pub anchor: NleVec2,
    pub handle_in: NleVec2,
    pub handle_out: NleVec2,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NleHslSecondaryParams {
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
    pub show_mask: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NleDspChainParams {
    pub gain_db: f32,
    pub limiter_ceiling: f32,
    pub muted: u32,
    pub eq_low_db: f32,
    pub eq_mid_db: f32,
    pub eq_high_db: f32,
    pub comp_threshold_db: f32,
    pub comp_ratio: f32,
    pub denoise_floor_db: f32,
    pub denoise_strength: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NleAudioMeterLevels {
    pub peak_l: f32,
    pub peak_r: f32,
    pub rms_l: f32,
    pub rms_r: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleAudioMixTrack {
    pub interleaved_pcm: *const f32,
    pub frame_count: usize,
    pub gain_db: f32,
    pub pan: f32,
    pub muted: u32,
    pub solo: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleSubtitleCue {
    pub start_ticks: i64,
    pub end_ticks: i64,
    pub text: [c_char; 256],
}

impl Default for NleSubtitleCue {
    fn default() -> Self {
        Self {
            start_ticks: 0,
            end_ticks: 0,
            text: [0; 256],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NleProxyConfig {
    pub target_width: u32,
    pub target_height: u32,
    pub bitrate_kbps: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NleSmartMatteParams {
    pub key_r: u8,
    pub key_g: u8,
    pub key_b: u8,
    pub _pad: u8,
    pub threshold: f32,
    pub softness: f32,
    pub invert: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleVst3PluginInfo {
    pub name: [c_char; 128],
    pub path: [c_char; 512],
    pub is_builtin: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleTempoChange {
    pub tick: i64,
    pub bpm: f64,
    pub numerator: u32,
    pub denominator: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleMidiNote {
    pub start_tick: i64,
    pub duration_tick: i64,
    pub pitch: u8,
    pub velocity: u8,
    pub channel: u8,
    pub _pad: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleMidiCcEvent {
    pub tick: i64,
    pub controller: u8,
    pub value: u8,
    pub channel: u8,
    pub _pad: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleMidiPitchBendEvent {
    pub tick: i64,
    pub value: i16,
    pub channel: u8,
    pub _pad: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleMidiRealtimeEvent {
    pub sample_offset: u32,
    pub status: u8,
    pub data1: u8,
    pub data2: u8,
    pub _pad: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NleMidiSynthMode {
    PolySynth = 0,
    SoundFont = 1,
    Vsti = 2,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NlePolySynthParams {
    pub waveform: u32,
    pub attack_sec: f32,
    pub decay_sec: f32,
    pub sustain_level: f32,
    pub release_sec: f32,
    pub filter_cutoff_hz: f32,
    pub filter_resonance: f32,
    pub master_gain: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleMidiDeviceInfo {
    pub device_index: u32,
    pub name: [c_char; 128],
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleMediaExportConfig {
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub video_bitrate_kbps: u32,
    pub audio_sample_rate: u32,
    pub audio_channels: u32,
    pub audio_bitrate_kbps: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleLoudnessMetrics {
    pub momentary_lufs: f32,
    pub short_term_lufs: f32,
    pub integrated_lufs: f32,
    pub true_peak_dbtp: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleSpectralRegion {
    pub start_frame: usize,
    pub end_frame: usize,
    pub min_freq_hz: f32,
    pub max_freq_hz: f32,
    pub attenuation_db: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NleRasterBlendMode {
    Normal = 0,
    Multiply = 1,
    Screen = 2,
    Overlay = 3,
    Add = 4,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleBrushStroke {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub radius_px: f32,
    pub hardness: f32,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
    pub eraser: u32,
    pub paint_mask: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleColorGradeParams {
    pub lift: [f32; 3],
    pub gamma: [f32; 3],
    pub gain: [f32; 3],
    pub saturation: f32,
    pub temperature: f32,
    pub opacity: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleRasterLayerInfo {
    pub id: u32,
    pub name: [c_char; 128],
    pub visible: u32,
    pub opacity: f32,
    pub blend_mode: NleRasterBlendMode,
    pub has_mask: u32,
    pub allocated_tiles: u32,
}

impl Default for NleVst3PluginInfo {
    fn default() -> Self {
        Self {
            name: [0; 128],
            path: [0; 512],
            is_builtin: 0,
        }
    }
}

extern "C" {
    pub fn nle_engine_version(major: *mut u32, minor: *mut u32, patch: *mut u32);
    pub fn nle_engine_has_ffmpeg() -> u32;

    pub fn nle_engine_create(
        config: *const NleEngineConfig,
        out_handle: *mut *mut NleEngineHandle,
    ) -> NleStatus;
    pub fn nle_engine_destroy(handle: *mut NleEngineHandle);

    pub fn nle_media_probe(
        handle: *mut NleEngineHandle,
        path_utf8: *const c_char,
        out_info: *mut NleMediaInfo,
    ) -> NleStatus;

    pub fn nle_media_decode_frame_rgba8(
        handle: *mut NleEngineHandle,
        path_utf8: *const c_char,
        pts_ticks: i64,
        out_frame: *mut *mut NleFrameBuffer,
    ) -> NleStatus;

    pub fn nle_frame_buffer_data(frame: *const NleFrameBuffer) -> *const u8;
    pub fn nle_frame_buffer_info(
        frame: *const NleFrameBuffer,
        out_info: *mut NleFrameInfo,
    ) -> NleStatus;
    pub fn nle_frame_buffer_release(frame: *mut NleFrameBuffer);

    pub fn nle_media_decode_frame_nv12(
        handle: *mut NleEngineHandle,
        path_utf8: *const c_char,
        pts_ticks: i64,
        out_frame: *mut *mut NleNv12FrameBuffer,
    ) -> NleStatus;
    pub fn nle_nv12_frame_buffer_y_data(frame: *const NleNv12FrameBuffer) -> *const u8;
    pub fn nle_nv12_frame_buffer_uv_data(frame: *const NleNv12FrameBuffer) -> *const u8;
    pub fn nle_nv12_frame_buffer_info(
        frame: *const NleNv12FrameBuffer,
        out_info: *mut NleNv12FrameInfo,
    ) -> NleStatus;
    pub fn nle_nv12_frame_buffer_release(frame: *mut NleNv12FrameBuffer);
    pub fn nle_media_decode_backend_info(
        handle: *const NleEngineHandle,
        path_utf8: *const c_char,
        out_info: *mut NleDecodeBackendInfo,
    ) -> NleStatus;

    pub fn nle_media_cache_hits(handle: *const NleEngineHandle) -> u64;
    pub fn nle_media_cache_entries(handle: *const NleEngineHandle) -> usize;
    pub fn nle_media_cache_clear(handle: *mut NleEngineHandle);

    pub fn nle_media_extract_frame_ppm(
        handle: *mut NleEngineHandle,
        media_path_utf8: *const c_char,
        pts_ticks: i64,
        output_ppm_path_utf8: *const c_char,
    ) -> NleStatus;

    pub fn nle_media_generate_proxy(
        handle: *mut NleEngineHandle,
        source_path_utf8: *const c_char,
        output_dir_utf8: *const c_char,
        config: *const NleProxyConfig,
        out_proxy_uri: *mut c_char,
        out_proxy_uri_cap: usize,
    ) -> NleStatus;

    pub fn nle_audio_create(
        sample_rate: u32,
        channels: u32,
        ring_capacity_frames: usize,
        out_handle: *mut *mut NleAudioEngineHandle,
    ) -> NleStatus;
    pub fn nle_audio_destroy(handle: *mut NleAudioEngineHandle);

    pub fn nle_audio_clock_samples(handle: *const NleAudioEngineHandle) -> u64;
    pub fn nle_audio_clock_seconds(handle: *const NleAudioEngineHandle) -> f64;
    pub fn nle_audio_clock_reset(handle: *mut NleAudioEngineHandle, sample_pos: u64);

    pub fn nle_audio_set_dsp(
        handle: *mut NleAudioEngineHandle,
        params: *const NleDspParams,
    ) -> NleStatus;

    pub fn nle_audio_set_dsp_chain(
        handle: *mut NleAudioEngineHandle,
        params: *const NleDspChainParams,
    ) -> NleStatus;

    pub fn nle_audio_get_meter_levels(
        handle: *const NleAudioEngineHandle,
        out_levels: *mut NleAudioMeterLevels,
    ) -> NleStatus;

    pub fn nle_audio_mix_tracks(
        tracks: *const NleAudioMixTrack,
        track_count: usize,
        out_interleaved_stereo: *mut f32,
        frame_count: usize,
    ) -> NleStatus;

    pub fn nle_audio_push_pcm(
        handle: *mut NleAudioEngineHandle,
        interleaved_pcm: *const f32,
        frame_count: usize,
        out_written: *mut usize,
    ) -> NleStatus;

    pub fn nle_audio_render_mix(
        handle: *mut NleAudioEngineHandle,
        out_interleaved_pcm: *mut f32,
        frame_count: usize,
    ) -> NleStatus;

    pub fn nle_audio_has_miniaudio() -> u32;
    pub fn nle_audio_device_start(handle: *mut NleAudioEngineHandle) -> NleStatus;
    pub fn nle_audio_device_stop(handle: *mut NleAudioEngineHandle);
    pub fn nle_audio_device_is_running(handle: *const NleAudioEngineHandle) -> u32;

    pub fn nle_audio_compute_peaks(
        interleaved_pcm: *const f32,
        frame_count: usize,
        channels: u32,
        frames_per_bin: usize,
        out_bins: *mut NlePeakBin,
        max_bins: usize,
        out_bin_count: *mut usize,
    ) -> NleStatus;

    pub fn nle_lut_load_cube_memory(
        cube_text: *const c_char,
        text_len: usize,
        out_lut: *mut *mut NleLutHandle,
    ) -> NleStatus;
    pub fn nle_lut_destroy(lut: *mut NleLutHandle);
    pub fn nle_lut_grid_size(lut: *const NleLutHandle) -> u32;

    pub fn nle_lut_apply_rgba8_inplace(
        lut: *const NleLutHandle,
        rgba: *mut u8,
        width: u32,
        height: u32,
        intensity: f32,
    ) -> NleStatus;

    pub fn nle_proc_nv12_to_rgba8(
        y_plane: *const u8,
        y_stride: u32,
        uv_plane: *const u8,
        uv_stride: u32,
        width: u32,
        height: u32,
        out_rgba: *mut u8,
        out_stride: u32,
    ) -> NleStatus;

    pub fn nle_proc_rasterize_polygon_mask(
        vertices: *const NleVec2,
        vertex_count: usize,
        width: u32,
        height: u32,
        out_alpha_mask: *mut u8,
    ) -> NleStatus;

    pub fn nle_proc_apply_hsl_secondary_rgba8(
        params: *const NleHslSecondaryParams,
        rgba: *mut u8,
        width: u32,
        height: u32,
    ) -> NleStatus;

    pub fn nle_proc_rasterize_bezier_mask(
        vertices: *const NleBezierVertex,
        vertex_count: usize,
        width: u32,
        height: u32,
        feather_px: f32,
        invert: u32,
        out_alpha_mask: *mut u8,
    ) -> NleStatus;

    pub fn nle_proc_apply_mask_rgba8(
        rgba: *mut u8,
        alpha_mask: *const u8,
        width: u32,
        height: u32,
    ) -> NleStatus;

    pub fn nle_proc_track_patch_rgba8(
        prev_rgba: *const u8,
        curr_rgba: *const u8,
        width: u32,
        height: u32,
        prev_center: NleVec2,
        patch_radius_px: u32,
        search_radius_px: u32,
        out_next_center: *mut NleVec2,
        out_confidence: *mut f32,
    ) -> NleStatus;

    pub fn nle_subtitle_has_whisper() -> u32;

    pub fn nle_subtitle_transcribe_pcm(
        interleaved_pcm: *const f32,
        frame_count: usize,
        sample_rate: u32,
        channels: u32,
        model_path_utf8: *const c_char,
        out_cues: *mut NleSubtitleCue,
        max_cues: usize,
        out_cue_count: *mut usize,
    ) -> NleStatus;

    pub fn nle_matting_has_onnxruntime() -> u32;

    pub fn nle_proc_smart_matte_rgba8(
        rgba: *const u8,
        width: u32,
        height: u32,
        model_path_utf8: *const c_char,
        params: *const NleSmartMatteParams,
        out_alpha_mask: *mut u8,
    ) -> NleStatus;

    pub fn nle_vst3_scan_directory(
        dir_utf8: *const c_char,
        out_plugins: *mut NleVst3PluginInfo,
        max_plugins: usize,
        out_count: *mut usize,
    ) -> NleStatus;

    pub fn nle_vst3_load_plugin(
        plugin_path_utf8: *const c_char,
        out_handle: *mut *mut NleVst3PluginHandle,
    ) -> NleStatus;
    pub fn nle_vst3_unload_plugin(handle: *mut NleVst3PluginHandle);
    pub fn nle_vst3_param_count(handle: *const NleVst3PluginHandle) -> u32;
    pub fn nle_vst3_set_param(
        handle: *mut NleVst3PluginHandle,
        index: u32,
        normalized_value: f32,
    ) -> NleStatus;
    pub fn nle_vst3_get_param(
        handle: *const NleVst3PluginHandle,
        index: u32,
        out_value: *mut f32,
    ) -> NleStatus;
    pub fn nle_vst3_process_stereo(
        handle: *mut NleVst3PluginHandle,
        interleaved_stereo: *mut f32,
        frame_count: usize,
    ) -> NleStatus;

    pub fn nle_vst3_process_midi_stereo(
        handle: *mut NleVst3PluginHandle,
        events: *const NleMidiRealtimeEvent,
        event_count: usize,
        interleaved_stereo: *mut f32,
        frame_count: usize,
        sample_rate: u32,
    ) -> NleStatus;

    pub fn nle_eval_cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32;
    pub fn nle_eval_midi_tick_to_seconds(
        changes: *const NleTempoChange,
        change_count: usize,
        midi_tick: i64,
        out_seconds: *mut f64,
    ) -> NleStatus;
    pub fn nle_eval_midi_tick_to_sample(
        changes: *const NleTempoChange,
        change_count: usize,
        midi_tick: i64,
        sample_rate: u32,
        out_sample: *mut i64,
    ) -> NleStatus;
    pub fn nle_eval_sample_to_midi_tick(
        changes: *const NleTempoChange,
        change_count: usize,
        sample_index: i64,
        sample_rate: u32,
        out_midi_tick: *mut i64,
    ) -> NleStatus;

    pub fn nle_proc_has_stb_image_write() -> u32;
    pub fn nle_proc_encode_rgba8_to_png(
        rgba: *const u8,
        width: u32,
        height: u32,
        out_buf: *mut u8,
        out_cap: usize,
        out_len: *mut usize,
    ) -> NleStatus;
    pub fn nle_proc_encode_rgba8_to_base64_png(
        rgba: *const u8,
        width: u32,
        height: u32,
        out_ascii: *mut c_char,
        out_cap: usize,
        out_len: *mut usize,
    ) -> NleStatus;

    pub fn nle_media_export_video_audio(
        handle: *mut NleEngineHandle,
        output_path_utf8: *const c_char,
        config: *const NleMediaExportConfig,
        video_frames_rgba8: *const *const u8,
        video_frame_count: usize,
        interleaved_audio_pcm: *const f32,
        audio_frame_count: usize,
    ) -> NleStatus;

    pub fn nle_midi_has_tsf() -> u32;
    pub fn nle_midi_create(sample_rate: u32, out_handle: *mut *mut NleMidiEngineHandle) -> NleStatus;
    pub fn nle_midi_destroy(handle: *mut NleMidiEngineHandle);
    pub fn nle_audio_get_midi_engine(audio_handle: *mut NleAudioEngineHandle) -> *mut NleMidiEngineHandle;

    pub fn nle_midi_set_synth_mode(handle: *mut NleMidiEngineHandle, mode: NleMidiSynthMode) -> NleStatus;
    pub fn nle_midi_get_synth_mode(handle: *const NleMidiEngineHandle) -> NleMidiSynthMode;
    pub fn nle_midi_set_polysynth_params(
        handle: *mut NleMidiEngineHandle,
        params: *const NlePolySynthParams,
    ) -> NleStatus;
    pub fn nle_midi_get_polysynth_params(
        handle: *const NleMidiEngineHandle,
        out_params: *mut NlePolySynthParams,
    ) -> NleStatus;
    pub fn nle_midi_load_soundfont(
        handle: *mut NleMidiEngineHandle,
        sf2_path_utf8: *const c_char,
    ) -> NleStatus;
    pub fn nle_midi_is_soundfont_loaded(handle: *const NleMidiEngineHandle) -> u32;
    pub fn nle_midi_set_soundfont_preset(
        handle: *mut NleMidiEngineHandle,
        channel: u8,
        preset_index: u32,
    ) -> NleStatus;

    pub fn nle_midi_set_metronome(
        handle: *mut NleMidiEngineHandle,
        enabled: u32,
        bpm: f64,
        numerator: u32,
        gain: f32,
    ) -> NleStatus;
    pub fn nle_midi_set_transport_playing(handle: *mut NleMidiEngineHandle, playing: u32) -> NleStatus;

    pub fn nle_midi_send_realtime_event(
        handle: *mut NleMidiEngineHandle,
        ev: *const NleMidiRealtimeEvent,
    ) -> NleStatus;
    pub fn nle_midi_note_on(
        handle: *mut NleMidiEngineHandle,
        channel: u8,
        pitch: u8,
        velocity: u8,
    ) -> NleStatus;
    pub fn nle_midi_note_off(handle: *mut NleMidiEngineHandle, channel: u8, pitch: u8) -> NleStatus;
    pub fn nle_midi_all_notes_off(handle: *mut NleMidiEngineHandle) -> NleStatus;

    pub fn nle_midi_list_input_devices(
        out_devices: *mut NleMidiDeviceInfo,
        max_devices: usize,
        out_count: *mut usize,
    ) -> NleStatus;
    pub fn nle_midi_open_input_device(handle: *mut NleMidiEngineHandle, device_index: u32) -> NleStatus;
    pub fn nle_midi_close_input_device(handle: *mut NleMidiEngineHandle);
    pub fn nle_midi_is_input_device_open(handle: *const NleMidiEngineHandle) -> u32;
    pub fn nle_midi_poll_recorded_events(
        handle: *mut NleMidiEngineHandle,
        out_events: *mut NleMidiRealtimeEvent,
        max_events: usize,
        out_count: *mut usize,
    ) -> NleStatus;

    pub fn nle_midi_quantize_notes(
        notes: *mut NleMidiNote,
        note_count: usize,
        grid_ticks: i64,
        strength: f32,
    ) -> NleStatus;

    pub fn nle_midi_import_smf_file(
        path_utf8: *const c_char,
        out_notes: *mut NleMidiNote,
        max_notes: usize,
        out_note_count: *mut usize,
        out_tempos: *mut NleTempoChange,
        max_tempos: usize,
        out_tempo_count: *mut usize,
        out_duration_ticks: *mut i64,
    ) -> NleStatus;

    pub fn nle_midi_export_smf_file(
        path_utf8: *const c_char,
        notes: *const NleMidiNote,
        note_count: usize,
        cc_events: *const NleMidiCcEvent,
        cc_count: usize,
        tempo_changes: *const NleTempoChange,
        tempo_count: usize,
    ) -> NleStatus;

    pub fn nle_midi_render_clip_pcm(
        handle: *mut NleMidiEngineHandle,
        notes: *const NleMidiNote,
        note_count: usize,
        cc_events: *const NleMidiCcEvent,
        cc_count: usize,
        bend_events: *const NleMidiPitchBendEvent,
        bend_count: usize,
        tempo_changes: *const NleTempoChange,
        tempo_count: usize,
        vsti_optional: *mut NleVst3PluginHandle,
        out_interleaved_stereo: *mut f32,
        frame_count: usize,
    ) -> NleStatus;

    pub fn nle_midi_bounce_clip_wav(
        handle: *mut NleMidiEngineHandle,
        notes: *const NleMidiNote,
        note_count: usize,
        cc_events: *const NleMidiCcEvent,
        cc_count: usize,
        bend_events: *const NleMidiPitchBendEvent,
        bend_count: usize,
        tempo_changes: *const NleTempoChange,
        tempo_count: usize,
        vsti_optional: *mut NleVst3PluginHandle,
        frame_count: usize,
        output_wav_path_utf8: *const c_char,
    ) -> NleStatus;

    pub fn nle_audio_has_pocketfft() -> u32;
    pub fn nle_audio_render_spectrogram_rgba8(
        interleaved_pcm: *const f32,
        frame_count: usize,
        channels: u32,
        fft_size: u32,
        hop_size: u32,
        out_width: u32,
        out_height: u32,
        out_rgba: *mut u8,
    ) -> NleStatus;
    pub fn nle_audio_capture_noise_print(
        noise_pcm: *const f32,
        frame_count: usize,
        channels: u32,
        fft_size: u32,
        out_profile: *mut f32,
        profile_len: usize,
    ) -> NleStatus;
    pub fn nle_audio_spectral_denoise(
        in_pcm: *const f32,
        out_pcm: *mut f32,
        frame_count: usize,
        channels: u32,
        fft_size: u32,
        noise_profile: *const f32,
        profile_len: usize,
        reduction_strength: f32,
    ) -> NleStatus;
    pub fn nle_audio_spectral_attenuate_region(
        in_pcm: *const f32,
        out_pcm: *mut f32,
        frame_count: usize,
        sample_rate: u32,
        channels: u32,
        fft_size: u32,
        region: *const NleSpectralRegion,
    ) -> NleStatus;
    pub fn nle_audio_measure_loudness(
        interleaved_pcm: *const f32,
        frame_count: usize,
        sample_rate: u32,
        channels: u32,
        out_metrics: *mut NleLoudnessMetrics,
    ) -> NleStatus;

    pub fn nle_raster_create(
        width: u32,
        height: u32,
        out_handle: *mut *mut NleRasterDocHandle,
    ) -> NleStatus;
    pub fn nle_raster_destroy(handle: *mut NleRasterDocHandle);
    pub fn nle_raster_width(handle: *const NleRasterDocHandle) -> u32;
    pub fn nle_raster_height(handle: *const NleRasterDocHandle) -> u32;
    pub fn nle_raster_layer_count(handle: *const NleRasterDocHandle) -> usize;
    pub fn nle_raster_allocated_tiles(handle: *const NleRasterDocHandle) -> usize;
    pub fn nle_raster_add_layer(
        handle: *mut NleRasterDocHandle,
        name_utf8: *const c_char,
        out_layer_index: *mut u32,
    ) -> NleStatus;
    pub fn nle_raster_remove_layer(handle: *mut NleRasterDocHandle, layer_index: u32) -> NleStatus;
    pub fn nle_raster_set_layer_props(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        visible: u32,
        opacity: f32,
        blend_mode: NleRasterBlendMode,
    ) -> NleStatus;
    pub fn nle_raster_get_layer_info(
        handle: *const NleRasterDocHandle,
        layer_index: u32,
        out_info: *mut NleRasterLayerInfo,
    ) -> NleStatus;
    pub fn nle_raster_fill_layer_solid(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    ) -> NleStatus;
    pub fn nle_raster_paint_stroke(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        stroke: *const NleBrushStroke,
    ) -> NleStatus;
    pub fn nle_raster_undo(handle: *mut NleRasterDocHandle) -> u32;
    pub fn nle_raster_redo(handle: *mut NleRasterDocHandle) -> u32;
    pub fn nle_raster_composite(handle: *mut NleRasterDocHandle) -> NleStatus;
    pub fn nle_raster_composite_data(handle: *const NleRasterDocHandle) -> *const u8;
    pub fn nle_raster_composite_len(handle: *const NleRasterDocHandle) -> usize;
    pub fn nle_raster_export_png(
        handle: *mut NleRasterDocHandle,
        output_png_path_utf8: *const c_char,
    ) -> NleStatus;
    pub fn nle_raster_export_psd(
        handle: *mut NleRasterDocHandle,
        output_psd_path_utf8: *const c_char,
    ) -> NleStatus;
    pub fn nle_raster_import_psd(
        input_psd_path_utf8: *const c_char,
        out_handle: *mut *mut NleRasterDocHandle,
    ) -> NleStatus;
    pub fn nle_raster_has_stb_image() -> u32;
    pub fn nle_raster_import_image(
        input_path_utf8: *const c_char,
        out_handle: *mut *mut NleRasterDocHandle,
    ) -> NleStatus;
    pub fn nle_raster_adjust_layer_color(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        brightness: f32,
        contrast: f32,
        saturation: f32,
    ) -> NleStatus;
    pub fn nle_raster_move_layer(
        handle: *mut NleRasterDocHandle,
        from_index: u32,
        to_index: u32,
    ) -> NleStatus;
    pub fn nle_raster_duplicate_layer(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        out_new_index: *mut u32,
    ) -> NleStatus;
    pub fn nle_raster_fill_rect(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    ) -> NleStatus;
    pub fn nle_audio_decode_wav_file(
        input_wav_path_utf8: *const c_char,
        out_interleaved_stereo: *mut f32,
        max_frames: usize,
        out_frames_read: *mut usize,
        out_sample_rate: *mut u32,
    ) -> NleStatus;
    pub fn nle_audio_export_wav_file(
        output_wav_path_utf8: *const c_char,
        interleaved_pcm: *const f32,
        frame_count: usize,
        sample_rate: u32,
        channels: u32,
    ) -> NleStatus;
    pub fn nle_apply_color_grade_rgba8(
        params: *const NleColorGradeParams,
        rgba: *mut u8,
        width: u32,
        height: u32,
    ) -> NleStatus;
    pub fn nle_composite_overlay_rgba8(
        dst_rgba: *mut u8,
        dst_width: u32,
        dst_height: u32,
        src_rgba: *const u8,
        src_width: u32,
        src_height: u32,
        opacity: f32,
    ) -> NleStatus;

    /* ==================== Wave-3: Media Encoder Queue ==================== */
    pub fn nle_encoder_probe_capabilities(out_caps: *mut NleEncoderCapabilities) -> NleStatus;
    pub fn nle_encoder_queue_create(
        max_concurrency: u32,
        out_handle: *mut *mut NleEncoderQueueHandle,
    ) -> NleStatus;
    pub fn nle_encoder_queue_destroy(handle: *mut NleEncoderQueueHandle);
    pub fn nle_encoder_queue_set_concurrency(
        handle: *mut NleEncoderQueueHandle,
        max_concurrency: u32,
    ) -> NleStatus;
    pub fn nle_encoder_queue_submit(
        handle: *mut NleEncoderQueueHandle,
        config: *const NleEncoderJobConfig,
        out_job_id: *mut u64,
    ) -> NleStatus;
    pub fn nle_encoder_queue_submit_frames(
        handle: *mut NleEncoderQueueHandle,
        config: *const NleEncoderJobConfig,
        rgba_frames: *const *const u8,
        frame_count: u32,
        src_width: u32,
        src_height: u32,
        interleaved_stereo_pcm: *const f32,
        audio_frames: usize,
        out_job_id: *mut u64,
    ) -> NleStatus;
    pub fn nle_encoder_queue_start(handle: *mut NleEncoderQueueHandle) -> NleStatus;
    pub fn nle_encoder_queue_pause_all(handle: *mut NleEncoderQueueHandle) -> NleStatus;
    pub fn nle_encoder_queue_resume_all(handle: *mut NleEncoderQueueHandle) -> NleStatus;
    pub fn nle_encoder_queue_pause_job(
        handle: *mut NleEncoderQueueHandle,
        job_id: u64,
    ) -> NleStatus;
    pub fn nle_encoder_queue_resume_job(
        handle: *mut NleEncoderQueueHandle,
        job_id: u64,
    ) -> NleStatus;
    pub fn nle_encoder_queue_cancel_job(
        handle: *mut NleEncoderQueueHandle,
        job_id: u64,
    ) -> NleStatus;
    pub fn nle_encoder_queue_retry_job(
        handle: *mut NleEncoderQueueHandle,
        job_id: u64,
    ) -> NleStatus;
    pub fn nle_encoder_queue_move_job(
        handle: *mut NleEncoderQueueHandle,
        job_id: u64,
        target_index: u32,
    ) -> NleStatus;
    pub fn nle_encoder_queue_clear_finished(handle: *mut NleEncoderQueueHandle) -> NleStatus;
    pub fn nle_encoder_queue_get_job_telemetry(
        handle: *const NleEncoderQueueHandle,
        job_id: u64,
        out_tel: *mut NleEncoderJobTelemetry,
    ) -> NleStatus;
    pub fn nle_encoder_queue_snapshot(
        handle: *const NleEncoderQueueHandle,
        out_items: *mut NleEncoderJobTelemetry,
        max_items: usize,
        out_count: *mut usize,
    ) -> NleStatus;

    /* ==================== S16: Adobe Creative Suite Interop ==================== */
    pub fn nle_interop_has_pugixml() -> u32;
    pub fn nle_interop_has_miniz() -> u32;
    pub fn nle_interop_psd_import(
        input_psd_path_utf8: *const c_char,
        out_handle: *mut *mut NleRasterDocHandle,
        report_json_buf: *mut c_char,
        report_json_cap: usize,
    ) -> NleStatus;
    pub fn nle_interop_psd_export(
        handle: *mut NleRasterDocHandle,
        output_psd_path_utf8: *const c_char,
        report_json_buf: *mut c_char,
        report_json_cap: usize,
    ) -> NleStatus;
    pub fn nle_interop_fcp7_xml_import(
        input_xml_path_utf8: *const c_char,
        timeline_json_buf: *mut c_char,
        timeline_json_cap: usize,
        report_json_buf: *mut c_char,
        report_json_cap: usize,
    ) -> NleStatus;
    pub fn nle_interop_fcp7_xml_export(
        timeline_json_utf8: *const c_char,
        output_xml_path_utf8: *const c_char,
        report_json_buf: *mut c_char,
        report_json_cap: usize,
    ) -> NleStatus;
    pub fn nle_interop_edl_import(
        input_edl_path_utf8: *const c_char,
        timeline_json_buf: *mut c_char,
        timeline_json_cap: usize,
        report_json_buf: *mut c_char,
        report_json_cap: usize,
    ) -> NleStatus;
    pub fn nle_interop_edl_export(
        timeline_json_utf8: *const c_char,
        output_edl_path_utf8: *const c_char,
        report_json_buf: *mut c_char,
        report_json_cap: usize,
    ) -> NleStatus;
    pub fn nle_interop_prproj_import(
        input_prproj_path_utf8: *const c_char,
        timeline_json_buf: *mut c_char,
        timeline_json_cap: usize,
        report_json_buf: *mut c_char,
        report_json_cap: usize,
    ) -> NleStatus;
    pub fn nle_interop_sesx_import(
        input_sesx_path_utf8: *const c_char,
        session_json_buf: *mut c_char,
        session_json_cap: usize,
        report_json_buf: *mut c_char,
        report_json_cap: usize,
    ) -> NleStatus;
    pub fn nle_interop_sesx_export(
        session_json_utf8: *const c_char,
        output_sesx_path_utf8: *const c_char,
        report_json_buf: *mut c_char,
        report_json_cap: usize,
    ) -> NleStatus;
    pub fn nle_interop_bwf_wav_export(
        output_wav_path_utf8: *const c_char,
        interleaved_stereo: *const f32,
        frame_count: usize,
        sample_rate: u32,
        time_reference_samples: u64,
        description_utf8: *const c_char,
    ) -> NleStatus;
    pub fn nle_interop_epr_import(
        input_epr_path_utf8: *const c_char,
        preset_json_buf: *mut c_char,
        preset_json_cap: usize,
        report_json_buf: *mut c_char,
        report_json_cap: usize,
    ) -> NleStatus;

    /* ==================== S_ps_01 + S_ps_02: Extended Raster & Tools ABI ==================== */
    pub fn nle_raster_add_layer_ex(
        handle: *mut NleRasterDocHandle,
        name_utf8: *const c_char,
        kind: u32,
        parent_id: u32,
        out_layer_index: *mut u32,
    ) -> NleStatus;
    pub fn nle_raster_set_layer_ext(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        visible: u32,
        opacity: f32,
        fill_opacity: f32,
        blend_mode: NleRasterBlendMode,
        clip_to_below: u32,
        lock_transparent: u32,
        lock_position: u32,
        lock_all: u32,
    ) -> NleStatus;
    pub fn nle_raster_get_layer_ext_info(
        handle: *const NleRasterDocHandle,
        layer_index: u32,
        out_info: *mut NleRasterLayerExtInfo,
    ) -> NleStatus;
    pub fn nle_raster_set_adjustment(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        kind: u32,
        params: *const NleRasterAdjustmentParams,
    ) -> NleStatus;
    pub fn nle_raster_set_solid_fill(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    ) -> NleStatus;
    pub fn nle_raster_set_gradient_fill(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        r0: u8,
        g0: u8,
        b0: u8,
        a0: u8,
        r1: u8,
        g1: u8,
        b1: u8,
        a1: u8,
        radial: u32,
    ) -> NleStatus;
    pub fn nle_raster_set_text_layer(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        text_utf8: *const c_char,
        font_size_px: f32,
        pos_x: f32,
        pos_y: f32,
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    ) -> NleStatus;
    pub fn nle_raster_add_mask(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        default_white: u32,
    ) -> NleStatus;
    pub fn nle_raster_remove_mask(handle: *mut NleRasterDocHandle, layer_index: u32) -> NleStatus;
    pub fn nle_raster_composite_dirty(
        handle: *mut NleRasterDocHandle,
        out_composed_rect: *mut NleDirtyRect,
    ) -> NleStatus;
    pub fn nle_raster_compute_histogram(
        handle: *mut NleRasterDocHandle,
        out_hist: *mut NleRasterHistogram,
    ) -> NleStatus;
    pub fn nle_raster_export_image_format(
        handle: *mut NleRasterDocHandle,
        output_path_utf8: *const c_char,
        format: u32,
        quality_1_to_100: i32,
    ) -> NleStatus;
    pub fn nle_raster_history_count(handle: *const NleRasterDocHandle) -> usize;
    pub fn nle_raster_history_label(
        handle: *const NleRasterDocHandle,
        index: usize,
        out_buf: *mut c_char,
        buf_cap: usize,
    ) -> NleStatus;
    pub fn nle_raster_history_jump(
        handle: *mut NleRasterDocHandle,
        target_index: usize,
    ) -> NleStatus;
    pub fn nle_raster_stroke_begin(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        x: f32,
        y: f32,
        params: *const NleRasterToolParams,
    ) -> NleStatus;
    pub fn nle_raster_stroke_move(
        handle: *mut NleRasterDocHandle,
        x: f32,
        y: f32,
        pressure: f32,
    ) -> NleStatus;
    pub fn nle_raster_stroke_end(handle: *mut NleRasterDocHandle) -> NleStatus;
    pub fn nle_raster_flood_fill(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        x: u32,
        y: u32,
        r: u8,
        g: u8,
        b: u8,
        a: u8,
        tolerance: u8,
        contiguous: u32,
    ) -> NleStatus;
    pub fn nle_raster_apply_gradient(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        r0: u8,
        g0: u8,
        b0: u8,
        a0: u8,
        r1: u8,
        g1: u8,
        b1: u8,
        a1: u8,
        radial: u32,
    ) -> NleStatus;
    pub fn nle_raster_sample_color(
        handle: *const NleRasterDocHandle,
        x: u32,
        y: u32,
        sample_size_1_3_5: u32,
        out_rgba: *mut u8,
    ) -> NleStatus;
    pub fn nle_raster_select_rect(
        handle: *mut NleRasterDocHandle,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        op: u32,
    ) -> NleStatus;
    pub fn nle_raster_select_ellipse(
        handle: *mut NleRasterDocHandle,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        op: u32,
    ) -> NleStatus;
    pub fn nle_raster_select_lasso(
        handle: *mut NleRasterDocHandle,
        xy_pts: *const f32,
        pt_count: usize,
        op: u32,
    ) -> NleStatus;
    pub fn nle_raster_select_magic_wand(
        handle: *mut NleRasterDocHandle,
        seed_x: u32,
        seed_y: u32,
        tolerance: u8,
        contiguous: u32,
        op: u32,
    ) -> NleStatus;
    pub fn nle_raster_selection_modify(
        handle: *mut NleRasterDocHandle,
        feather_px: f32,
        expand_delta_px: i32,
        invert: u32,
        clear: u32,
    ) -> NleStatus;
    pub fn nle_raster_has_selection(handle: *const NleRasterDocHandle) -> u32;
    pub fn nle_raster_get_selection_contours(
        handle: *const NleRasterDocHandle,
        out_x0y0x1y1: *mut f32,
        max_segments: usize,
    ) -> usize;
    pub fn nle_raster_crop(
        handle: *mut NleRasterDocHandle,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
    ) -> NleStatus;
    pub fn nle_raster_resize_image(
        handle: *mut NleRasterDocHandle,
        new_w: u32,
        new_h: u32,
        interp_mode: u32,
    ) -> NleStatus;
    pub fn nle_raster_transform_layer(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        dx: f32,
        dy: f32,
        scale_x: f32,
        scale_y: f32,
        angle_deg: f32,
        flip_h: u32,
        flip_v: u32,
    ) -> NleStatus;
    pub fn nle_raster_filter_gaussian_blur(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        radius_px: f32,
    ) -> NleStatus;
    pub fn nle_raster_filter_motion_blur(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        angle_deg: f32,
        distance_px: f32,
    ) -> NleStatus;
    pub fn nle_raster_filter_usm_sharpen(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        amount: f32,
        radius_px: f32,
        threshold: f32,
    ) -> NleStatus;
    pub fn nle_raster_filter_high_pass(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        radius_px: f32,
    ) -> NleStatus;
    pub fn nle_raster_filter_denoise(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        strength: f32,
    ) -> NleStatus;
    pub fn nle_raster_filter_vignette(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        amount: f32,
        midpoint: f32,
    ) -> NleStatus;
    pub fn nle_raster_auto_subject_mask(
        handle: *mut NleRasterDocHandle,
        layer_index: u32,
        tolerance: f32,
        feather_px: f32,
    ) -> NleStatus;
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleBeatMarker {
    pub time_sec: f64,
    pub strength: f32,
    pub is_downbeat: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleSilenceRange {
    pub start_sec: f64,
    pub end_sec: f64,
}

extern "C" {
    pub fn nle_audio_detect_beats(
        interleaved_pcm: *const f32,
        frame_count: usize,
        channels: u32,
        sample_rate_hz: u32,
        out_beats: *mut NleBeatMarker,
        max_beats: usize,
        out_count: *mut usize,
        out_bpm: *mut f32,
    ) -> NleStatus;

    pub fn nle_audio_detect_silences(
        interleaved_pcm: *const f32,
        frame_count: usize,
        channels: u32,
        sample_rate_hz: u32,
        threshold_db: f32,
        min_silence_ms: f32,
        padding_ms: f32,
        out_ranges: *mut NleSilenceRange,
        max_ranges: usize,
        out_count: *mut usize,
    ) -> NleStatus;
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleFxParams {
    pub p0: f32,
    pub p1: f32,
    pub p2: f32,
    pub color_r: u8,
    pub color_g: u8,
    pub color_b: u8,
    pub invert_mask: u32,
}

extern "C" {
    pub fn nle_proc_apply_fx_rgba8(
        fx_kind: u32,
        params: *const NleFxParams,
        rgba: *mut u8,
        width: u32,
        height: u32,
    ) -> NleStatus;

    pub fn nle_proc_apply_transition_rgba8(
        transition_kind: u32,
        progress: f32,
        from_rgba: *const u8,
        to_rgba: *const u8,
        out_rgba: *mut u8,
        width: u32,
        height: u32,
    ) -> NleStatus;
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleDirtyRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub valid: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleRasterAdjustmentParams {
    pub brightness: f32,
    pub contrast: f32,
    pub levels_black: f32,
    pub levels_gamma: f32,
    pub levels_white: f32,
    pub hue_shift_deg: f32,
    pub saturation: f32,
    pub lightness: f32,
    pub balance_rgb: [f32; 3],
    pub curve_midtone: f32,
    pub lut_intensity: f32,
    pub lut_cube_path: [c_char; 256],
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleRasterLayerExtInfo {
    pub id: u32,
    pub parent_id: u32,
    pub name: [c_char; 128],
    pub kind: u32,
    pub visible: u32,
    pub opacity: f32,
    pub fill_opacity: f32,
    pub blend_mode: NleRasterBlendMode,
    pub has_mask: u32,
    pub clip_to_below: u32,
    pub lock_transparent: u32,
    pub lock_position: u32,
    pub lock_all: u32,
    pub allocated_tiles: u32,
    pub adjustment_kind: u32,
    pub text_utf8: [c_char; 256],
    pub font_size_px: f32,
    pub text_pos_x: f32,
    pub text_pos_y: f32,
    pub fill_rgba: [u8; 4],
    pub grad_rgba2: [u8; 4],
    pub grad_radial: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleRasterHistogram {
    pub r: [u32; 256],
    pub g: [u32; 256],
    pub b: [u32; 256],
    pub luma: [u32; 256],
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleRasterToolParams {
    pub tool: u32,
    pub size_px: f32,
    pub roundness: f32,
    pub hardness: f32,
    pub flow: f32,
    pub opacity: f32,
    pub spacing: f32,
    pub pressure: f32,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
    pub paint_mask: u32,
    pub clone_src_x: f32,
    pub clone_src_y: f32,
    pub clone_aligned: u32,
}

#[repr(C)]
pub struct NleEncoderQueueHandle {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NleEncoderVideoCodec {
    H264 = 0,
    Hevc = 1,
    ProRes422Proxy = 2,
    Dnxhd = 3,
    Vp9 = 4,
    Av1 = 5,
    Gif = 6,
    PngSequence = 7,
    None = 8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NleEncoderAudioCodec {
    Aac = 0,
    Flac = 1,
    PcmS24Le = 2,
    Opus = 3,
    Mp2 = 4,
    Mp3 = 5,
    None = 6,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NleEncoderRateControl {
    Vbr = 0,
    Cbr = 1,
    Crf = 2,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NleEncoderScaleMode {
    FitLetterbox = 0,
    FillCrop = 1,
    Stretch = 2,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NleEncoderJobState {
    Queued = 0,
    Running = 1,
    Paused = 2,
    Completed = 3,
    Failed = 4,
    Cancelled = 5,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleEncoderCodecCap {
    pub codec_name: [c_char; 32],
    pub family: [c_char; 16],
    pub is_hardware: u32,
    pub available: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleEncoderCapabilities {
    pub ffmpeg_enabled: u32,
    pub count: u32,
    pub codecs: [NleEncoderCodecCap; 24],
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleEncoderJobConfig {
    pub input_path_utf8: *const c_char,
    pub output_path_utf8: *const c_char,
    pub container_format: *const c_char,
    pub video_codec: NleEncoderVideoCodec,
    pub audio_codec: NleEncoderAudioCodec,
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub scale_mode: NleEncoderScaleMode,
    pub rate_control: NleEncoderRateControl,
    pub video_bitrate_kbps: u32,
    pub crf: u32,
    pub audio_sample_rate: u32,
    pub audio_channels: u32,
    pub audio_bitrate_kbps: u32,
    pub lut_cube_path_utf8: *const c_char,
    pub watermark_text_utf8: *const c_char,
    pub burn_timecode: u32,
    pub synthetic_frame_count: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NleEncoderJobTelemetry {
    pub job_id: u64,
    pub state: NleEncoderJobState,
    pub progress_pct: f32,
    pub fps: f32,
    pub speed_x: f32,
    pub elapsed_sec: f64,
    pub eta_sec: f64,
    pub output_bytes: u64,
    pub is_hardware: u32,
    pub _pad: u32,
    pub selected_encoder: [c_char; 32],
    pub error_message: [c_char; 192],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleTransformCompositeParams {
    pub pos_x: f32,
    pub pos_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation_deg: f32,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub crop_left: f32,
    pub crop_right: f32,
    pub crop_top: f32,
    pub crop_bottom: f32,
    pub opacity: f32,
    pub blend_mode: u32,
}

extern "C" {
    pub fn nle_proc_composite_transform_rgba8(
        src_rgba: *const u8,
        src_w: u32,
        src_h: u32,
        dst_rgba: *mut u8,
        dst_w: u32,
        dst_h: u32,
        params: *const NleTransformCompositeParams,
    ) -> NleStatus;
}

/* ==================== S_video_pro_enrich & S_audio_pro_enrich C11 ABI ==================== */

#[repr(C)]
#[derive(Debug, Clone)]
pub struct NleVideoScopesData {
    pub luma_waveform: [u32; 128 * 64],
    pub rgb_parade: [u32; 3 * 64 * 64],
    pub vectorscope: [u32; 64 * 64],
    pub histogram: [u32; 4 * 256],
}

impl Default for NleVideoScopesData {
    fn default() -> Self {
        Self {
            luma_waveform: [0; 128 * 64],
            rgb_parade: [0; 3 * 64 * 64],
            vectorscope: [0; 64 * 64],
            histogram: [0; 4 * 256],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleMotionVector {
    pub dx: f32,
    pub dy: f32,
    pub d_angle_deg: f32,
    pub confidence: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleAutoReframeResult {
    pub center_x: f32,
    pub center_y: f32,
    pub crop_w: u32,
    pub crop_h: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleTitleStyleParams {
    pub template_kind: u32,
    pub anim_kind: u32,
    pub anim_progress: f32,
    pub box_alpha: f32,
    pub bg_r: u8,
    pub bg_g: u8,
    pub bg_b: u8,
    pub accent_r: u8,
    pub accent_g: u8,
    pub accent_b: u8,
    pub _pad: [u8; 2],
}

#[repr(C)]
pub struct NleAudioProRackHandle {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleParamEqBand {
    pub enabled: u32,
    pub filter_type: u32,
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleAudioProRackParams {
    pub eq_bands: [NleParamEqBand; 8],
    pub comp_enabled: u32,
    pub comp_threshold_db: f32,
    pub comp_ratio: f32,
    pub comp_attack_ms: f32,
    pub comp_release_ms: f32,
    pub comp_makeup_db: f32,
    pub limiter_enabled: u32,
    pub limiter_ceiling_db: f32,
    pub deesser_enabled: u32,
    pub deesser_freq_hz: f32,
    pub deesser_threshold_db: f32,
    pub deesser_amount: f32,
    pub reverb_enabled: u32,
    pub reverb_room_size: f32,
    pub reverb_damping: f32,
    pub reverb_mix: f32,
    pub delay_enabled: u32,
    pub delay_time_ms: f32,
    pub delay_feedback: f32,
    pub delay_mix: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleAutomationPoint {
    pub time_sec: f64,
    pub value: f32,
}

extern "C" {
    pub fn nle_proc_compute_scopes_rgba8(
        rgba: *const u8,
        width: u32,
        height: u32,
        out_scopes: *mut NleVideoScopesData,
    ) -> NleStatus;

    pub fn nle_proc_estimate_motion_rgba8(
        prev_rgba: *const u8,
        curr_rgba: *const u8,
        width: u32,
        height: u32,
        out_motion: *mut NleMotionVector,
    ) -> NleStatus;

    pub fn nle_proc_stabilize_trajectory(
        raw_motions: *const NleMotionVector,
        frame_count: usize,
        smoothness: f32,
        max_zoom_pct: f32,
        out_corrections: *mut NleMotionVector,
        out_recommended_scale: *mut f32,
    ) -> NleStatus;

    pub fn nle_proc_auto_reframe_rgba8(
        rgba: *const u8,
        width: u32,
        height: u32,
        target_aspect: f32,
        out_reframe: *mut NleAutoReframeResult,
    ) -> NleStatus;

    pub fn nle_proc_render_title_overlay_rgba8(
        rgba: *mut u8,
        width: u32,
        height: u32,
        style: *const NleTitleStyleParams,
    ) -> NleStatus;

    pub fn nle_audio_pro_rack_create(
        sample_rate_hz: u32,
        channels: u32,
        out_handle: *mut *mut NleAudioProRackHandle,
    ) -> NleStatus;
    pub fn nle_audio_pro_rack_destroy(handle: *mut NleAudioProRackHandle);
    pub fn nle_audio_pro_rack_set_params(
        handle: *mut NleAudioProRackHandle,
        params: *const NleAudioProRackParams,
    ) -> NleStatus;
    pub fn nle_audio_pro_rack_process(
        handle: *mut NleAudioProRackHandle,
        interleaved_pcm: *mut f32,
        frame_count: usize,
    ) -> NleStatus;
    pub fn nle_audio_pro_rack_get_gr_db(handle: *const NleAudioProRackHandle) -> f32;

    pub fn nle_audio_eq_frequency_response(
        bands: *const NleParamEqBand,
        band_count: usize,
        sample_rate_hz: u32,
        freqs_hz: *const f32,
        out_mag_db: *mut f32,
        point_count: usize,
    ) -> NleStatus;

    pub fn nle_audio_apply_automation_gain_pan(
        interleaved_stereo_pcm: *mut f32,
        frame_count: usize,
        sample_rate_hz: u32,
        start_time_sec: f64,
        vol_db_points: *const NleAutomationPoint,
        vol_count: usize,
        pan_points: *const NleAutomationPoint,
        pan_count: usize,
    ) -> NleStatus;

    pub fn nle_audio_vocal_polish_and_normalize(
        interleaved_pcm: *mut f32,
        frame_count: usize,
        channels: u32,
        sample_rate_hz: u32,
        target_lufs: f32,
        out_measured_lufs: *mut f32,
    ) -> NleStatus;

    pub fn nle_audio_time_stretch_wsola(
        in_interleaved: *const f32,
        in_frames: usize,
        channels: u32,
        sample_rate_hz: u32,
        speed_ratio: f32,
        out_interleaved: *mut f32,
        max_out_frames: usize,
        out_frames: *mut usize,
    ) -> NleStatus;

    pub fn nle_audio_capture_start(handle: *mut NleAudioEngineHandle) -> NleStatus;
    pub fn nle_audio_capture_stop(handle: *mut NleAudioEngineHandle);
    pub fn nle_audio_capture_is_running(handle: *const NleAudioEngineHandle) -> u32;
    pub fn nle_audio_capture_read_pcm(
        handle: *mut NleAudioEngineHandle,
        out_interleaved: *mut f32,
        max_frames: usize,
    ) -> usize;
    pub fn nle_audio_capture_get_level_db(handle: *const NleAudioEngineHandle) -> f32;
}

/* ==================== Native Zero-FFmpeg MOV Demuxer & ProRes DCT ABI ==================== */

#[repr(C)]
pub struct NleNativeMovHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct NleProResDecoderHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct NleProResDctBuffer {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NleCodecKind {
    #[default]
    Unknown = 0,
    ProRes422Hq = 1,
    ProRes422 = 2,
    ProRes422Lt = 3,
    ProRes422Proxy = 4,
    ProRes4444 = 5,
    ProRes4444Xq = 6,
    H264 = 7,
    Hevc = 8,
    Aac = 9,
    Pcm = 10,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NleColorMatrix {
    Bt601 = 0,
    #[default]
    Bt709 = 1,
    Bt2020 = 2,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NleColorRange {
    Full = 0,
    #[default]
    Limited = 1,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NleNativeMovInfo {
    pub width: u32,
    pub height: u32,
    pub duration_ticks: i64,
    pub fps_num: u32,
    pub fps_den: u32,
    pub video_frame_count: u64,
    pub video_codec: NleCodecKind,
    pub video_fourcc: u32,
    pub color_matrix: NleColorMatrix,
    pub color_range: NleColorRange,
    pub audio_sample_rate: u32,
    pub audio_channels: u32,
    pub audio_codec: NleCodecKind,
    pub has_video: u32,
    pub has_audio: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NleMovSampleInfo {
    pub file_offset: u64,
    pub size_bytes: u32,
    pub is_keyframe: u32,
    pub pts_ticks: i64,
    pub dts_ticks: i64,
    pub duration_ticks: i64,
    pub sample_index: u64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NleProResDctInfo {
    pub width: u32,
    pub height: u32,
    pub mb_width: u32,
    pub mb_height: u32,
    pub slice_mb_width: u32,
    pub slice_count: u32,
    pub color_matrix: NleColorMatrix,
    pub color_range: NleColorRange,
    pub pts_ticks: i64,
    pub y_i16_len: usize,
    pub u_i16_len: usize,
    pub v_i16_len: usize,
    pub mb_count: usize,
    pub luma_qmat: [u8; 64],
    pub chroma_qmat: [u8; 64],
}

impl Default for NleProResDctInfo {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            mb_width: 0,
            mb_height: 0,
            slice_mb_width: 0,
            slice_count: 0,
            color_matrix: NleColorMatrix::default(),
            color_range: NleColorRange::default(),
            pts_ticks: 0,
            y_i16_len: 0,
            u_i16_len: 0,
            v_i16_len: 0,
            mb_count: 0,
            luma_qmat: [0; 64],
            chroma_qmat: [0; 64],
        }
    }
}

extern "C" {
    pub fn nle_mov_open(
        path_utf8: *const c_char,
        out_handle: *mut *mut NleNativeMovHandle,
    ) -> NleStatus;
    pub fn nle_mov_close(handle: *mut NleNativeMovHandle);
    pub fn nle_mov_probe(
        handle: *const NleNativeMovHandle,
        out_info: *mut NleNativeMovInfo,
    ) -> NleStatus;
    pub fn nle_mov_seek_pts(
        handle: *const NleNativeMovHandle,
        pts_ticks: i64,
        out_sample: *mut NleMovSampleInfo,
    ) -> NleStatus;
    pub fn nle_mov_get_sample_info(
        handle: *const NleNativeMovHandle,
        sample_index: u64,
        out_sample: *mut NleMovSampleInfo,
    ) -> NleStatus;
    pub fn nle_mov_read_sample(
        handle: *mut NleNativeMovHandle,
        sample_index: u64,
        out_buf: *mut u8,
        buf_cap: usize,
        out_bytes: *mut usize,
    ) -> NleStatus;

    pub fn nle_prores_decoder_create(
        worker_threads: u32,
        out_handle: *mut *mut NleProResDecoderHandle,
    ) -> NleStatus;
    pub fn nle_prores_decoder_destroy(handle: *mut NleProResDecoderHandle);
    pub fn nle_prores_decode_packet_dct(
        decoder: *mut NleProResDecoderHandle,
        packet_bytes: *const u8,
        packet_len: usize,
        pts_ticks: i64,
        fallback_matrix: NleColorMatrix,
        fallback_range: NleColorRange,
        out_dct: *mut *mut NleProResDctBuffer,
    ) -> NleStatus;

    pub fn nle_mov_extract_prores_dct_at_pts(
        mov: *mut NleNativeMovHandle,
        decoder: *mut NleProResDecoderHandle,
        pts_ticks: i64,
        out_dct: *mut *mut NleProResDctBuffer,
    ) -> NleStatus;
    pub fn nle_mov_extract_prores_dct_frame(
        mov: *mut NleNativeMovHandle,
        decoder: *mut NleProResDecoderHandle,
        frame_index: u64,
        out_dct: *mut *mut NleProResDctBuffer,
    ) -> NleStatus;

    pub fn nle_prores_dct_info(
        buf: *const NleProResDctBuffer,
        out_info: *mut NleProResDctInfo,
    ) -> NleStatus;
    pub fn nle_prores_dct_y_blocks(buf: *const NleProResDctBuffer) -> *const i16;
    pub fn nle_prores_dct_u_blocks(buf: *const NleProResDctBuffer) -> *const i16;
    pub fn nle_prores_dct_v_blocks(buf: *const NleProResDctBuffer) -> *const i16;
    pub fn nle_prores_dct_slice_qscales(
        buf: *const NleProResDctBuffer,
        out_count: *mut usize,
    ) -> *const u16;
    pub fn nle_prores_dct_mb_qscales(
        buf: *const NleProResDctBuffer,
        out_count: *mut usize,
    ) -> *const u16;
    pub fn nle_prores_dct_release(buf: *mut NleProResDctBuffer);
}

// ==================== Native Zero-FFmpeg OS Hardware Video/Audio Decoder ABI ====================

#[repr(C)]
pub struct NleNativeDecoderHandle {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleNativeMediaInfo {
    pub width: u32,
    pub height: u32,
    pub duration_ticks: i64,
    pub fps_num: u32,
    pub fps_den: u32,
    pub video_codec: NleCodecKind,
    pub audio_codec: NleCodecKind,
    pub audio_sample_rate: u32,
    pub audio_channels: u32,
    pub has_video: u32,
    pub has_audio: u32,
    pub is_hardware: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct NleNativeNv12Frame {
    pub width: u32,
    pub height: u32,
    pub pts_ticks: i64,
    pub is_hardware: u32,
    pub y_bytes: usize,
    pub uv_bytes: usize,
}

extern "C" {
    pub fn nle_native_decoder_is_available() -> u32;
    pub fn nle_native_decoder_open(
        path_utf8: *const std::os::raw::c_char,
        out_handle: *mut *mut NleNativeDecoderHandle,
    ) -> NleStatus;
    pub fn nle_native_decoder_close(handle: *mut NleNativeDecoderHandle);
    pub fn nle_native_decoder_probe(
        handle: *const NleNativeDecoderHandle,
        out_info: *mut NleNativeMediaInfo,
    ) -> NleStatus;
    pub fn nle_native_decoder_decode_nv12(
        handle: *mut NleNativeDecoderHandle,
        pts_ticks: i64,
        out_y: *mut u8,
        y_cap: usize,
        out_uv: *mut u8,
        uv_cap: usize,
        out_frame: *mut NleNativeNv12Frame,
    ) -> NleStatus;
    pub fn nle_native_decoder_decode_audio_f32(
        handle: *mut NleNativeDecoderHandle,
        start_pts_ticks: i64,
        out_pcm: *mut f32,
        max_frames: usize,
        out_frames: *mut usize,
        out_sample_rate: *mut u32,
        out_channels: *mut u32,
    ) -> NleStatus;
}
