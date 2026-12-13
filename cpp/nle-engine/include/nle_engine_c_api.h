#ifndef NLE_ENGINE_C_API_H
#define NLE_ENGINE_C_API_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/**
 * Pure C ABI error codes returned by all nle-engine entry points.
 * C++ exceptions are strictly caught inside the library and never cross FFI.
 */
typedef enum NleStatus {
    NLE_OK = 0,
    NLE_ERR_INVALID_ARG = 1,
    NLE_ERR_OUT_OF_MEMORY = 2,
    NLE_ERR_IO = 3,
    NLE_ERR_UNSUPPORTED = 4,
    NLE_ERR_DECODE = 5,
    NLE_ERR_PARSE = 6,
    NLE_ERR_INTERNAL = 7
} NleStatus;

/** Opaque handles owned by C++20 nle-engine and released via matching destroy functions. */
typedef struct NleEngineHandle NleEngineHandle;
typedef struct NleFrameBuffer NleFrameBuffer;
typedef struct NleNv12FrameBuffer NleNv12FrameBuffer;
typedef struct NleAudioEngineHandle NleAudioEngineHandle;
typedef struct NleLutHandle NleLutHandle;
typedef struct NleVst3PluginHandle NleVst3PluginHandle;
typedef struct NleMidiEngineHandle NleMidiEngineHandle;
typedef struct NleRasterDocHandle NleRasterDocHandle;

/** Configuration for creating the core media/processing engine instance. */
typedef struct NleEngineConfig {
    /** Maximum LRU decoded video frame cache size in bytes (0 = default 256 MB). */
    size_t frame_cache_max_bytes;
    /** Number of decode worker threads (0 = FFmpeg auto thread count). */
    uint32_t decode_threads;
    /** Prefer hardware video decode (D3D11VA/NVDEC/VideoToolbox/VAAPI) when available (1 = yes). */
    uint32_t prefer_hw_decode;
} NleEngineConfig;

/** Media container/stream metadata probed from a file or synthetic URI. */
typedef struct NleMediaInfo {
    uint32_t width;
    uint32_t height;
    /** Duration in rational ticks (600,000 ticks = 1 second). */
    int64_t duration_ticks;
    uint32_t fps_num;
    uint32_t fps_den;
    uint32_t audio_sample_rate;
    uint32_t audio_channels;
    uint32_t has_video;
    uint32_t has_audio;
} NleMediaInfo;

/** Metadata describing a contiguous RGBA8 video frame buffer. */
typedef struct NleFrameInfo {
    uint32_t width;
    uint32_t height;
    uint32_t stride_bytes;
    int64_t pts_ticks;
    size_t byte_len;
} NleFrameInfo;

/** Metadata describing a tightly-packed NV12 (Y + interleaved UV) video frame buffer. */
typedef struct NleNv12FrameInfo {
    uint32_t width;
    uint32_t height;
    uint32_t y_stride;
    uint32_t uv_stride;
    /** 0 = BT.601, 1 = BT.709, 2 = BT.2020 */
    uint32_t color_matrix;
    /** 0 = Full range, 1 = Limited (studio/TV) range */
    uint32_t color_range;
    int64_t pts_ticks;
    size_t y_byte_len;
    size_t uv_byte_len;
} NleNv12FrameInfo;

/** Active media decoder backend telemetry (hardware vs software decode). */
typedef struct NleDecodeBackendInfo {
    /** 1 if hardware decode (e.g. D3D11VA/VideoToolbox/VAAPI) is active, 0 if software. */
    uint32_t is_hardware;
    /** Effective FFmpeg thread_count configured on the decoder (0 = auto). */
    uint32_t decode_threads;
    /** Null-terminated backend identifier (e.g. "d3d11va", "software", "synthetic", "none"). */
    char backend_name[64];
    /** Null-terminated codec name (e.g. "h264", "hevc", "prores", ""). */
    char codec_name[64];
} NleDecodeBackendInfo;

/** Single waveform peak bin (min, max, rms in [-1.0, 1.0]). */
typedef struct NlePeakBin {
    float min_sample;
    float max_sample;
    float rms;
} NlePeakBin;

/** Lock-free real-time audio DSP parameters. */
typedef struct NleDspParams {
    float gain_db;
    float limiter_ceiling;
    uint32_t muted;
} NleDspParams;

/** 2D point in normalized [0.0, 1.0] coordinates for Bezier mask curves. */
typedef struct NleVec2 {
    float x;
    float y;
} NleVec2;

/** Cubic Bezier control vertex (normalized [0.0, 1.0] coordinates). */
typedef struct NleBezierVertex {
    NleVec2 anchor;
    NleVec2 handle_in;
    NleVec2 handle_out;
} NleBezierVertex;

/** HSL Secondary color qualification & selective grading parameters. */
typedef struct NleHslSecondaryParams {
    float hue_center_deg;   /** Target hue in [0, 360) degrees */
    float hue_width_deg;    /** Half-width of hue selection in [1, 180] degrees */
    float sat_min;          /** Minimum saturation in [0, 1] */
    float sat_max;          /** Maximum saturation in [0, 1] */
    float lum_min;          /** Minimum luminance in [0, 1] */
    float lum_max;          /** Maximum luminance in [0, 1] */
    float softness;         /** Feather transition width in [0.01, 1.0] */
    float hue_shift_deg;    /** Hue rotation applied to qualified pixels [-180, 180] */
    float sat_scale;        /** Saturation multiplier [0, 3] */
    float lum_offset;       /** Luminance offset [-1, 1] */
    uint32_t show_mask;     /** 1 = visualize qualification matte as grayscale, 0 = normal */
} NleHslSecondaryParams;

/** Extended lock-free real-time audio DSP chain parameters (EQ + Compressor + Denoise + Limiter). */
typedef struct NleDspChainParams {
    float gain_db;
    float limiter_ceiling;
    uint32_t muted;
    float eq_low_db;          /** 120 Hz low-shelf gain in [-12, +12] dB */
    float eq_mid_db;          /** 1000 Hz peaking gain in [-12, +12] dB */
    float eq_high_db;         /** 8000 Hz high-shelf gain in [-12, +12] dB */
    float comp_threshold_db;  /** Compressor threshold in [-48, 0] dB */
    float comp_ratio;         /** Compressor ratio in [1.0, 20.0] (1.0 = bypass) */
    float denoise_floor_db;   /** Noise gate / expander floor in [-80, -10] dB */
    float denoise_strength;   /** Denoise attenuation strength in [0.0, 1.0] (0.0 = bypass) */
} NleDspChainParams;

/** Real-time stereo peak and RMS VU meter snapshot (linear [0.0, 1.0+]). */
typedef struct NleAudioMeterLevels {
    float peak_l;
    float peak_r;
    float rms_l;
    float rms_r;
} NleAudioMeterLevels;

/** Single audio stem descriptor for multi-track stereo mixing. */
typedef struct NleAudioMixTrack {
    const float* interleaved_pcm;
    size_t frame_count;
    float gain_db;
    float pan;         /** Constant-power pan in [-1.0 (L), +1.0 (R)] */
    uint32_t muted;
    uint32_t solo;
} NleAudioMixTrack;

/** Timestamped subtitle cue generated by offline Whisper / VAD speech engine. */
typedef struct NleSubtitleCue {
    int64_t start_ticks;
    int64_t end_ticks;
    char text[256];
} NleSubtitleCue;

/** Proxy transcoding parameters for 4K/8K low-latency editing workflows. */
typedef struct NleProxyConfig {
    uint32_t target_width;
    uint32_t target_height;
    uint32_t bitrate_kbps;
} NleProxyConfig;

/** Smart Matting / ONNX background-removal parameters. */
typedef struct NleSmartMatteParams {
    uint8_t key_r;
    uint8_t key_g;
    uint8_t key_b;
    uint8_t _pad;
    float threshold;
    float softness;
    uint32_t invert;
} NleSmartMatteParams;

/** Discovered VST3 audio plugin descriptor. */
typedef struct NleVst3PluginInfo {
    char name[128];
    char path[512];
    uint32_t is_builtin;
} NleVst3PluginInfo;

/** Tempo & time-signature marker on the 960 PPQ musical timeline. */
typedef struct NleTempoChange {
    int64_t tick;
    double bpm;
    uint32_t numerator;
    uint32_t denominator;
} NleTempoChange;

/** MIDI Note event on a 960 PPQ timeline. */
typedef struct NleMidiNote {
    int64_t start_tick;
    int64_t duration_tick;
    uint8_t pitch;
    uint8_t velocity;
    uint8_t channel;
    uint8_t _pad;
} NleMidiNote;

/** MIDI Control Change (CC) automation event. */
typedef struct NleMidiCcEvent {
    int64_t tick;
    uint8_t controller;
    uint8_t value;
    uint8_t channel;
    uint8_t _pad;
} NleMidiCcEvent;

/** MIDI 14-bit signed Pitch Bend event (value in [-8192, +8191]). */
typedef struct NleMidiPitchBendEvent {
    int64_t tick;
    int16_t value;
    uint8_t channel;
    uint8_t _pad;
} NleMidiPitchBendEvent;

