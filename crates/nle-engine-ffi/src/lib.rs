//! Memory-safe RAII Rust wrapper over the C++20 `nle-engine` C ABI (`nle_engine_c_api.h`).

pub mod sys;

use std::ffi::{c_char, CString};
use std::path::Path;
use std::ptr::NonNull;
use std::slice;

use nle_core::TimeTicks;
use thiserror::Error;

pub use sys::{
    NleAudioMeterLevels as AudioMeterLevels, NleBezierVertex as BezierVertex,
    NleDspChainParams as DspChainParams, NleDspParams as DspParams,
    NleHslSecondaryParams as HslSecondaryParamsC, NleMediaInfo as MediaInfo,
    NlePeakBin as PeakBin, NleVec2 as Vec2,
};

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum EngineError {
    #[error("invalid argument passed to C++20 nle-engine")]
    InvalidArg,
    #[error("C++20 nle-engine out of memory")]
    OutOfMemory,
    #[error("I/O error in C++20 nle-engine")]
    Io,
    #[error("feature or format unsupported by current nle-engine build")]
    Unsupported,
    #[error("media decode failed")]
    Decode,
    #[error("parse error in nle-engine")]
    Parse,
    #[error("internal C++20 nle-engine error")]
    Internal,
    #[error("string contains interior NUL byte")]
    InteriorNul,
}

fn check_status(status: sys::NleStatus) -> Result<(), EngineError> {
    match status {
        sys::NleStatus::Ok => Ok(()),
        sys::NleStatus::ErrInvalidArg => Err(EngineError::InvalidArg),
        sys::NleStatus::ErrOutOfMemory => Err(EngineError::OutOfMemory),
        sys::NleStatus::ErrIo => Err(EngineError::Io),
        sys::NleStatus::ErrUnsupported => Err(EngineError::Unsupported),
        sys::NleStatus::ErrDecode => Err(EngineError::Decode),
        sys::NleStatus::ErrParse => Err(EngineError::Parse),
        sys::NleStatus::ErrInternal => Err(EngineError::Internal),
    }
}

/// Returns the `(major, minor, patch)` version of the linked C++20 `nle-engine`.
pub fn engine_version() -> (u32, u32, u32) {
    let (mut maj, mut min, mut pat) = (0, 0, 0);
    unsafe {
        sys::nle_engine_version(&mut maj, &mut min, &mut pat);
    }
    (maj, min, pat)
}

/// Returns `true` if `nle-engine` was compiled with native FFmpeg C API support.
pub fn has_ffmpeg() -> bool {
    unsafe { sys::nle_engine_has_ffmpeg() != 0 }
}

/// Configuration for initializing the C++20 media & processing engine.
#[derive(Debug, Clone, Copy)]
pub struct EngineConfig {
    pub frame_cache_max_bytes: usize,
    pub decode_threads: u32,
    pub prefer_hw_decode: bool,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            frame_cache_max_bytes: 256 * 1024 * 1024,
            decode_threads: 0,
            prefer_hw_decode: true,
        }
    }
}

/// Safe RAII handle to the C++20 `NleEngineHandle`.
pub struct NleEngine {
    raw: NonNull<sys::NleEngineHandle>,
}

// Safety: C++ MediaEngine synchronizes its internal LRU cache with std::mutex and atomics.
unsafe impl Send for NleEngine {}
unsafe impl Sync for NleEngine {}

impl NleEngine {
    pub fn new(config: EngineConfig) -> Result<Self, EngineError> {
        let c_cfg = sys::NleEngineConfig {
            frame_cache_max_bytes: config.frame_cache_max_bytes,
            decode_threads: config.decode_threads,
            prefer_hw_decode: u32::from(config.prefer_hw_decode),
        };
        let mut out: *mut sys::NleEngineHandle = std::ptr::null_mut();
        let status = unsafe { sys::nle_engine_create(&c_cfg, &mut out) };
        check_status(status)?;
        let raw = NonNull::new(out).ok_or(EngineError::Internal)?;
        Ok(Self { raw })
    }

    pub fn probe(&self, path: &str) -> Result<MediaInfo, EngineError> {
        let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
        let mut info = MediaInfo::default();
        let status = unsafe { sys::nle_media_probe(self.raw.as_ptr(), c_path.as_ptr(), &mut info) };
        check_status(status)?;
        Ok(info)
    }

    pub fn decode_frame_rgba8(&self, path: &str, pts_ticks: TimeTicks) -> Result<VideoFrame, EngineError> {
        let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
        let mut out_frame: *mut sys::NleFrameBuffer = std::ptr::null_mut();
        let status = unsafe {
            sys::nle_media_decode_frame_rgba8(
                self.raw.as_ptr(),
                c_path.as_ptr(),
                pts_ticks,
                &mut out_frame,
            )
        };
        check_status(status)?;
        let raw = NonNull::new(out_frame).ok_or(EngineError::Internal)?;
        let mut info = sys::NleFrameInfo::default();
        let info_status = unsafe { sys::nle_frame_buffer_info(raw.as_ptr(), &mut info) };
        if let Err(err) = check_status(info_status) {
            unsafe { sys::nle_frame_buffer_release(raw.as_ptr()) };
            return Err(err);
        }
        Ok(VideoFrame { raw, info })
    }

