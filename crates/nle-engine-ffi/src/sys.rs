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
}