/** Sample-accurate real-time MIDI message for PolySynth, SoundFont, and VSTi routing. */
typedef struct NleMidiRealtimeEvent {
    uint32_t sample_offset;
    uint8_t status;
    uint8_t data1;
    uint8_t data2;
    uint8_t _pad;
} NleMidiRealtimeEvent;

/** Built-in PolySynth oscillator waveform selector. */
typedef enum NleMidiOscWaveform {
    NLE_MIDI_OSC_SINE = 0,
    NLE_MIDI_OSC_SAW = 1,
    NLE_MIDI_OSC_SQUARE = 2,
    NLE_MIDI_OSC_TRIANGLE = 3
} NleMidiOscWaveform;

/** Active MIDI synthesis engine mode. */
typedef enum NleMidiSynthMode {
    NLE_MIDI_SYNTH_POLYSYNTH = 0,
    NLE_MIDI_SYNTH_SOUNDFONT = 1,
    NLE_MIDI_SYNTH_VSTI = 2
} NleMidiSynthMode;

/** Real-time 64-voice PolySynth parameters. */
typedef struct NlePolySynthParams {
    uint32_t waveform;
    float attack_sec;
    float decay_sec;
    float sustain_level;
    float release_sec;
    float filter_cutoff_hz;
    float filter_resonance;
    float master_gain;
} NlePolySynthParams;

/** Enumerated hardware MIDI input device descriptor. */
typedef struct NleMidiDeviceInfo {
    uint32_t device_index;
    char name[128];
} NleMidiDeviceInfo;

/** Multi-track Video + Audio/MIDI FFmpeg export configuration. */
typedef struct NleMediaExportConfig {
    uint32_t width;
    uint32_t height;
    uint32_t fps_num;
    uint32_t fps_den;
    uint32_t video_bitrate_kbps;
    uint32_t audio_sample_rate;
    uint32_t audio_channels;
    uint32_t audio_bitrate_kbps;
} NleMediaExportConfig;

/** EBU R128 / ITU-R BS.1770-4 Loudness and True Peak metrics. */
typedef struct NleLoudnessMetrics {
    float momentary_lufs;
    float short_term_lufs;
    float integrated_lufs;
    float true_peak_dbtp;
} NleLoudnessMetrics;

/** Rectangular time-frequency selection on the STFT spectrogram for spectral repair. */
typedef struct NleSpectralRegion {
    size_t start_frame;
    size_t end_frame;
    float min_freq_hz;
    float max_freq_hz;
    float attenuation_db;
} NleSpectralRegion;

/** PS Sparse Tile Layer blend modes (12 Photoshop standard modes). */
typedef enum NleRasterBlendMode {
    NLE_RASTER_BLEND_NORMAL = 0,
    NLE_RASTER_BLEND_MULTIPLY = 1,
    NLE_RASTER_BLEND_SCREEN = 2,
    NLE_RASTER_BLEND_OVERLAY = 3,
    NLE_RASTER_BLEND_ADD = 4,
    NLE_RASTER_BLEND_SOFT_LIGHT = 5,
    NLE_RASTER_BLEND_HARD_LIGHT = 6,
    NLE_RASTER_BLEND_DARKEN = 7,
    NLE_RASTER_BLEND_LIGHTEN = 8,
    NLE_RASTER_BLEND_COLOR_DODGE = 9,
    NLE_RASTER_BLEND_COLOR_BURN = 10,
    NLE_RASTER_BLEND_DIFFERENCE = 11
} NleRasterBlendMode;

typedef enum NleRasterLayerKind {
    NLE_RASTER_LAYER_RASTER = 0,
    NLE_RASTER_LAYER_GROUP = 1,
    NLE_RASTER_LAYER_SOLID_FILL = 2,
    NLE_RASTER_LAYER_GRADIENT_FILL = 3,
    NLE_RASTER_LAYER_TEXT = 4,
    NLE_RASTER_LAYER_ADJUSTMENT = 5
} NleRasterLayerKind;

typedef enum NleRasterAdjustmentKind {
    NLE_RASTER_ADJ_BRIGHTNESS_CONTRAST = 0,
    NLE_RASTER_ADJ_LEVELS = 1,
    NLE_RASTER_ADJ_CURVES = 2,
    NLE_RASTER_ADJ_HUE_SATURATION = 3,
    NLE_RASTER_ADJ_COLOR_BALANCE = 4,
    NLE_RASTER_ADJ_BLACK_WHITE = 5,
    NLE_RASTER_ADJ_LUT3D = 6
} NleRasterAdjustmentKind;

typedef enum NleRasterImageFormat {
    NLE_RASTER_IMG_PNG = 0,
    NLE_RASTER_IMG_JPEG = 1,
    NLE_RASTER_IMG_BMP = 2,
    NLE_RASTER_IMG_TGA = 3
} NleRasterImageFormat;

typedef struct NleRasterAdjustmentParams {
    float brightness;      /* -1.0 .. 1.0 */
    float contrast;        /* -1.0 .. 1.0 */
    float levels_black;    /* 0.0 .. 0.95 */
    float levels_gamma;    /* 0.1 .. 4.0 */
    float levels_white;    /* 0.05 .. 1.0 */
    float hue_shift_deg;   /* -180.0 .. 180.0 */
    float saturation;      /* -1.0 .. 1.0 */
    float lightness;       /* -1.0 .. 1.0 */
    float balance_rgb[3];  /* -1.0 .. 1.0 */
    float curve_midtone;   /* -0.5 .. 0.5 */
    float lut_intensity;   /* 0.0 .. 1.0 */
    char lut_cube_path[256];
} NleRasterAdjustmentParams;

typedef struct NleDirtyRect {
    uint32_t x;
    uint32_t y;
    uint32_t width;
    uint32_t height;
    uint32_t valid;
} NleDirtyRect;

typedef struct NleRasterLayerExtInfo {
    uint32_t id;
    uint32_t parent_id;
    char name[128];
    NleRasterLayerKind kind;
    uint32_t visible;
    float opacity;
    float fill_opacity;
    NleRasterBlendMode blend_mode;
    uint32_t has_mask;
    uint32_t clip_to_below;
    uint32_t lock_transparent;
    uint32_t lock_position;
    uint32_t lock_all;
    uint32_t allocated_tiles;
    NleRasterAdjustmentKind adjustment_kind;
    char text_utf8[256];
    float font_size_px;
    float text_pos_x;
    float text_pos_y;
    uint8_t fill_rgba[4];
    uint8_t grad_rgba2[4];
    uint32_t grad_radial;
} NleRasterLayerExtInfo;

typedef struct NleRasterHistogram {
    uint32_t r[256];
    uint32_t g[256];
    uint32_t b[256];
    uint32_t luma[256];
} NleRasterHistogram;

/** Brush / mask stroke descriptor for the 256x256 CoW sparse tile engine. */
typedef struct NleBrushStroke {
    float x0;
    float y0;
    float x1;
    float y1;
    float radius_px;
    float hardness;
    uint8_t r;
    uint8_t g;
    uint8_t b;
    uint8_t a;
    uint32_t eraser;
    uint32_t paint_mask;
} NleBrushStroke;

/** Metadata for a single sparse tile raster layer. */
typedef struct NleRasterLayerInfo {
    uint32_t id;
    char name[128];
    uint32_t visible;
    float opacity;
    NleRasterBlendMode blend_mode;
    uint32_t has_mask;
    uint32_t allocated_tiles;
} NleRasterLayerInfo;

/** Primary color grade + opacity parameters applied in-place by C++20 engine. */
typedef struct NleColorGradeParams {
    float lift[3];
    float gamma[3];
    float gain[3];
    float saturation;
    float temperature;
    float opacity;
} NleColorGradeParams;

/* ==================== Lifecycle & Capabilities ==================== */

void nle_engine_version(uint32_t* major, uint32_t* minor, uint32_t* patch);

/** Returns 1 if FFmpeg native C API backend was compiled in, 0 otherwise. */
uint32_t nle_engine_has_ffmpeg(void);

NleStatus nle_engine_create(const NleEngineConfig* config, NleEngineHandle** out_handle);
void nle_engine_destroy(NleEngineHandle* handle);

/* ==================== Media Decode, Cache & Frame Extraction ==================== */

NleStatus nle_media_probe(
    NleEngineHandle* handle,
    const char* path_utf8,
    NleMediaInfo* out_info
);

/**
 * Decodes (or retrieves from LRU cache) a frame at `pts_ticks` as contiguous RGBA8.
 * Caller owns `*out_frame` and MUST release it with `nle_frame_buffer_release`.
 */
NleStatus nle_media_decode_frame_rgba8(
    NleEngineHandle* handle,
    const char* path_utf8,
    int64_t pts_ticks,
    NleFrameBuffer** out_frame
);

const uint8_t* nle_frame_buffer_data(const NleFrameBuffer* frame);
NleStatus nle_frame_buffer_info(const NleFrameBuffer* frame, NleFrameInfo* out_info);
void nle_frame_buffer_release(NleFrameBuffer* frame);