    pub fn extract_frame_ppm(&self, media_path: &str, pts_ticks: TimeTicks, output_path: &Path) -> Result<(), EngineError> {
        let c_media = CString::new(media_path).map_err(|_| EngineError::InteriorNul)?;
        let out_str = output_path.to_str().ok_or(EngineError::InvalidArg)?;
        let c_out = CString::new(out_str).map_err(|_| EngineError::InteriorNul)?;
        let status = unsafe {
            sys::nle_media_extract_frame_ppm(
                self.raw.as_ptr(),
                c_media.as_ptr(),
                pts_ticks,
                c_out.as_ptr(),
            )
        };
        check_status(status)
    }

    /// Generates a low-resolution proxy media URI/file for smooth 4K/8K editing.
    pub fn generate_proxy(
        &self,
        source_path: &str,
        output_dir: Option<&Path>,
        target_width: u32,
        target_height: u32,
        bitrate_kbps: u32,
    ) -> Result<String, EngineError> {
        let c_src = CString::new(source_path).map_err(|_| EngineError::InteriorNul)?;
        let c_dir = match output_dir {
            Some(d) => {
                let s = d.to_str().ok_or(EngineError::InvalidArg)?;
                Some(CString::new(s).map_err(|_| EngineError::InteriorNul)?)
            }
            None => None,
        };
        let cfg = sys::NleProxyConfig {
            target_width,
            target_height,
            bitrate_kbps,
        };
        let mut buf = vec![0 as c_char; 512];
        let status = unsafe {
            sys::nle_media_generate_proxy(
                self.raw.as_ptr(),
                c_src.as_ptr(),
                c_dir.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                &cfg,
                buf.as_mut_ptr(),
                buf.len(),
            )
        };
        check_status(status)?;
        let bytes: Vec<u8> = buf.into_iter().take_while(|&b| b != 0).map(|b| b as u8).collect();
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub fn cache_hits(&self) -> u64 {
        unsafe { sys::nle_media_cache_hits(self.raw.as_ptr()) }
    }

    pub fn cache_entries(&self) -> usize {
        unsafe { sys::nle_media_cache_entries(self.raw.as_ptr()) }
    }

    pub fn clear_cache(&self) {
        unsafe { sys::nle_media_cache_clear(self.raw.as_ptr()) }
    }
}

impl Drop for NleEngine {
    fn drop(&mut self) {
        unsafe { sys::nle_engine_destroy(self.raw.as_ptr()) }
    }
}

/// Zero-copy RAII view into a contiguous RGBA8 frame buffer owned by C++20 `nle-engine`.
pub struct VideoFrame {
    raw: NonNull<sys::NleFrameBuffer>,
    info: sys::NleFrameInfo,
}

unsafe impl Send for VideoFrame {}
unsafe impl Sync for VideoFrame {}

impl VideoFrame {
    pub fn width(&self) -> u32 {
        self.info.width
    }

    pub fn height(&self) -> u32 {
        self.info.height
    }

    pub fn stride_bytes(&self) -> u32 {
        self.info.stride_bytes
    }

    pub fn pts_ticks(&self) -> TimeTicks {
        self.info.pts_ticks
    }

    /// Zero-copy borrow of the underlying RGBA8 pixel bytes for direct `wgpu` texture upload.
    pub fn as_rgba_slice(&self) -> &[u8] {
        let ptr = unsafe { sys::nle_frame_buffer_data(self.raw.as_ptr()) };
        if ptr.is_null() || self.info.byte_len == 0 {
            return &[];
        }
        unsafe { slice::from_raw_parts(ptr, self.info.byte_len) }
    }
}

impl Drop for VideoFrame {
    fn drop(&mut self) {
        unsafe { sys::nle_frame_buffer_release(self.raw.as_ptr()) }
    }
}

/// Safe RAII handle to the lock-free 48kHz C++20 `AudioEngine`.
pub struct AudioEngine {
    raw: NonNull<sys::NleAudioEngineHandle>,
    channels: u32,
}

unsafe impl Send for AudioEngine {}

impl AudioEngine {
    pub fn new(sample_rate: u32, channels: u32, ring_capacity_frames: usize) -> Result<Self, EngineError> {
        let mut out: *mut sys::NleAudioEngineHandle = std::ptr::null_mut();
        let status = unsafe {
            sys::nle_audio_create(sample_rate, channels, ring_capacity_frames, &mut out)
        };
        check_status(status)?;
        let raw = NonNull::new(out).ok_or(EngineError::Internal)?;
        Ok(Self { raw, channels })
    }