/**
 * Decodes (or retrieves from LRU cache) a frame at `pts_ticks` directly as tightly-packed
 * NV12 (Y + interleaved UV planes), bypassing CPU RGBA conversion.
 * Caller owns `*out_frame` and MUST release it with `nle_nv12_frame_buffer_release`.
 */
NleStatus nle_media_decode_frame_nv12(
    NleEngineHandle* handle,
    const char* path_utf8,
    int64_t pts_ticks,
    NleNv12FrameBuffer** out_frame
);

const uint8_t* nle_nv12_frame_buffer_y_data(const NleNv12FrameBuffer* frame);
const uint8_t* nle_nv12_frame_buffer_uv_data(const NleNv12FrameBuffer* frame);
NleStatus nle_nv12_frame_buffer_info(const NleNv12FrameBuffer* frame, NleNv12FrameInfo* out_info);
void nle_nv12_frame_buffer_release(NleNv12FrameBuffer* frame);

/**
 * Queries the active decode backend telemetry for `path_utf8` (or the most recently used
 * decoder session when `path_utf8` is NULL or empty).
 */
NleStatus nle_media_decode_backend_info(
    const NleEngineHandle* handle,
    const char* path_utf8,
    NleDecodeBackendInfo* out_info
);

/** Returns current LRU frame cache hit count (for diagnostics/tests). */
uint64_t nle_media_cache_hits(const NleEngineHandle* handle);

/** Returns current LRU frame cache entry count. */
size_t nle_media_cache_entries(const NleEngineHandle* handle);

/** Clears all cached decoded video frames. */
void nle_media_cache_clear(NleEngineHandle* handle);

/**
 * Extracts a single decoded frame at `pts_ticks` to a binary PPM (P6) file on disk
 * (zero external image-encoder dependencies; used for frame inspection / AI I2V pipelines).
 */
NleStatus nle_media_extract_frame_ppm(
    NleEngineHandle* handle,
    const char* media_path_utf8,
    int64_t pts_ticks,
    const char* output_ppm_path_utf8
);

/**
 * Generates a lower-resolution proxy media descriptor/file for smooth 4K/8K timeline scrubbing.
 * Writes the resolved proxy URI/path into `out_proxy_uri` (null-terminated).
 */
NleStatus nle_media_generate_proxy(
    NleEngineHandle* handle,
    const char* source_path_utf8,
    const char* output_dir_utf8,
    const NleProxyConfig* config,
    char* out_proxy_uri,
    size_t out_proxy_uri_cap
);

/* ==================== Real-Time 48kHz Audio Engine ==================== */

NleStatus nle_audio_create(
    uint32_t sample_rate,
    uint32_t channels,
    size_t ring_capacity_frames,
    NleAudioEngineHandle** out_handle
);
void nle_audio_destroy(NleAudioEngineHandle* handle);

/** Master Audio Clock read (lock-free atomic acquire). */
uint64_t nle_audio_clock_samples(const NleAudioEngineHandle* handle);
double nle_audio_clock_seconds(const NleAudioEngineHandle* handle);
void nle_audio_clock_reset(NleAudioEngineHandle* handle, uint64_t sample_pos);

/** Lock-free update of real-time DSP parameters (gain dB, limiter ceiling, mute). */
NleStatus nle_audio_set_dsp(NleAudioEngineHandle* handle, const NleDspParams* params);

/** Lock-free update of full DSP chain (3-band EQ, compressor, denoiser, gain, limiter). */
NleStatus nle_audio_set_dsp_chain(NleAudioEngineHandle* handle, const NleDspChainParams* params);

/** Lock-free atomic read of latest rendered stereo peak/RMS VU meter levels. */
NleStatus nle_audio_get_meter_levels(
    const NleAudioEngineHandle* handle,
    NleAudioMeterLevels* out_levels
);

/**
 * Multi-track stereo mixer: mixes `track_count` interleaved stereo stems with per-track
 * gain dB, constant-power pan, mute, and solo rules into `out_interleaved_stereo`.
 */
NleStatus nle_audio_mix_tracks(
    const NleAudioMixTrack* tracks,
    size_t track_count,
    float* out_interleaved_stereo,
    size_t frame_count
);

/**
 * Producer side: pushes interleaved f32 PCM frames into the lock-free SPSC ring buffer.
 * Writes actual pushed frame count into `*out_written`.
 */
NleStatus nle_audio_push_pcm(
    NleAudioEngineHandle* handle,
    const float* interleaved_pcm,
    size_t frame_count,
    size_t* out_written
);

/**
 * Real-time consumer path (safe inside miniaudio callback):
 * Zero heap allocations, zero locks. Drains PCM from ring buffer, applies DSP chain
 * (gain + soft limiter), fills underruns with silence, and advances Master Audio Clock.
 */
NleStatus nle_audio_render_mix(
    NleAudioEngineHandle* handle,
    float* out_interleaved_pcm,
    size_t frame_count
);

/** Returns 1 if miniaudio live playback backend was compiled in, 0 otherwise. */
uint32_t nle_audio_has_miniaudio(void);

/**
 * Starts the real-time miniaudio playback device pulling from `handle` via lock-free `render_mix`.
 * Returns NLE_ERR_UNSUPPORTED if compiled without miniaudio, or NLE_ERR_IO if no playback device opens.
 * Idempotent: returns NLE_OK if already running.
 */
NleStatus nle_audio_device_start(NleAudioEngineHandle* handle);

/** Stops and uninitializes the miniaudio playback device (safe to call if stopped or NULL). */
void nle_audio_device_stop(NleAudioEngineHandle* handle);

/** Returns 1 if the miniaudio playback device is currently active, 0 otherwise. */
uint32_t nle_audio_device_is_running(const NleAudioEngineHandle* handle);

/** Computes downsampled `.peak` waveform bins from interleaved f32 PCM. */
NleStatus nle_audio_compute_peaks(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    size_t frames_per_bin,
    NlePeakBin* out_bins,
    size_t max_bins,
    size_t* out_bin_count
);

/* ==================== Image Processing, 3D LUT & Masks ==================== */

NleStatus nle_lut_load_cube_memory(
    const char* cube_text,
    size_t text_len,
    NleLutHandle** out_lut
);
void nle_lut_destroy(NleLutHandle* lut);
uint32_t nle_lut_grid_size(const NleLutHandle* lut);

/** Applies a 3D `.cube` LUT via trilinear interpolation in-place on an RGBA8 image. */
NleStatus nle_lut_apply_rgba8_inplace(
    const NleLutHandle* lut,
    uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    float intensity
);

/** Converts BT.709 limited-range NV12 (Y + interleaved UV) to RGBA8. */
NleStatus nle_proc_nv12_to_rgba8(
    const uint8_t* y_plane,
    uint32_t y_stride,
    const uint8_t* uv_plane,
    uint32_t uv_stride,
    uint32_t width,
    uint32_t height,
    uint8_t* out_rgba,
    uint32_t out_stride
);

/**
 * Rasterizes a closed polygon / flattened Bezier mask (normalized [0, 1] vertices)
 * into an 8-bit alpha mask buffer (width * height bytes; 255 inside, 0 outside).
 */
NleStatus nle_proc_rasterize_polygon_mask(
    const NleVec2* vertices,
    size_t vertex_count,
    uint32_t width,
    uint32_t height,
    uint8_t* out_alpha_mask
);

/** Applies HSL secondary color qualification & selective grading in-place on RGBA8. */
NleStatus nle_proc_apply_hsl_secondary_rgba8(
    const NleHslSecondaryParams* params,
    uint8_t* rgba,
    uint32_t width,
    uint32_t height
);

/**
 * Flattens a closed cubic Bezier path, rasterizes to an 8-bit alpha mask, applies separable
 * box-blur feathering (`feather_px`), and optionally inverts (`invert != 0`).
 */
NleStatus nle_proc_rasterize_bezier_mask(
    const NleBezierVertex* vertices,
    size_t vertex_count,
    uint32_t width,
    uint32_t height,
    float feather_px,
    uint32_t invert,
    uint8_t* out_alpha_mask
);

/** Multiplies an RGBA8 frame's alpha/RGB visibility by an 8-bit mask buffer in-place. */
NleStatus nle_proc_apply_mask_rgba8(
    uint8_t* rgba,
    const uint8_t* alpha_mask,
    uint32_t width,
    uint32_t height
);

/**
 * Tracks a normalized 2D point from `prev_rgba` to `curr_rgba` via SAD luminance block matching.
 * Outputs updated normalized position and match confidence in [0.0, 1.0].
 */
NleStatus nle_proc_track_patch_rgba8(
    const uint8_t* prev_rgba,
    const uint8_t* curr_rgba,
    uint32_t width,
    uint32_t height,
    NleVec2 prev_center,
    uint32_t patch_radius_px,
    uint32_t search_radius_px,
    NleVec2* out_next_center,
    float* out_confidence
);

/* ==================== Offline Speech-to-Subtitle (Whisper / VAD) ==================== */