    pub fn clock_samples(&self) -> u64 {
        unsafe { sys::nle_audio_clock_samples(self.raw.as_ptr()) }
    }

    pub fn clock_seconds(&self) -> f64 {
        unsafe { sys::nle_audio_clock_seconds(self.raw.as_ptr()) }
    }

    pub fn reset_clock(&self, sample_pos: u64) {
        unsafe { sys::nle_audio_clock_reset(self.raw.as_ptr(), sample_pos) }
    }

    pub fn set_dsp(&self, params: DspParams) -> Result<(), EngineError> {
        let status = unsafe { sys::nle_audio_set_dsp(self.raw.as_ptr(), &params) };
        check_status(status)
    }

    pub fn set_dsp_chain(&self, params: DspChainParams) -> Result<(), EngineError> {
        let status = unsafe { sys::nle_audio_set_dsp_chain(self.raw.as_ptr(), &params) };
        check_status(status)
    }

    pub fn meter_levels(&self) -> Result<AudioMeterLevels, EngineError> {
        let mut levels = AudioMeterLevels::default();
        let status = unsafe { sys::nle_audio_get_meter_levels(self.raw.as_ptr(), &mut levels) };
        check_status(status)?;
        Ok(levels)
    }

    pub fn push_pcm(&self, interleaved: &[f32]) -> Result<usize, EngineError> {
        let ch = self.channels as usize;
        if ch == 0 || interleaved.len() % ch != 0 {
            return Err(EngineError::InvalidArg);
        }
        let frames = interleaved.len() / ch;
        let mut written = 0usize;
        let status = unsafe {
            sys::nle_audio_push_pcm(self.raw.as_ptr(), interleaved.as_ptr(), frames, &mut written)
        };
        check_status(status)?;
        Ok(written)
    }

    pub fn render_mix(&self, out_interleaved: &mut [f32]) -> Result<(), EngineError> {
        let ch = self.channels as usize;
        if ch == 0 || out_interleaved.len() % ch != 0 {
            return Err(EngineError::InvalidArg);
        }
        let frames = out_interleaved.len() / ch;
        let status = unsafe {
            sys::nle_audio_render_mix(self.raw.as_ptr(), out_interleaved.as_mut_ptr(), frames)
        };
        check_status(status)
    }

    /// Returns `true` if `nle-engine` was compiled with `miniaudio` live playback support.
    pub fn has_miniaudio() -> bool {
        unsafe { sys::nle_audio_has_miniaudio() != 0 }
    }

    /// Starts the live `miniaudio` playback device pulling from this engine's SPSC ring buffer.
    pub fn start_device(&mut self) -> Result<(), EngineError> {
        let status = unsafe { sys::nle_audio_device_start(self.raw.as_ptr()) };
        check_status(status)
    }

    /// Stops and uninitializes the live `miniaudio` playback device if running.
    pub fn stop_device(&mut self) {
        unsafe { sys::nle_audio_device_stop(self.raw.as_ptr()) }
    }

    /// Returns `true` if the live `miniaudio` playback device is currently active.
    pub fn is_device_running(&self) -> bool {
        unsafe { sys::nle_audio_device_is_running(self.raw.as_ptr()) != 0 }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        unsafe { sys::nle_audio_destroy(self.raw.as_ptr()) }
    }
}

/// Computes downsampled `.peak` waveform bins using C++20 engine.
pub fn compute_peaks(
    interleaved_pcm: &[f32],
    channels: u32,
    frames_per_bin: usize,
) -> Result<Vec<PeakBin>, EngineError> {
    let ch = channels as usize;
    if ch == 0 || frames_per_bin == 0 || interleaved_pcm.len() % ch != 0 {
        return Err(EngineError::InvalidArg);
    }
    let frame_count = interleaved_pcm.len() / ch;
    let max_bins = frame_count.div_ceil(frames_per_bin).max(1);
    let mut bins = vec![PeakBin::default(); max_bins];
    let mut actual_bins = 0usize;
    let status = unsafe {
        sys::nle_audio_compute_peaks(
            interleaved_pcm.as_ptr(),
            frame_count,
            channels,
            frames_per_bin,
            bins.as_mut_ptr(),
            bins.len(),
            &mut actual_bins,
        )
    };
    check_status(status)?;
    bins.truncate(actual_bins);
    Ok(bins)
}

/// Safe RAII handle to a parsed 3D `.cube` LUT in C++20 `nle-engine`.
pub struct Lut3D {
    raw: NonNull<sys::NleLutHandle>,
}

// Safety: Lut3D is strictly immutable after parsing.
unsafe impl Send for Lut3D {}
unsafe impl Sync for Lut3D {}

impl Lut3D {
    pub fn from_cube_str(cube_text: &str) -> Result<Self, EngineError> {
        let mut out: *mut sys::NleLutHandle = std::ptr::null_mut();
        let status = unsafe {
            sys::nle_lut_load_cube_memory(
                cube_text.as_ptr() as *const c_char,
                cube_text.len(),
                &mut out,
            )
        };
        check_status(status)?;
        let raw = NonNull::new(out).ok_or(EngineError::Internal)?;
        Ok(Self { raw })
    }

    pub fn grid_size(&self) -> u32 {
        unsafe { sys::nle_lut_grid_size(self.raw.as_ptr()) }
    }

    pub fn apply_rgba8_inplace(
        &self,
        rgba: &mut [u8],
        width: u32,
        height: u32,
        intensity: f32,
    ) -> Result<(), EngineError> {
        let required = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or(EngineError::InvalidArg)?;
        if rgba.len() < required {
            return Err(EngineError::InvalidArg);
        }
        let status = unsafe {
            sys::nle_lut_apply_rgba8_inplace(
                self.raw.as_ptr(),
                rgba.as_mut_ptr(),
                width,
                height,
                intensity,
            )
        };
        check_status(status)
    }
}

impl Drop for Lut3D {
    fn drop(&mut self) {
        unsafe { sys::nle_lut_destroy(self.raw.as_ptr()) }
    }
}

/// Converts BT.709 limited-range NV12 planes into a tightly packed RGBA8 buffer.
pub fn nv12_to_rgba8(
    y_plane: &[u8],
    y_stride: u32,
    uv_plane: &[u8],
    uv_stride: u32,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, EngineError> {
    let out_stride = width.checked_mul(4).ok_or(EngineError::InvalidArg)?;
    let out_len = (out_stride as usize)
        .checked_mul(height as usize)
        .ok_or(EngineError::InvalidArg)?;
    let min_y = (y_stride as usize).saturating_mul(height as usize);
    let min_uv = (uv_stride as usize).saturating_mul(height.div_ceil(2) as usize);
    if y_plane.len() < min_y || uv_plane.len() < min_uv {
        return Err(EngineError::InvalidArg);
    }

    let mut rgba = vec![0u8; out_len];
    let status = unsafe {
        sys::nle_proc_nv12_to_rgba8(
            y_plane.as_ptr(),
            y_stride,
            uv_plane.as_ptr(),
            uv_stride,
            width,
            height,
            rgba.as_mut_ptr(),
            out_stride,
        )
    };
    check_status(status)?;
    Ok(rgba)
}

/// Rasterizes a closed polygon mask (normalized `[0, 1]` coordinates) into an 8-bit alpha buffer.
pub fn rasterize_polygon_mask(
    vertices: &[Vec2],
    width: u32,
    height: u32,
) -> Result<Vec<u8>, EngineError> {
    let len = (width as usize)
        .checked_mul(height as usize)
        .ok_or(EngineError::InvalidArg)?;
    let mut mask = vec![0u8; len];
    let status = unsafe {
        sys::nle_proc_rasterize_polygon_mask(
            vertices.as_ptr(),
            vertices.len(),
            width,
            height,
            mask.as_mut_ptr(),
        )
    };
    check_status(status)?;
    Ok(mask)
}

/// Applies HSL Secondary qualification & selective grading in-place on an RGBA8 image.
pub fn apply_hsl_secondary_rgba8(
    params: &nle_core::HslSecondaryParams,
    rgba: &mut [u8],
    width: u32,
    height: u32,
) -> Result<(), EngineError> {
    let required = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or(EngineError::InvalidArg)?;
    if rgba.len() < required {
        return Err(EngineError::InvalidArg);
    }
    let c_params = sys::NleHslSecondaryParams {
        hue_center_deg: params.hue_center_deg,
        hue_width_deg: params.hue_width_deg,
        sat_min: params.sat_min,
        sat_max: params.sat_max,
        lum_min: params.lum_min,
        lum_max: params.lum_max,
        softness: params.softness,
        hue_shift_deg: params.hue_shift_deg,
        sat_scale: params.sat_scale,
        lum_offset: params.lum_offset,
        show_mask: u32::from(params.show_mask),
    };
    let status = unsafe {
        sys::nle_proc_apply_hsl_secondary_rgba8(&c_params, rgba.as_mut_ptr(), width, height)
    };
    check_status(status)
}

/// Flattens and rasterizes a closed cubic Bezier mask with feathering and optional inversion.
pub fn rasterize_bezier_mask(
    vertices: &[nle_core::BezierMaskVertex],
    width: u32,
    height: u32,
    feather_px: f32,
    invert: bool,
) -> Result<Vec<u8>, EngineError> {
    let len = (width as usize)
        .checked_mul(height as usize)
        .ok_or(EngineError::InvalidArg)?;
    let c_verts: Vec<BezierVertex> = vertices
        .iter()
        .map(|v| BezierVertex {
            anchor: Vec2 { x: v.anchor[0], y: v.anchor[1] },
            handle_in: Vec2 { x: v.handle_in[0], y: v.handle_in[1] },
            handle_out: Vec2 { x: v.handle_out[0], y: v.handle_out[1] },
        })
        .collect();
    let mut mask = vec![0u8; len];
    let status = unsafe {
        sys::nle_proc_rasterize_bezier_mask(
            c_verts.as_ptr(),
            c_verts.len(),
            width,
            height,
            feather_px,
            u32::from(invert),
            mask.as_mut_ptr(),
        )
    };
    check_status(status)?;
    Ok(mask)
}

/// Applies an 8-bit alpha mask buffer to an RGBA8 frame in-place.
pub fn apply_mask_rgba8(
    rgba: &mut [u8],
    alpha_mask: &[u8],
    width: u32,
    height: u32,
) -> Result<(), EngineError> {
    let px = (width as usize)
        .checked_mul(height as usize)
        .ok_or(EngineError::InvalidArg)?;
    if alpha_mask.len() < px || rgba.len() < px.saturating_mul(4) {
        return Err(EngineError::InvalidArg);
    }
    let status = unsafe {
        sys::nle_proc_apply_mask_rgba8(rgba.as_mut_ptr(), alpha_mask.as_ptr(), width, height)
    };
    check_status(status)
}

/// Tracks a normalized 2D point from `prev_rgba` to `curr_rgba` via C++20 SAD block matching.
pub fn track_patch_rgba8(
    prev_rgba: &[u8],
    curr_rgba: &[u8],
    width: u32,
    height: u32,
    prev_center: [f32; 2],
    patch_radius_px: u32,
    search_radius_px: u32,
) -> Result<([f32; 2], f32), EngineError> {
    let required = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or(EngineError::InvalidArg)?;
    if prev_rgba.len() < required || curr_rgba.len() < required {
        return Err(EngineError::InvalidArg);
    }
    let mut next = Vec2::default();
    let mut confidence = 0.0_f32;
    let status = unsafe {
        sys::nle_proc_track_patch_rgba8(
            prev_rgba.as_ptr(),
            curr_rgba.as_ptr(),
            width,
            height,
            Vec2 { x: prev_center[0], y: prev_center[1] },
            patch_radius_px,
            search_radius_px,
            &mut next,
            &mut confidence,
        )
    };
    check_status(status)?;
    Ok(([next.x, next.y], confidence))
}

/// Safe descriptor for a single stereo track stem passed into `mix_audio_tracks`.
pub struct AudioStem<'a> {
    pub interleaved_stereo: &'a [f32],
    pub gain_db: f32,
    pub pan: f32,
    pub muted: bool,
    pub solo: bool,
}

/// Mixes multiple stereo stems using C++20 constant-power pan & solo/mute rules.
pub fn mix_audio_tracks(stems: &[AudioStem<'_>], frame_count: usize) -> Result<Vec<f32>, EngineError> {
    let c_tracks: Vec<sys::NleAudioMixTrack> = stems
        .iter()
        .map(|s| sys::NleAudioMixTrack {
            interleaved_pcm: s.interleaved_stereo.as_ptr(),
            frame_count: s.interleaved_stereo.len() / 2,
            gain_db: s.gain_db,
            pan: s.pan,
            muted: u32::from(s.muted),
            solo: u32::from(s.solo),
        })
        .collect();
    let mut out = vec![0.0_f32; frame_count * 2];
    let status = unsafe {
        sys::nle_audio_mix_tracks(c_tracks.as_ptr(), c_tracks.len(), out.as_mut_ptr(), frame_count)
    };
    check_status(status)?;
    Ok(out)
}

/// Returns `true` if `whisper.cpp` native library was compiled into `nle-engine`.
pub fn has_whisper() -> bool {
    unsafe { sys::nle_subtitle_has_whisper() != 0 }
}

/// Transcribes interleaved f32 PCM into `nle_core::SubtitleCue`s via C++20 Whisper or offline VAD.
pub fn transcribe_pcm_subtitles(
    interleaved_pcm: &[f32],
    sample_rate: u32,
    channels: u32,
    model_path: Option<&Path>,
    max_cues: usize,
) -> Result<Vec<nle_core::SubtitleCue>, EngineError> {
    let ch = channels as usize;
    if ch == 0 || interleaved_pcm.len() % ch != 0 || max_cues == 0 {
        return Err(EngineError::InvalidArg);
    }
    let frame_count = interleaved_pcm.len() / ch;
    let c_model = match model_path {
        Some(p) => {
            let s = p.to_str().ok_or(EngineError::InvalidArg)?;
            Some(CString::new(s).map_err(|_| EngineError::InteriorNul)?)
        }
        None => None,
    };
    let mut raw_cues = vec![sys::NleSubtitleCue::default(); max_cues];
    let mut actual = 0usize;
    let status = unsafe {
        sys::nle_subtitle_transcribe_pcm(
            interleaved_pcm.as_ptr(),
            frame_count,
            sample_rate,
            channels,
            c_model.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
            raw_cues.as_mut_ptr(),
            raw_cues.len(),
            &mut actual,
        )
    };
    check_status(status)?;
    let mut result = Vec::with_capacity(actual);
    for c in raw_cues.into_iter().take(actual) {
        let bytes: Vec<u8> = c
            .text
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| b as u8)
            .collect();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        result.push(nle_core::SubtitleCue::new(c.start_ticks, c.end_ticks, text));
    }
    Ok(result)
}

/// Returns `true` if ONNX Runtime C++ SDK was compiled into `nle-engine`.
pub fn has_onnxruntime() -> bool {
    unsafe { sys::nle_matting_has_onnxruntime() != 0 }
}

/// Computes an 8-bit foreground smart matte (ONNX Runtime when available, else fast chroma matte).
pub fn smart_matte_rgba8(
    rgba: &[u8],
    width: u32,
    height: u32,
    model_path: Option<&Path>,
    params: &nle_core::SmartMatteParams,
) -> Result<Vec<u8>, EngineError> {
    let px = (width as usize)
        .checked_mul(height as usize)
        .ok_or(EngineError::InvalidArg)?;
    if rgba.len() < px.saturating_mul(4) {
        return Err(EngineError::InvalidArg);
    }
    let c_model = match model_path {
        Some(p) => {
            let s = p.to_str().ok_or(EngineError::InvalidArg)?;
            Some(CString::new(s).map_err(|_| EngineError::InteriorNul)?)
        }
        None => None,
    };
    let c_params = sys::NleSmartMatteParams {
        key_r: params.key_color[0],
        key_g: params.key_color[1],
        key_b: params.key_color[2],
        _pad: 0,
        threshold: params.threshold,
        softness: params.softness,
        invert: u32::from(params.invert),
    };
    let mut mask = vec![0u8; px];
    let status = unsafe {
        sys::nle_proc_smart_matte_rgba8(
            rgba.as_ptr(),
            width,
            height,
            c_model.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
            &c_params,
            mask.as_mut_ptr(),
        )
    };
    check_status(status)?;
    Ok(mask)
}

/// Discovered VST3 audio plugin descriptor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vst3PluginDescriptor {
    pub name: String,
    pub path: String,
    pub is_builtin: bool,
}