/** Returns 1 if whisper.cpp C library was compiled in, 0 otherwise (VAD segmenter fallback active). */
uint32_t nle_subtitle_has_whisper(void);

/**
 * Transcribes mono/interleaved f32 PCM into timestamped subtitle cues.
 * Uses native `whisper.cpp` when compiled in and `model_path_utf8` is provided; otherwise runs
 * deterministic offline VAD speech-activity segmentation.
 */
NleStatus nle_subtitle_transcribe_pcm(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    const char* model_path_utf8,
    NleSubtitleCue* out_cues,
    size_t max_cues,
    size_t* out_cue_count
);

/* ==================== ONNX Smart Matting & VST3 Audio Host ==================== */

/** Returns 1 if ONNX Runtime C++ SDK was compiled in, 0 otherwise (fast chroma/edge matte active). */
uint32_t nle_matting_has_onnxruntime(void);

NleStatus nle_proc_smart_matte_rgba8(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    const char* model_path_utf8,
    const NleSmartMatteParams* params,
    uint8_t* out_alpha_mask
);

NleStatus nle_vst3_scan_directory(
    const char* dir_utf8,
    NleVst3PluginInfo* out_plugins,
    size_t max_plugins,
    size_t* out_count
);

NleStatus nle_vst3_load_plugin(
    const char* plugin_path_utf8,
    NleVst3PluginHandle** out_handle
);
void nle_vst3_unload_plugin(NleVst3PluginHandle* handle);
uint32_t nle_vst3_param_count(const NleVst3PluginHandle* handle);
NleStatus nle_vst3_set_param(NleVst3PluginHandle* handle, uint32_t index, float normalized_value);
NleStatus nle_vst3_get_param(const NleVst3PluginHandle* handle, uint32_t index, float* out_value);
NleStatus nle_vst3_process_stereo(
    NleVst3PluginHandle* handle,
    float* interleaved_stereo,
    size_t frame_count
);

/** Sample-accurate MIDI event delivery and stereo audio synthesis for VSTi plugins. */
NleStatus nle_vst3_process_midi_stereo(
    NleVst3PluginHandle* handle,
    const NleMidiRealtimeEvent* events,
    size_t event_count,
    float* interleaved_stereo,
    size_t frame_count,
    uint32_t sample_rate
);

/* ==================== Timeline Evaluation, Tempo Map & PNG/Base64 ==================== */

float nle_eval_cubic_bezier(float x1, float y1, float x2, float y2, float t);

NleStatus nle_eval_midi_tick_to_seconds(
    const NleTempoChange* changes,
    size_t change_count,
    int64_t midi_tick,
    double* out_seconds
);

NleStatus nle_eval_midi_tick_to_sample(
    const NleTempoChange* changes,
    size_t change_count,
    int64_t midi_tick,
    uint32_t sample_rate,
    int64_t* out_sample
);

NleStatus nle_eval_sample_to_midi_tick(
    const NleTempoChange* changes,
    size_t change_count,
    int64_t sample_index,
    uint32_t sample_rate,
    int64_t* out_midi_tick
);

uint32_t nle_proc_has_stb_image_write(void);

NleStatus nle_proc_encode_rgba8_to_png(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    uint8_t* out_buf,
    size_t out_cap,
    size_t* out_len
);

NleStatus nle_proc_encode_rgba8_to_base64_png(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    char* out_ascii,
    size_t out_cap,
    size_t* out_len
);

/**
 * Exports a sequence of RGBA8 video frames and interleaved stereo f32 PCM audio
 * (mixed audio tracks + bounced MIDI) via FFmpeg muxer (or WAV fallback if FFmpeg disabled).
 */
NleStatus nle_media_export_video_audio(
    NleEngineHandle* handle,
    const char* output_path_utf8,
    const NleMediaExportConfig* config,
    const uint8_t* const* video_frames_rgba8,
    size_t video_frame_count,
    const float* interleaved_audio_pcm,
    size_t audio_frame_count
);

/* ==================== Phase 5: MIDI Engine, Synth, SMF & Hardware MIDI ==================== */

uint32_t nle_midi_has_tsf(void);

NleStatus nle_midi_create(uint32_t sample_rate, NleMidiEngineHandle** out_handle);
void nle_midi_destroy(NleMidiEngineHandle* handle);

/**
 * Returns a borrowed pointer to the AudioEngine's embedded lock-free MIDI engine
 * (valid for the lifetime of `audio_handle`; DO NOT call `nle_midi_destroy` on it).
 */
NleMidiEngineHandle* nle_audio_get_midi_engine(NleAudioEngineHandle* audio_handle);

NleStatus nle_midi_set_synth_mode(NleMidiEngineHandle* handle, NleMidiSynthMode mode);
NleMidiSynthMode nle_midi_get_synth_mode(const NleMidiEngineHandle* handle);
NleStatus nle_midi_set_polysynth_params(NleMidiEngineHandle* handle, const NlePolySynthParams* params);
NleStatus nle_midi_get_polysynth_params(const NleMidiEngineHandle* handle, NlePolySynthParams* out_params);
NleStatus nle_midi_load_soundfont(NleMidiEngineHandle* handle, const char* sf2_path_utf8);
uint32_t nle_midi_is_soundfont_loaded(const NleMidiEngineHandle* handle);
NleStatus nle_midi_set_soundfont_preset(NleMidiEngineHandle* handle, uint8_t channel, uint32_t preset_index);

NleStatus nle_midi_set_metronome(
    NleMidiEngineHandle* handle,
    uint32_t enabled,
    double bpm,
    uint32_t numerator,
    float gain
);
NleStatus nle_midi_set_transport_playing(NleMidiEngineHandle* handle, uint32_t playing);

NleStatus nle_midi_send_realtime_event(NleMidiEngineHandle* handle, const NleMidiRealtimeEvent* ev);
NleStatus nle_midi_note_on(NleMidiEngineHandle* handle, uint8_t channel, uint8_t pitch, uint8_t velocity);
NleStatus nle_midi_note_off(NleMidiEngineHandle* handle, uint8_t channel, uint8_t pitch);
NleStatus nle_midi_all_notes_off(NleMidiEngineHandle* handle);

NleStatus nle_midi_list_input_devices(
    NleMidiDeviceInfo* out_devices,
    size_t max_devices,
    size_t* out_count
);
NleStatus nle_midi_open_input_device(NleMidiEngineHandle* handle, uint32_t device_index);
void nle_midi_close_input_device(NleMidiEngineHandle* handle);
uint32_t nle_midi_is_input_device_open(const NleMidiEngineHandle* handle);
NleStatus nle_midi_poll_recorded_events(
    NleMidiEngineHandle* handle,
    NleMidiRealtimeEvent* out_events,
    size_t max_events,
    size_t* out_count
);

NleStatus nle_midi_quantize_notes(
    NleMidiNote* notes,
    size_t note_count,
    int64_t grid_ticks,
    float strength
);

NleStatus nle_midi_import_smf_file(
    const char* path_utf8,
    NleMidiNote* out_notes,
    size_t max_notes,
    size_t* out_note_count,
    NleTempoChange* out_tempos,
    size_t max_tempos,
    size_t* out_tempo_count,
    int64_t* out_duration_ticks
);

NleStatus nle_midi_export_smf_file(
    const char* path_utf8,
    const NleMidiNote* notes,
    size_t note_count,
    const NleMidiCcEvent* cc_events,
    size_t cc_count,
    const NleTempoChange* tempo_changes,
    size_t tempo_count
);

NleStatus nle_midi_render_clip_pcm(
    NleMidiEngineHandle* handle,
    const NleMidiNote* notes,
    size_t note_count,
    const NleMidiCcEvent* cc_events,
    size_t cc_count,
    const NleMidiPitchBendEvent* bend_events,
    size_t bend_count,
    const NleTempoChange* tempo_changes,
    size_t tempo_count,
    NleVst3PluginHandle* vsti_optional,
    float* out_interleaved_stereo,
    size_t frame_count
);

NleStatus nle_midi_bounce_clip_wav(
    NleMidiEngineHandle* handle,
    const NleMidiNote* notes,
    size_t note_count,
    const NleMidiCcEvent* cc_events,
    size_t cc_count,
    const NleMidiPitchBendEvent* bend_events,
    size_t bend_count,
    const NleTempoChange* tempo_changes,
    size_t tempo_count,
    NleVst3PluginHandle* vsti_optional,
    size_t frame_count,
    const char* output_wav_path_utf8
);

/* ==================== Phase 6.1: AU Spectral View, Repair & EBU R128 LUFS ==================== */

uint32_t nle_audio_has_pocketfft(void);

NleStatus nle_audio_render_spectrogram_rgba8(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    uint32_t hop_size,
    uint32_t out_width,
    uint32_t out_height,
    uint8_t* out_rgba
);

NleStatus nle_audio_capture_noise_print(
    const float* noise_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    float* out_profile,
    size_t profile_len
);

NleStatus nle_audio_spectral_denoise(
    const float* in_pcm,
    float* out_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    const float* noise_profile,
    size_t profile_len,
    float reduction_strength
);