/// Scans a directory for `.vst3` modules (plus built-in reference host DSP plugins).
pub fn vst3_scan_directory(dir: Option<&Path>) -> Result<Vec<Vst3PluginDescriptor>, EngineError> {
    let c_dir = match dir {
        Some(d) => {
            let s = d.to_str().ok_or(EngineError::InvalidArg)?;
            Some(CString::new(s).map_err(|_| EngineError::InteriorNul)?)
        }
        None => None,
    };
    let mut raw = vec![sys::NleVst3PluginInfo::default(); 32];
    let mut actual = 0usize;
    let status = unsafe {
        sys::nle_vst3_scan_directory(
            c_dir.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
            raw.as_mut_ptr(),
            raw.len(),
            &mut actual,
        )
    };
    check_status(status)?;
    let mut out = Vec::with_capacity(actual);
    for info in raw.into_iter().take(actual) {
        let name_b: Vec<u8> = info.name.iter().take_while(|&&b| b != 0).map(|&b| b as u8).collect();
        let path_b: Vec<u8> = info.path.iter().take_while(|&&b| b != 0).map(|&b| b as u8).collect();
        out.push(Vst3PluginDescriptor {
            name: String::from_utf8_lossy(&name_b).into_owned(),
            path: String::from_utf8_lossy(&path_b).into_owned(),
            is_builtin: info.is_builtin != 0,
        });
    }
    Ok(out)
}

/// Safe RAII handle to a loaded C++20 VST3 audio plugin instance.
pub struct Vst3Plugin {
    raw: NonNull<sys::NleVst3PluginHandle>,
}

unsafe impl Send for Vst3Plugin {}

impl Vst3Plugin {
    pub fn load(plugin_path: &str) -> Result<Self, EngineError> {
        let c_path = CString::new(plugin_path).map_err(|_| EngineError::InteriorNul)?;
        let mut out: *mut sys::NleVst3PluginHandle = std::ptr::null_mut();
        let status = unsafe { sys::nle_vst3_load_plugin(c_path.as_ptr(), &mut out) };
        check_status(status)?;
        let raw = NonNull::new(out).ok_or(EngineError::Internal)?;
        Ok(Self { raw })
    }

    pub fn param_count(&self) -> u32 {
        unsafe { sys::nle_vst3_param_count(self.raw.as_ptr()) }
    }

    pub fn set_param(&self, index: u32, normalized_value: f32) -> Result<(), EngineError> {
        let status = unsafe { sys::nle_vst3_set_param(self.raw.as_ptr(), index, normalized_value) };
        check_status(status)
    }

    pub fn get_param(&self, index: u32) -> Result<f32, EngineError> {
        let mut val = 0.0_f32;
        let status = unsafe { sys::nle_vst3_get_param(self.raw.as_ptr(), index, &mut val) };
        check_status(status)?;
        Ok(val)
    }