NleStatus nle_audio_spectral_attenuate_region(
    const float* in_pcm,
    float* out_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    uint32_t fft_size,
    const NleSpectralRegion* region
);

NleStatus nle_audio_measure_loudness(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    NleLoudnessMetrics* out_metrics
);

/* ==================== Phase 6.2: PS 256x256 CoW Sparse Tile Raster Engine ==================== */

NleStatus nle_raster_create(uint32_t width, uint32_t height, NleRasterDocHandle** out_handle);
void nle_raster_destroy(NleRasterDocHandle* handle);

uint32_t nle_raster_width(const NleRasterDocHandle* handle);
uint32_t nle_raster_height(const NleRasterDocHandle* handle);
size_t nle_raster_layer_count(const NleRasterDocHandle* handle);
size_t nle_raster_allocated_tiles(const NleRasterDocHandle* handle);

NleStatus nle_raster_add_layer(
    NleRasterDocHandle* handle,
    const char* name_utf8,
    uint32_t* out_layer_index
);
NleStatus nle_raster_remove_layer(NleRasterDocHandle* handle, uint32_t layer_index);
NleStatus nle_raster_set_layer_props(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint32_t visible,
    float opacity,
    NleRasterBlendMode blend_mode
);
NleStatus nle_raster_get_layer_info(
    const NleRasterDocHandle* handle,
    uint32_t layer_index,
    NleRasterLayerInfo* out_info
);
NleStatus nle_raster_fill_layer_solid(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint8_t r,
    uint8_t g,
    uint8_t b,
    uint8_t a
);

NleStatus nle_raster_paint_stroke(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    const NleBrushStroke* stroke
);
uint32_t nle_raster_undo(NleRasterDocHandle* handle);
uint32_t nle_raster_redo(NleRasterDocHandle* handle);

NleStatus nle_raster_composite(NleRasterDocHandle* handle);
const uint8_t* nle_raster_composite_data(const NleRasterDocHandle* handle);
size_t nle_raster_composite_len(const NleRasterDocHandle* handle);

NleStatus nle_raster_export_png(NleRasterDocHandle* handle, const char* output_png_path_utf8);
NleStatus nle_raster_export_psd(NleRasterDocHandle* handle, const char* output_psd_path_utf8);
NleStatus nle_raster_import_psd(const char* input_psd_path_utf8, NleRasterDocHandle** out_handle);
uint32_t nle_raster_has_stb_image(void);
NleStatus nle_raster_import_image(const char* input_path_utf8, NleRasterDocHandle** out_handle);
NleStatus nle_raster_adjust_layer_color(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    float brightness,
    float contrast,
    float saturation
);
NleStatus nle_raster_move_layer(
    NleRasterDocHandle* handle,
    uint32_t from_index,
    uint32_t to_index
);
NleStatus nle_raster_duplicate_layer(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint32_t* out_new_index
);
NleStatus nle_raster_fill_rect(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint32_t x,
    uint32_t y,
    uint32_t width,
    uint32_t height,
    uint8_t r,
    uint8_t g,
    uint8_t b,
    uint8_t a
);

/**
 * Decodes a RIFF WAVE (.wav) audio file (PCM16 / PCM24 / IEEE float32, mono or stereo)
 * into interleaved stereo float32 PCM (capped at `max_frames`). Pure C++20.
 */
NleStatus nle_audio_decode_wav_file(
    const char* input_wav_path_utf8,
    float* out_interleaved_stereo,
    size_t max_frames,
    size_t* out_frames_read,
    uint32_t* out_sample_rate
);

/**
 * Exports interleaved float32 PCM (1 or 2 channels) to a standard RIFF WAVE (.wav)
 * 16-bit signed PCM file. Pure C++20.
 */
NleStatus nle_audio_export_wav_file(
    const char* output_wav_path_utf8,
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels
);

/* ==================== Primary Color Grade & Scaled RGBA8 Compositor ==================== */

/** Applies Lift/Gamma/Gain, BT.709 saturation, temperature, and opacity in-place on RGBA8. */
NleStatus nle_apply_color_grade_rgba8(
    const NleColorGradeParams* params,
    uint8_t* rgba,
    uint32_t width,
    uint32_t height
);

/** Composites a source RGBA8 layer scaled over a destination RGBA8 frame with global opacity. */
NleStatus nle_composite_overlay_rgba8(
    uint8_t* dst_rgba,
    uint32_t dst_width,
    uint32_t dst_height,
    const uint8_t* src_rgba,
    uint32_t src_width,
    uint32_t src_height,
    float opacity
);

/* ==================== Wave-3: Media Encoder Batch Transcoding Queue ==================== */

typedef struct NleEncoderQueueHandle NleEncoderQueueHandle;

typedef enum NleEncoderVideoCodec {
    NLE_ENC_VIDEO_H264 = 0,
    NLE_ENC_VIDEO_HEVC = 1,
    NLE_ENC_VIDEO_PRORES_422_PROXY = 2,
    NLE_ENC_VIDEO_DNXHD = 3,
    NLE_ENC_VIDEO_VP9 = 4,
    NLE_ENC_VIDEO_AV1 = 5,
    NLE_ENC_VIDEO_GIF = 6,
    NLE_ENC_VIDEO_PNG_SEQUENCE = 7,
    NLE_ENC_VIDEO_NONE = 8
} NleEncoderVideoCodec;

typedef enum NleEncoderAudioCodec {
    NLE_ENC_AUDIO_AAC = 0,
    NLE_ENC_AUDIO_FLAC = 1,
    NLE_ENC_AUDIO_PCM_S24LE = 2,
    NLE_ENC_AUDIO_OPUS = 3,
    NLE_ENC_AUDIO_MP2 = 4,
    NLE_ENC_AUDIO_MP3 = 5,
    NLE_ENC_AUDIO_NONE = 6
} NleEncoderAudioCodec;

typedef enum NleEncoderRateControl {
    NLE_ENC_RC_VBR = 0,
    NLE_ENC_RC_CBR = 1,
    NLE_ENC_RC_CRF = 2
} NleEncoderRateControl;

typedef enum NleEncoderScaleMode {
    NLE_ENC_SCALE_FIT_LETTERBOX = 0,
    NLE_ENC_SCALE_FILL_CROP = 1,
    NLE_ENC_SCALE_STRETCH = 2
} NleEncoderScaleMode;

typedef enum NleEncoderJobState {
    NLE_ENC_JOB_QUEUED = 0,
    NLE_ENC_JOB_RUNNING = 1,
    NLE_ENC_JOB_PAUSED = 2,
    NLE_ENC_JOB_COMPLETED = 3,
    NLE_ENC_JOB_FAILED = 4,
    NLE_ENC_JOB_CANCELLED = 5
} NleEncoderJobState;

typedef struct NleEncoderCodecCap {
    char codec_name[32];
    char family[16];
    uint32_t is_hardware;
    uint32_t available;
} NleEncoderCodecCap;

typedef struct NleEncoderCapabilities {
    uint32_t ffmpeg_enabled;
    uint32_t count;
    NleEncoderCodecCap codecs[24];
} NleEncoderCapabilities;

typedef struct NleEncoderJobConfig {
    const char* input_path_utf8;       /* NULL or empty when using synthetic/direct frames */
    const char* output_path_utf8;      /* Destination file path (or directory/prefix for PNG sequence) */
    const char* container_format;      /* e.g. "mp4", "mov", "mkv", "webm", "gif", "png_seq", "wav", "m4a", "flac" */
    NleEncoderVideoCodec video_codec;
    NleEncoderAudioCodec audio_codec;
    uint32_t width;
    uint32_t height;
    uint32_t fps_num;
    uint32_t fps_den;
    NleEncoderScaleMode scale_mode;
    NleEncoderRateControl rate_control;
    uint32_t video_bitrate_kbps;
    uint32_t crf;
    uint32_t audio_sample_rate;
    uint32_t audio_channels;
    uint32_t audio_bitrate_kbps;
    const char* lut_cube_path_utf8;    /* Optional 3D .cube LUT file path */
    const char* watermark_text_utf8;   /* Optional ASCII text watermark */
    uint32_t burn_timecode;            /* 0 = off, 1 = burn HH:MM:SS:FF */
    uint32_t synthetic_frame_count;    /* >0 generates synthetic test frames when input_path_utf8 is NULL/empty */
} NleEncoderJobConfig;

typedef struct NleEncoderJobTelemetry {
    uint64_t job_id;
    NleEncoderJobState state;
    float progress_pct;                /* 0.0 .. 100.0 */
    float fps;
    float speed_x;
    double elapsed_sec;
    double eta_sec;
    uint64_t output_bytes;
    uint32_t is_hardware;
    uint32_t _pad;
    char selected_encoder[32];
    char error_message[192];
} NleEncoderJobTelemetry;

NleStatus nle_encoder_probe_capabilities(NleEncoderCapabilities* out_caps);

NleStatus nle_encoder_queue_create(uint32_t max_concurrency, NleEncoderQueueHandle** out_handle);
void nle_encoder_queue_destroy(NleEncoderQueueHandle* handle);
NleStatus nle_encoder_queue_set_concurrency(NleEncoderQueueHandle* handle, uint32_t max_concurrency);