    pub fn process_stereo(&self, interleaved_stereo: &mut [f32]) -> Result<(), EngineError> {
        if interleaved_stereo.len() % 2 != 0 {
            return Err(EngineError::InvalidArg);
        }
        let frames = interleaved_stereo.len() / 2;
        let status = unsafe {
            sys::nle_vst3_process_stereo(
                self.raw.as_ptr(),
                interleaved_stereo.as_mut_ptr(),
                frames,
            )
        };
        check_status(status)
    }
}

impl Drop for Vst3Plugin {
    fn drop(&mut self) {
        unsafe { sys::nle_vst3_unload_plugin(self.raw.as_ptr()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_engine_decode_cache_and_zero_copy_slice() {
        assert_eq!(engine_version(), (0, 1, 0));
        let engine = NleEngine::new(EngineConfig::default()).expect("engine create");
        let uri = "synthetic://bars?w=64&h=36&fps=30&dur=5";
        let info = engine.probe(uri).expect("probe");
        assert_eq!(info.width, 64);
        assert_eq!(info.height, 36);

        let f1 = engine.decode_frame_rgba8(uri, 0).expect("decode f1");
        assert_eq!(f1.width(), 64);
        assert_eq!(f1.as_rgba_slice().len(), 64 * 36 * 4);
        assert_eq!(f1.as_rgba_slice()[3], 255);

        let _f2 = engine.decode_frame_rgba8(uri, 0).expect("decode f2 cached");
        assert_eq!(engine.cache_hits(), 1);
    }

    #[test]
    fn ffi_audio_clock_dsp_and_peaks() {
        let audio = AudioEngine::new(48_000, 2, 256).expect("audio create");
        let input = vec![0.5f32; 64 * 2];
        let pushed = audio.push_pcm(&input).expect("push pcm");
        assert_eq!(pushed, 64);

        audio
            .set_dsp(DspParams {
                gain_db: 0.0,
                limiter_ceiling: 0.95,
                muted: 0,
            })
            .expect("set dsp");

        let mut out = vec![0.0f32; 64 * 2];
        audio.render_mix(&mut out).expect("render mix");
        assert!((out[0] - 0.5).abs() < 1e-4);
        assert_eq!(audio.clock_samples(), 64);

        let peaks = compute_peaks(&input, 2, 32).expect("peaks");
        assert_eq!(peaks.len(), 2);
        assert!((peaks[0].max_sample - 0.5).abs() < 1e-5);
    }

    #[test]
    fn ffi_lut3d_and_nv12_and_mask() {
        let swap_cube = "\
LUT_3D_SIZE 2
0.0 0.0 0.0
0.0 0.0 1.0
0.0 1.0 0.0
0.0 1.0 1.0
1.0 0.0 0.0
1.0 0.0 1.0
1.0 1.0 0.0
1.0 1.0 1.0
";
        let lut = Lut3D::from_cube_str(swap_cube).expect("parse cube");
        assert_eq!(lut.grid_size(), 2);

        let mut rgba = [200u8, 100, 50, 255];
        lut.apply_rgba8_inplace(&mut rgba, 1, 1, 1.0).expect("apply lut");
        assert!((rgba[0] as i16 - 50).abs() <= 1);
        assert!((rgba[2] as i16 - 200).abs() <= 1);

        let y = [16u8, 235, 16, 235];
        let uv = [128u8, 128];
        let converted = nv12_to_rgba8(&y, 2, &uv, 2, 2, 2).expect("nv12");
        assert_eq!(&converted[0..4], &[0, 0, 0, 255]);
        assert_eq!(&converted[4..8], &[255, 255, 255, 255]);

        let quad = [
            Vec2 { x: 0.25, y: 0.25 },
            Vec2 { x: 0.75, y: 0.25 },
            Vec2 { x: 0.75, y: 0.75 },
            Vec2 { x: 0.25, y: 0.75 },
        ];
        let mask = rasterize_polygon_mask(&quad, 16, 16).expect("mask");
        assert_eq!(mask[0], 0);
        assert_eq!(mask[8 * 16 + 8], 255);
    }

    #[test]
    fn ffi_audio_device_lifecycle_and_spsc_guard() {
        let mut audio = AudioEngine::new(48_000, 2, 1024).expect("audio create");
        assert!(!audio.is_device_running());

        let has_ma = AudioEngine::has_miniaudio();
        let res = audio.start_device();
        if !has_ma {
            assert_eq!(res, Err(EngineError::Unsupported));
            assert!(!audio.is_device_running());
        } else {
            assert!(res.is_ok() || res == Err(EngineError::Io));
            if res.is_ok() {
                assert!(audio.is_device_running());
                // Idempotent start
                assert!(audio.start_device().is_ok());
                // SPSC guard rejects manual render_mix while live device runs
                let mut buf = [0.0f32; 16];
                assert_eq!(audio.render_mix(&mut buf), Err(EngineError::Internal));
                audio.stop_device();
                assert!(!audio.is_device_running());
                assert!(audio.render_mix(&mut buf).is_ok());
            }
        }
    }

    #[test]
    fn ffi_phase3_hsl_bezier_tracker_dsp_chain_and_subtitles() {
        // HSL secondary
        let mut px = [255u8, 0, 0, 255, 0, 255, 0, 255];
        let hsl = nle_core::HslSecondaryParams {
            enabled: true,
            hue_center_deg: 0.0,
            hue_width_deg: 30.0,
            hue_shift_deg: 240.0,
            ..Default::default()
        };
        apply_hsl_secondary_rgba8(&hsl, &mut px, 2, 1).expect("hsl");
        assert!(px[2] > 230 && px[5] > 240);

        // Bezier mask + apply_mask_rgba8
        let mask = rasterize_bezier_mask(
            &nle_core::BezierMaskData::default_ellipse_vertices(),
            32,
            32,
            2.0,
            false,
        )
        .expect("bezier mask");
        assert_eq!(mask[16 * 32 + 16], 255);
        assert_eq!(mask[0], 0);

        let mut frame = vec![200u8; 32 * 32 * 4];
        apply_mask_rgba8(&mut frame, &mask, 32, 32).expect("apply mask");
        assert_eq!(frame[0], 0);
        assert_eq!(frame[(16 * 32 + 16) * 4], 200);

        // DSP chain + VU meter + multi-track mixer
        let audio = AudioEngine::new(48_000, 2, 1024).expect("audio");
        audio
            .set_dsp_chain(DspChainParams {
                gain_db: 0.0,
                limiter_ceiling: 0.95,
                muted: 0,
                eq_low_db: 2.0,
                eq_mid_db: 0.0,
                eq_high_db: 1.5,
                comp_threshold_db: -12.0,
                comp_ratio: 3.0,
                denoise_floor_db: -48.0,
                denoise_strength: 0.5,
            })
            .expect("dsp chain");
        let pcm: Vec<f32> = (0..256)
            .flat_map(|i| {
                let s = 0.5 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 48_000.0).sin();
                [s, s * 0.5]
            })
            .collect();
        audio.push_pcm(&pcm).expect("push");
        let mut out = vec![0.0f32; 256 * 2];
        audio.render_mix(&mut out).expect("render");
        let meters = audio.meter_levels().expect("meters");
        assert!(meters.peak_l > meters.peak_r && meters.rms_l > 0.05);

        let mixed = mix_audio_tracks(
            &[AudioStem {
                interleaved_stereo: &pcm,
                gain_db: 0.0,
                pan: -1.0,
                muted: false,
                solo: false,
            }],
            64,
        )
        .expect("mix");
        assert!(mixed[2].abs() > mixed[3].abs());

        // Offline VAD subtitles
        let sr = 16_000u32;
        let mut speech = vec![0.0f32; sr as usize];
        for (i, s) in speech.iter_mut().enumerate().skip(3200).take(6400) {
            *s = 0.3 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin();
        }
        let cues = transcribe_pcm_subtitles(&speech, sr, 1, None, 8).expect("subtitles");
        assert_eq!(cues.len(), 1);
        assert!(cues[0].end_ticks > cues[0].start_ticks);
    }

    #[test]
    fn ffi_phase4_proxy_smart_matting_and_vst3_host() {
        let engine = NleEngine::new(EngineConfig::default()).expect("engine");
        let proxy_uri = engine
            .generate_proxy("synthetic://bars?w=1280&h=720&fps=30&dur=5", None, 320, 180, 1500)
            .expect("proxy");
        let info = engine.probe(&proxy_uri).expect("probe proxy");
        assert_eq!((info.width, info.height), (320, 180));

        let px = [24u8, 196, 40, 255, 220, 40, 40, 255];
        let matte = smart_matte_rgba8(&px, 2, 1, None, &nle_core::SmartMatteParams::default())
            .expect("smart matte");
        assert_eq!(matte[0], 0);
        assert_eq!(matte[1], 255);

        let scanned = vst3_scan_directory(None).expect("scan vst3");
        assert!(scanned.len() >= 2);
        let vst = Vst3Plugin::load("builtin://stereo-widener").expect("load vst3");
        vst.set_param(0, 0.0).expect("set width=0");
        assert!((vst.get_param(0).expect("get") - 0.0).abs() < 1e-6);
        let mut stereo = [0.8f32, 0.2, 0.6, -0.2];
        vst.process_stereo(&mut stereo).expect("process");
        assert!((stereo[0] - 0.5).abs() < 1e-4 && (stereo[1] - 0.5).abs() < 1e-4);
    }
}