NleStatus nle_encoder_queue_submit(
    NleEncoderQueueHandle* handle,
    const NleEncoderJobConfig* config,
    uint64_t* out_job_id
);

NleStatus nle_encoder_queue_submit_frames(
    NleEncoderQueueHandle* handle,
    const NleEncoderJobConfig* config,
    const uint8_t* const* rgba_frames,
    uint32_t frame_count,
    uint32_t src_width,
    uint32_t src_height,
    const float* interleaved_stereo_pcm,
    size_t audio_frames,
    uint64_t* out_job_id
);

NleStatus nle_encoder_queue_start(NleEncoderQueueHandle* handle);
NleStatus nle_encoder_queue_pause_all(NleEncoderQueueHandle* handle);
NleStatus nle_encoder_queue_resume_all(NleEncoderQueueHandle* handle);
NleStatus nle_encoder_queue_pause_job(NleEncoderQueueHandle* handle, uint64_t job_id);
NleStatus nle_encoder_queue_resume_job(NleEncoderQueueHandle* handle, uint64_t job_id);
NleStatus nle_encoder_queue_cancel_job(NleEncoderQueueHandle* handle, uint64_t job_id);
NleStatus nle_encoder_queue_retry_job(NleEncoderQueueHandle* handle, uint64_t job_id);
NleStatus nle_encoder_queue_move_job(
    NleEncoderQueueHandle* handle,
    uint64_t job_id,
    uint32_t target_index
);
NleStatus nle_encoder_queue_clear_finished(NleEncoderQueueHandle* handle);

NleStatus nle_encoder_queue_get_job_telemetry(
    const NleEncoderQueueHandle* handle,
    uint64_t job_id,
    NleEncoderJobTelemetry* out_tel
);

NleStatus nle_encoder_queue_snapshot(
    const NleEncoderQueueHandle* handle,
    NleEncoderJobTelemetry* out_items,
    size_t max_items,
    size_t* out_count
);

/* ==================== S16: Adobe Creative Suite Bidirectional Interop ==================== */

uint32_t nle_interop_has_pugixml(void);
uint32_t nle_interop_has_miniz(void);

NleStatus nle_interop_psd_import(
    const char* input_psd_path_utf8,
    NleRasterDocHandle** out_handle,
    char* report_json_buf,
    size_t report_json_cap
);

NleStatus nle_interop_psd_export(
    NleRasterDocHandle* handle,
    const char* output_psd_path_utf8,
    char* report_json_buf,
    size_t report_json_cap
);

NleStatus nle_interop_fcp7_xml_import(
    const char* input_xml_path_utf8,
    char* timeline_json_buf,
    size_t timeline_json_cap,
    char* report_json_buf,
    size_t report_json_cap
);

NleStatus nle_interop_fcp7_xml_export(
    const char* timeline_json_utf8,
    const char* output_xml_path_utf8,
    char* report_json_buf,
    size_t report_json_cap
);

NleStatus nle_interop_edl_import(
    const char* input_edl_path_utf8,
    char* timeline_json_buf,
    size_t timeline_json_cap,
    char* report_json_buf,
    size_t report_json_cap
);

NleStatus nle_interop_edl_export(
    const char* timeline_json_utf8,
    const char* output_edl_path_utf8,
    char* report_json_buf,
    size_t report_json_cap
);

NleStatus nle_interop_prproj_import(
    const char* input_prproj_path_utf8,
    char* timeline_json_buf,
    size_t timeline_json_cap,
    char* report_json_buf,
    size_t report_json_cap
);

NleStatus nle_interop_sesx_import(
    const char* input_sesx_path_utf8,
    char* session_json_buf,
    size_t session_json_cap,
    char* report_json_buf,
    size_t report_json_cap
);

NleStatus nle_interop_sesx_export(
    const char* session_json_utf8,
    const char* output_sesx_path_utf8,
    char* report_json_buf,
    size_t report_json_cap
);

NleStatus nle_interop_bwf_wav_export(
    const char* output_wav_path_utf8,
    const float* interleaved_stereo,
    size_t frame_count,
    uint32_t sample_rate,
    uint64_t time_reference_samples,
    const char* description_utf8
);

NleStatus nle_interop_epr_import(
    const char* input_epr_path_utf8,
    char* preset_json_buf,
    size_t preset_json_cap,
    char* report_json_buf,
    size_t report_json_cap
);

/* ==================== S_ps_01: Extended Sparse Tile & Non-Destructive Layer ABI ==================== */

NleStatus nle_raster_add_layer_ex(
    NleRasterDocHandle* handle,
    const char* name_utf8,
    NleRasterLayerKind kind,
    uint32_t parent_id,
    uint32_t* out_layer_index
);

NleStatus nle_raster_set_layer_ext(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint32_t visible,
    float opacity,
    float fill_opacity,
    NleRasterBlendMode blend_mode,
    uint32_t clip_to_below,
    uint32_t lock_transparent,
    uint32_t lock_position,
    uint32_t lock_all
);

NleStatus nle_raster_get_layer_ext_info(
    const NleRasterDocHandle* handle,
    uint32_t layer_index,
    NleRasterLayerExtInfo* out_info
);

NleStatus nle_raster_set_adjustment(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    NleRasterAdjustmentKind kind,
    const NleRasterAdjustmentParams* params
);

NleStatus nle_raster_set_solid_fill(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint8_t r,
    uint8_t g,
    uint8_t b,
    uint8_t a
);

NleStatus nle_raster_set_gradient_fill(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint8_t r0,
    uint8_t g0,
    uint8_t b0,
    uint8_t a0,
    uint8_t r1,
    uint8_t g1,
    uint8_t b1,
    uint8_t a1,
    uint32_t radial
);

NleStatus nle_raster_set_text_layer(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    const char* text_utf8,
    float font_size_px,
    float pos_x,
    float pos_y,
    uint8_t r,
    uint8_t g,
    uint8_t b,
    uint8_t a
);

NleStatus nle_raster_add_mask(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint32_t default_white
);

NleStatus nle_raster_remove_mask(
    NleRasterDocHandle* handle,
    uint32_t layer_index
);

NleStatus nle_raster_get_dirty_rect(
    const NleRasterDocHandle* handle,
    NleDirtyRect* out_rect
);

NleStatus nle_raster_composite_dirty(
    NleRasterDocHandle* handle,
    NleDirtyRect* out_composed_rect
);

NleStatus nle_raster_compute_histogram(
    NleRasterDocHandle* handle,
    NleRasterHistogram* out_hist
);

NleStatus nle_raster_export_image_format(
    NleRasterDocHandle* handle,
    const char* output_path_utf8,
    NleRasterImageFormat format,
    int quality_1_to_100
);

size_t nle_raster_history_count(const NleRasterDocHandle* handle);

NleStatus nle_raster_history_label(
    const NleRasterDocHandle* handle,
    size_t index,
    char* out_buf,
    size_t buf_cap
);

NleStatus nle_raster_history_jump(
    NleRasterDocHandle* handle,
    size_t target_index
);

/* ==================== S_ps_02: Brush/Retouch, Selection, Geometry & Filters ABI ==================== */

typedef struct NleRasterToolParams {
    uint32_t tool;          /* 0=Brush, 1=Pencil, 2=Eraser, 3=CloneStamp, 4=SpotHealing */
    float size_px;
    float roundness;
    float hardness;
    float flow;
    float opacity;
    float spacing;
    float pressure;
    uint8_t r;
    uint8_t g;
    uint8_t b;
    uint8_t a;
    uint32_t paint_mask;
    float clone_src_x;
    float clone_src_y;
    uint32_t clone_aligned;
} NleRasterToolParams;

NleStatus nle_raster_stroke_begin(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    float x,
    float y,
    const NleRasterToolParams* params
);
NleStatus nle_raster_stroke_move(
    NleRasterDocHandle* handle,
    float x,
    float y,
    float pressure
);
NleStatus nle_raster_stroke_end(NleRasterDocHandle* handle);

NleStatus nle_raster_flood_fill(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint32_t x,
    uint32_t y,
    uint8_t r,
    uint8_t g,
    uint8_t b,
    uint8_t a,
    uint8_t tolerance,
    uint32_t contiguous
);

NleStatus nle_raster_apply_gradient(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    float x0,
    float y0,
    float x1,
    float y1,
    uint8_t r0,
    uint8_t g0,
    uint8_t b0,
    uint8_t a0,
    uint8_t r1,
    uint8_t g1,
    uint8_t b1,
    uint8_t a1,
    uint32_t radial
);

NleStatus nle_raster_sample_color(
    const NleRasterDocHandle* handle,
    uint32_t x,
    uint32_t y,
    uint32_t sample_size_1_3_5,
    uint8_t out_rgba[4]
);

NleStatus nle_raster_select_rect(
    NleRasterDocHandle* handle,
    uint32_t x,
    uint32_t y,
    uint32_t w,
    uint32_t h,
    uint32_t op
);
NleStatus nle_raster_select_ellipse(
    NleRasterDocHandle* handle,
    uint32_t x,
    uint32_t y,
    uint32_t w,
    uint32_t h,
    uint32_t op
);
NleStatus nle_raster_select_lasso(
    NleRasterDocHandle* handle,
    const float* xy_pts,
    size_t pt_count,
    uint32_t op
);
NleStatus nle_raster_select_magic_wand(
    NleRasterDocHandle* handle,
    uint32_t seed_x,
    uint32_t seed_y,
    uint8_t tolerance,
    uint32_t contiguous,
    uint32_t op
);
NleStatus nle_raster_select_color_range(
    NleRasterDocHandle* handle,
    uint8_t target_r,
    uint8_t target_g,
    uint8_t target_b,
    uint8_t fuzziness,
    uint32_t op
);
NleStatus nle_raster_selection_modify(
    NleRasterDocHandle* handle,
    float feather_px,
    int32_t expand_delta_px,
    uint32_t invert,
    uint32_t clear
);
uint32_t nle_raster_has_selection(const NleRasterDocHandle* handle);
size_t nle_raster_get_selection_contours(
    const NleRasterDocHandle* handle,
    float* out_x0y0x1y1,
    size_t max_segments
);

NleStatus nle_raster_crop(
    NleRasterDocHandle* handle,
    uint32_t x,
    uint32_t y,
    uint32_t w,
    uint32_t h
);
NleStatus nle_raster_resize_image(
    NleRasterDocHandle* handle,
    uint32_t new_w,
    uint32_t new_h,
    uint32_t interp_mode
);
NleStatus nle_raster_resize_canvas(
    NleRasterDocHandle* handle,
    uint32_t new_w,
    uint32_t new_h,
    uint32_t anchor_x,
    uint32_t anchor_y
);
NleStatus nle_raster_transform_layer(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    float dx,
    float dy,
    float scale_x,
    float scale_y,
    float angle_deg,
    uint32_t flip_h,
    uint32_t flip_v
);

NleStatus nle_raster_filter_gaussian_blur(NleRasterDocHandle* handle, uint32_t layer_index, float radius_px);
NleStatus nle_raster_filter_motion_blur(NleRasterDocHandle* handle, uint32_t layer_index, float angle_deg, float distance_px);
NleStatus nle_raster_filter_usm_sharpen(NleRasterDocHandle* handle, uint32_t layer_index, float amount, float radius_px, float threshold);
NleStatus nle_raster_filter_high_pass(NleRasterDocHandle* handle, uint32_t layer_index, float radius_px);
NleStatus nle_raster_filter_denoise(NleRasterDocHandle* handle, uint32_t layer_index, float strength);
NleStatus nle_raster_filter_vignette(NleRasterDocHandle* handle, uint32_t layer_index, float amount, float midpoint);
NleStatus nle_raster_auto_subject_mask(NleRasterDocHandle* handle, uint32_t layer_index, float tolerance, float feather_px);

/* ==================== S_smart_rough_cut: Beat & Silence Detection ABI ==================== */

typedef struct NleBeatMarker {
    double time_sec;
    float strength;
    uint32_t is_downbeat;
} NleBeatMarker;

typedef struct NleSilenceRange {
    double start_sec;
    double end_sec;
} NleSilenceRange;

NleStatus nle_audio_detect_beats(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t sample_rate_hz,
    NleBeatMarker* out_beats,
    size_t max_beats,
    size_t* out_count,
    float* out_bpm
);

NleStatus nle_audio_detect_silences(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t sample_rate_hz,
    float threshold_db,
    float min_silence_ms,
    float padding_ms,
    NleSilenceRange* out_ranges,
    size_t max_ranges,
    size_t* out_count
);

/* ==================== S_tracks_params_fx: FX & Transition Kernels ABI ==================== */

typedef struct NleFxParams {
    float p0;
    float p1;
    float p2;
    uint8_t color_r;
    uint8_t color_g;
    uint8_t color_b;
    uint32_t invert_mask;
} NleFxParams;

NleStatus nle_proc_apply_fx_rgba8(
    uint32_t fx_kind,
    const NleFxParams* params,
    uint8_t* rgba,
    uint32_t width,
    uint32_t height
);

NleStatus nle_proc_apply_transition_rgba8(
    uint32_t transition_kind,
    float progress,
    const uint8_t* from_rgba,
    const uint8_t* to_rgba,
    uint8_t* out_rgba,
    uint32_t width,
    uint32_t height
);

typedef struct NleTransformCompositeParams {
    float pos_x;
    float pos_y;
    float scale_x;
    float scale_y;
    float rotation_deg;
    float anchor_x;
    float anchor_y;
    float crop_left;
    float crop_right;
    float crop_top;
    float crop_bottom;
    float opacity;
    uint32_t blend_mode;
} NleTransformCompositeParams;

NleStatus nle_proc_composite_transform_rgba8(
    const uint8_t* src_rgba,
    uint32_t src_w,
    uint32_t src_h,
    uint8_t* dst_rgba,
    uint32_t dst_w,
    uint32_t dst_h,
    const NleTransformCompositeParams* params
);

/* ==================== S_video_pro_enrich: Video Scopes, Stabilization, Reframe & Titles ==================== */

typedef struct NleVideoScopesData {
    uint32_t luma_waveform[128 * 64];
    uint32_t rgb_parade[3 * 64 * 64];
    uint32_t vectorscope[64 * 64];
    uint32_t histogram[4 * 256];
} NleVideoScopesData;

NleStatus nle_proc_compute_scopes_rgba8(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    NleVideoScopesData* out_scopes
);

typedef struct NleMotionVector {
    float dx;
    float dy;
    float d_angle_deg;
    float confidence;
} NleMotionVector;

NleStatus nle_proc_estimate_motion_rgba8(
    const uint8_t* prev_rgba,
    const uint8_t* curr_rgba,
    uint32_t width,
    uint32_t height,
    NleMotionVector* out_motion
);

NleStatus nle_proc_stabilize_trajectory(
    const NleMotionVector* raw_motions,
    size_t frame_count,
    float smoothness,
    float max_zoom_pct,
    NleMotionVector* out_corrections,
    float* out_recommended_scale
);

typedef struct NleAutoReframeResult {
    float center_x;
    float center_y;
    uint32_t crop_w;
    uint32_t crop_h;
} NleAutoReframeResult;

NleStatus nle_proc_auto_reframe_rgba8(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    float target_aspect,
    NleAutoReframeResult* out_reframe
);

typedef struct NleTitleStyleParams {
    uint32_t template_kind; /* 0=LowerThird, 1=Centered, 2=CaptionBar */
    uint32_t anim_kind;     /* 0=None, 1=Fade, 2=SlideUp, 3=Typewriter */
    float anim_progress;    /* 0.0 .. 1.0 */
    float box_alpha;        /* 0.0 .. 1.0 */
    uint8_t bg_r;
    uint8_t bg_g;
    uint8_t bg_b;
    uint8_t accent_r;
    uint8_t accent_g;
    uint8_t accent_b;
    uint8_t _pad[2];
} NleTitleStyleParams;

NleStatus nle_proc_render_title_overlay_rgba8(
    uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    const NleTitleStyleParams* style
);

/* ==================== S_audio_pro_enrich: Parametric EQ, Dynamics Rack, WSOLA & Mic Capture ==================== */

typedef struct NleAudioProRackHandle NleAudioProRackHandle;

typedef enum NleParamEqFilterType {
    NLE_EQ_PEAK = 0,
    NLE_EQ_LOW_SHELF = 1,
    NLE_EQ_HIGH_SHELF = 2,
    NLE_EQ_HIGH_PASS = 3,
    NLE_EQ_LOW_PASS = 4
} NleParamEqFilterType;

typedef struct NleParamEqBand {
    uint32_t enabled;
    NleParamEqFilterType filter_type;
    float freq_hz;
    float gain_db;
    float q;
} NleParamEqBand;

typedef struct NleAudioProRackParams {
    NleParamEqBand eq_bands[8];
    uint32_t comp_enabled;
    float comp_threshold_db;
    float comp_ratio;
    float comp_attack_ms;
    float comp_release_ms;
    float comp_makeup_db;
    uint32_t limiter_enabled;
    float limiter_ceiling_db;
    uint32_t deesser_enabled;
    float deesser_freq_hz;
    float deesser_threshold_db;
    float deesser_amount;
    uint32_t reverb_enabled;
    float reverb_room_size;
    float reverb_damping;
    float reverb_mix;
    uint32_t delay_enabled;
    float delay_time_ms;
    float delay_feedback;
    float delay_mix;
} NleAudioProRackParams;

typedef struct NleAutomationPoint {
    double time_sec;
    float value;
} NleAutomationPoint;

NleStatus nle_audio_pro_rack_create(uint32_t sample_rate_hz, uint32_t channels, NleAudioProRackHandle** out_handle);
void nle_audio_pro_rack_destroy(NleAudioProRackHandle* handle);
NleStatus nle_audio_pro_rack_set_params(NleAudioProRackHandle* handle, const NleAudioProRackParams* params);
NleStatus nle_audio_pro_rack_process(NleAudioProRackHandle* handle, float* interleaved_pcm, size_t frame_count);
float nle_audio_pro_rack_get_gr_db(const NleAudioProRackHandle* handle);

NleStatus nle_audio_eq_frequency_response(
    const NleParamEqBand* bands,
    size_t band_count,
    uint32_t sample_rate_hz,
    const float* freqs_hz,
    float* out_mag_db,
    size_t point_count
);

NleStatus nle_audio_apply_automation_gain_pan(
    float* interleaved_stereo_pcm,
    size_t frame_count,
    uint32_t sample_rate_hz,
    double start_time_sec,
    const NleAutomationPoint* vol_db_points,
    size_t vol_count,
    const NleAutomationPoint* pan_points,
    size_t pan_count
);

NleStatus nle_audio_vocal_polish_and_normalize(
    float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t sample_rate_hz,
    float target_lufs,
    float* out_measured_lufs
);

NleStatus nle_audio_time_stretch_wsola(
    const float* in_interleaved,
    size_t in_frames,
    uint32_t channels,
    uint32_t sample_rate_hz,
    float speed_ratio,
    float* out_interleaved,
    size_t max_out_frames,
    size_t* out_frames
);

NleStatus nle_audio_capture_start(NleAudioEngineHandle* handle);
void nle_audio_capture_stop(NleAudioEngineHandle* handle);
uint32_t nle_audio_capture_is_running(const NleAudioEngineHandle* handle);
size_t nle_audio_capture_read_pcm(NleAudioEngineHandle* handle, float* out_interleaved, size_t max_frames);
float nle_audio_capture_get_level_db(const NleAudioEngineHandle* handle);

/* ==================== Native Zero-FFmpeg MOV Demuxer & ProRes DCT ABI ==================== */

typedef struct NleNativeMovHandle NleNativeMovHandle;
typedef struct NleProResDecoderHandle NleProResDecoderHandle;
typedef struct NleProResDctBuffer NleProResDctBuffer;

typedef enum NleCodecKind {
    NLE_CODEC_UNKNOWN = 0,
    NLE_CODEC_PRORES_422_HQ = 1,
    NLE_CODEC_PRORES_422 = 2,
    NLE_CODEC_PRORES_422_LT = 3,
    NLE_CODEC_PRORES_422_PROXY = 4,
    NLE_CODEC_PRORES_4444 = 5,
    NLE_CODEC_PRORES_4444_XQ = 6,
    NLE_CODEC_H264 = 7,
    NLE_CODEC_HEVC = 8,
    NLE_CODEC_AAC = 9,
    NLE_CODEC_PCM = 10
} NleCodecKind;

typedef enum NleColorMatrix {
    NLE_COLOR_MATRIX_BT601 = 0,
    NLE_COLOR_MATRIX_BT709 = 1,
    NLE_COLOR_MATRIX_BT2020 = 2
} NleColorMatrix;

typedef enum NleColorRange {
    NLE_COLOR_RANGE_FULL = 0,
    NLE_COLOR_RANGE_LIMITED = 1
} NleColorRange;

typedef struct NleNativeMovInfo {
    uint32_t width;
    uint32_t height;
    int64_t duration_ticks;
    uint32_t fps_num;
    uint32_t fps_den;
    uint64_t video_frame_count;
    NleCodecKind video_codec;
    uint32_t video_fourcc;
    NleColorMatrix color_matrix;
    NleColorRange color_range;
    uint32_t audio_sample_rate;
    uint32_t audio_channels;
    NleCodecKind audio_codec;
    uint32_t has_video;
    uint32_t has_audio;
} NleNativeMovInfo;

typedef struct NleMovSampleInfo {
    uint64_t file_offset;
    uint32_t size_bytes;
    uint32_t is_keyframe;
    int64_t pts_ticks;
    int64_t dts_ticks;
    int64_t duration_ticks;
    uint64_t sample_index;
} NleMovSampleInfo;

typedef struct NleProResDctInfo {
    uint32_t width;
    uint32_t height;
    uint32_t mb_width;
    uint32_t mb_height;
    uint32_t slice_mb_width;
    uint32_t slice_count;
    NleColorMatrix color_matrix;
    NleColorRange color_range;
    int64_t pts_ticks;
    size_t y_i16_len;              /* exact int16_t element count = mb_width * mb_height * 4 * 64 */
    size_t u_i16_len;              /* exact int16_t element count = mb_width * mb_height * 2 * 64 */
    size_t v_i16_len;              /* exact int16_t element count = mb_width * mb_height * 2 * 64 */
    size_t mb_count;               /* exact uint16_t element count = mb_width * mb_height */
    uint8_t luma_qmat[64];
    uint8_t chroma_qmat[64];
} NleProResDctInfo;

NleStatus nle_mov_open(const char* path_utf8, NleNativeMovHandle** out_handle);
void nle_mov_close(NleNativeMovHandle* handle);
NleStatus nle_mov_probe(const NleNativeMovHandle* handle, NleNativeMovInfo* out_info);
NleStatus nle_mov_seek_pts(const NleNativeMovHandle* handle, int64_t pts_ticks, NleMovSampleInfo* out_sample);
NleStatus nle_mov_get_sample_info(const NleNativeMovHandle* handle, uint64_t sample_index, NleMovSampleInfo* out_sample);
NleStatus nle_mov_read_sample(
    NleNativeMovHandle* handle,
    uint64_t sample_index,
    uint8_t* out_buf,
    size_t buf_cap,
    size_t* out_bytes
);

NleStatus nle_prores_decoder_create(uint32_t worker_threads, NleProResDecoderHandle** out_handle);
void nle_prores_decoder_destroy(NleProResDecoderHandle* handle);
NleStatus nle_prores_decode_packet_dct(
    NleProResDecoderHandle* decoder,
    const uint8_t* packet_bytes,
    size_t packet_len,
    int64_t pts_ticks,
    NleColorMatrix fallback_matrix,
    NleColorRange fallback_range,
    NleProResDctBuffer** out_dct
);

NleStatus nle_mov_extract_prores_dct_at_pts(
    NleNativeMovHandle* mov,
    NleProResDecoderHandle* decoder,
    int64_t pts_ticks,
    NleProResDctBuffer** out_dct
);
NleStatus nle_mov_extract_prores_dct_frame(
    NleNativeMovHandle* mov,
    NleProResDecoderHandle* decoder,
    uint64_t frame_index,
    NleProResDctBuffer** out_dct
);

NleStatus nle_prores_dct_info(const NleProResDctBuffer* buf, NleProResDctInfo* out_info);
const int16_t* nle_prores_dct_y_blocks(const NleProResDctBuffer* buf);
const int16_t* nle_prores_dct_u_blocks(const NleProResDctBuffer* buf);
const int16_t* nle_prores_dct_v_blocks(const NleProResDctBuffer* buf);
const uint16_t* nle_prores_dct_slice_qscales(const NleProResDctBuffer* buf, size_t* out_count);
const uint16_t* nle_prores_dct_mb_qscales(const NleProResDctBuffer* buf, size_t* out_count);
void nle_prores_dct_release(NleProResDctBuffer* buf);

/* ==================== Native Zero-FFmpeg OS Hardware Video/Audio Decoder ABI ==================== */

typedef struct NleNativeDecoderHandle NleNativeDecoderHandle;

typedef struct NleNativeMediaInfo {
    uint32_t width;
    uint32_t height;
    int64_t duration_ticks;
    uint32_t fps_num;
    uint32_t fps_den;
    NleCodecKind video_codec;
    NleCodecKind audio_codec;
    uint32_t audio_sample_rate;
    uint32_t audio_channels;
    uint32_t has_video;
    uint32_t has_audio;
    uint32_t is_hardware;
} NleNativeMediaInfo;

typedef struct NleNativeNv12Frame {
    uint32_t width;
    uint32_t height;
    int64_t pts_ticks;
    uint32_t is_hardware;
    size_t y_bytes;
    size_t uv_bytes;
} NleNativeNv12Frame;

uint32_t nle_native_decoder_is_available(void);
NleStatus nle_native_decoder_open(const char* path_utf8, NleNativeDecoderHandle** out_handle);
void nle_native_decoder_close(NleNativeDecoderHandle* handle);
NleStatus nle_native_decoder_probe(const NleNativeDecoderHandle* handle, NleNativeMediaInfo* out_info);
NleStatus nle_native_decoder_decode_nv12(
    NleNativeDecoderHandle* handle,
    int64_t pts_ticks,
    uint8_t* out_y,
    size_t y_cap,
    uint8_t* out_uv,
    size_t uv_cap,
    NleNativeNv12Frame* out_frame
);
NleStatus nle_native_decoder_decode_audio_f32(
    NleNativeDecoderHandle* handle,
    int64_t start_pts_ticks,
    float* out_pcm,
    size_t max_frames,
    size_t* out_frames,
    uint32_t* out_sample_rate,
    uint32_t* out_channels
);


#ifdef __cplusplus
}
#endif

#endif /* NLE_ENGINE_C_API_H */
