//! Memory-safe RAII Rust wrapper over the C++20 `nle-engine` C ABI (`nle_engine_c_api.h`).

pub mod interop;
pub mod native_media;
pub mod native_prores;
pub use native_media::{NativeMediaDecoder, NativeMediaInfo, NativeNv12Frame};
pub mod pro_enrich;
pub mod raster_ext;
pub mod sys;

#[derive(Debug, Clone, Copy, Default)]
pub struct FxParams {
    pub p0: f32,
    pub p1: f32,
    pub p2: f32,
    pub color_rgb: [u8; 3],
    pub invert_mask: bool,
}

pub fn apply_fx_rgba8(
    fx_kind: u32,
    params: FxParams,
    rgba: &mut [u8],
    width: u32,
    height: u32,
) -> Result<(), EngineError> {
    if rgba.len() < (width as usize) * (height as usize) * 4 {
        return Err(EngineError::InvalidArg);
    }
    let c_params = sys::NleFxParams {
        p0: params.p0,
        p1: params.p1,
        p2: params.p2,
        color_r: params.color_rgb[0],
        color_g: params.color_rgb[1],
        color_b: params.color_rgb[2],
        invert_mask: u32::from(params.invert_mask),
    };
    check_status(unsafe {
        sys::nle_proc_apply_fx_rgba8(fx_kind, &c_params, rgba.as_mut_ptr(), width, height)
    })
}

pub fn apply_transition_rgba8(
    transition_kind: u32,
    progress: f32,
    from_rgba: &[u8],
    to_rgba: &[u8],
    out_rgba: &mut [u8],
    width: u32,
    height: u32,
) -> Result<(), EngineError> {
    let need = (width as usize) * (height as usize) * 4;
    if from_rgba.len() < need || to_rgba.len() < need || out_rgba.len() < need {
        return Err(EngineError::InvalidArg);
    }
    check_status(unsafe {
        sys::nle_proc_apply_transition_rgba8(
            transition_kind,
            progress,
            from_rgba.as_ptr(),
            to_rgba.as_ptr(),
            out_rgba.as_mut_ptr(),
            width,
            height,
        )
    })
}

#[derive(Debug, Clone, Copy)]
pub struct TransformCompositeParams {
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

impl Default for TransformCompositeParams {
    fn default() -> Self {
        Self {
            pos_x: 0.0,
            pos_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_deg: 0.0,
            anchor_x: 0.5,
            anchor_y: 0.5,
            crop_left: 0.0,
            crop_right: 0.0,
            crop_top: 0.0,
            crop_bottom: 0.0,
            opacity: 1.0,
            blend_mode: 0,
        }
    }
}

pub fn composite_transform_rgba8(
    src_rgba: &[u8],
    src_w: u32,
    src_h: u32,
    dst_rgba: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    params: TransformCompositeParams,
) -> Result<(), EngineError> {
    let need_src = (src_w as usize) * (src_h as usize) * 4;
    let need_dst = (dst_w as usize) * (dst_h as usize) * 4;
    if src_rgba.len() < need_src || dst_rgba.len() < need_dst {
        return Err(EngineError::InvalidArg);
    }
    let c_params = sys::NleTransformCompositeParams {
        pos_x: params.pos_x,
        pos_y: params.pos_y,
        scale_x: params.scale_x,
        scale_y: params.scale_y,
        rotation_deg: params.rotation_deg,
        anchor_x: params.anchor_x,
        anchor_y: params.anchor_y,
        crop_left: params.crop_left,
        crop_right: params.crop_right,
        crop_top: params.crop_top,
        crop_bottom: params.crop_bottom,
        opacity: params.opacity,
        blend_mode: params.blend_mode,
    };
    check_status(unsafe {
        sys::nle_proc_composite_transform_rgba8(
            src_rgba.as_ptr(),
            src_w,
            src_h,
            dst_rgba.as_mut_ptr(),
            dst_w,
            dst_h,
            &c_params,
        )
    })
}

#[derive(Debug, Clone, Copy)]
pub struct BeatMarker {
    pub time_sec: f64,
    pub strength: f32,
    pub is_downbeat: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct SilenceRange {
    pub start_sec: f64,
    pub end_sec: f64,
}

pub fn detect_beats_pcm_f32(
    interleaved_pcm: &[f32],
    channels: u32,
    sample_rate_hz: u32,
) -> Result<(f32, Vec<BeatMarker>), EngineError> {
    if channels == 0 || sample_rate_hz == 0 || interleaved_pcm.is_empty() {
        return Ok((120.0, Vec::new()));
    }
    let frames = interleaved_pcm.len() / channels as usize;
    let mut buf = vec![sys::NleBeatMarker::default(); 2048];
    let mut count = 0usize;
    let mut bpm = 120.0f32;
    check_status(unsafe {
        sys::nle_audio_detect_beats(
            interleaved_pcm.as_ptr(),
            frames,
            channels,
            sample_rate_hz,
            buf.as_mut_ptr(),
            buf.len(),
            &mut count,
            &mut bpm,
        )
    })?;
    let n = count.min(buf.len());
    let markers = buf[..n]
        .iter()
        .map(|b| BeatMarker {
            time_sec: b.time_sec,
            strength: b.strength,
            is_downbeat: b.is_downbeat != 0,
        })
        .collect();
    Ok((bpm, markers))
}

pub fn detect_silences_pcm_f32(
    interleaved_pcm: &[f32],
    channels: u32,
    sample_rate_hz: u32,
    threshold_db: f32,
    min_silence_ms: f32,
    padding_ms: f32,
) -> Result<Vec<SilenceRange>, EngineError> {
    if channels == 0 || sample_rate_hz == 0 || interleaved_pcm.is_empty() {
        return Ok(Vec::new());
    }
    let frames = interleaved_pcm.len() / channels as usize;
    let mut buf = vec![sys::NleSilenceRange::default(); 1024];
    let mut count = 0usize;
    check_status(unsafe {
        sys::nle_audio_detect_silences(
            interleaved_pcm.as_ptr(),
            frames,
            channels,
            sample_rate_hz,
            threshold_db,
            min_silence_ms,
            padding_ms,
            buf.as_mut_ptr(),
            buf.len(),
            &mut count,
        )
    })?;
    let n = count.min(buf.len());
    Ok(buf[..n]
        .iter()
        .map(|r| SilenceRange {
            start_sec: r.start_sec,
            end_sec: r.end_sec,
        })
        .collect())
}

use std::ffi::{c_char, CStr, CString};
use std::path::Path;
use std::ptr::{self, NonNull};
use std::slice;

use nle_core::TimeTicks;
use thiserror::Error;

pub use native_prores::{
    CodecKind, ColorMatrix, ColorRange, MovSampleInfo, NativeMovDemuxer, NativeMovInfo,
    ProResDctFrame, ProResDctInfo, ProResDecoder,
};

pub use sys::{
    NleAudioMeterLevels as AudioMeterLevels, NleBezierVertex as BezierVertex,
    NleBrushStroke as BrushStroke, NleDspChainParams as DspChainParams, NleDspParams as DspParams,
    NleHslSecondaryParams as HslSecondaryParamsC, NleLoudnessMetrics as LoudnessMetrics,
    NleMediaExportConfig as MediaExportConfig, NleMediaInfo as MediaInfo,
    NleMidiRealtimeEvent as MidiRealtimeEvent, NleMidiSynthMode as MidiSynthMode,
    NlePeakBin as PeakBin, NlePolySynthParams as PolySynthParams,
    NleRasterBlendMode as RasterBlendMode, NleSpectralRegion as SpectralRegion, NleStatus,
    NleVec2 as Vec2,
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

    pub fn decode_frame_nv12(
        &self,
        path: &str,
        pts_ticks: TimeTicks,
    ) -> Result<Nv12VideoFrame, EngineError> {
        let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
        let mut out_frame: *mut sys::NleNv12FrameBuffer = std::ptr::null_mut();
        let status = unsafe {
            sys::nle_media_decode_frame_nv12(
                self.raw.as_ptr(),
                c_path.as_ptr(),
                pts_ticks,
                &mut out_frame,
            )
        };
        check_status(status)?;
        let raw = NonNull::new(out_frame).ok_or(EngineError::Internal)?;
        let mut info = sys::NleNv12FrameInfo::default();
        let info_status = unsafe { sys::nle_nv12_frame_buffer_info(raw.as_ptr(), &mut info) };
        if let Err(err) = check_status(info_status) {
            unsafe { sys::nle_nv12_frame_buffer_release(raw.as_ptr()) };
            return Err(err);
        }
        Ok(Nv12VideoFrame { raw, info })
    }

    /// Queries the active/last decode backend selected for `path` (or the most recent session if `None`).
    pub fn decode_backend_info(&self, path: Option<&str>) -> Result<DecodeBackendInfo, EngineError> {
        let c_path = match path {
            Some(p) => Some(CString::new(p).map_err(|_| EngineError::InteriorNul)?),
            None => None,
        };
        let mut raw_info = sys::NleDecodeBackendInfo::default();
        let status = unsafe {
            sys::nle_media_decode_backend_info(
                self.raw.as_ptr(),
                c_path.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                &mut raw_info,
            )
        };
        check_status(status)?;
        let to_string = |buf: &[c_char]| -> String {
            let bytes: Vec<u8> = buf.iter().take_while(|&&b| b != 0).map(|&b| b as u8).collect();
            String::from_utf8_lossy(&bytes).into_owned()
        };
        Ok(DecodeBackendInfo {
            is_hardware: raw_info.is_hardware != 0,
            decode_threads: raw_info.decode_threads,
            backend_name: to_string(&raw_info.backend_name),
            codec_name: to_string(&raw_info.codec_name),
        })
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

/// Active media decoder backend telemetry (hardware vs software decode).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeBackendInfo {
    pub is_hardware: bool,
    pub decode_threads: u32,
    pub backend_name: String,
    pub codec_name: String,
}

/// Zero-copy RAII view into a tightly-packed NV12 (Y + interleaved UV) frame owned by C++20 `nle-engine`.
pub struct Nv12VideoFrame {
    raw: NonNull<sys::NleNv12FrameBuffer>,
    info: sys::NleNv12FrameInfo,
}

unsafe impl Send for Nv12VideoFrame {}
unsafe impl Sync for Nv12VideoFrame {}

impl Nv12VideoFrame {
    pub fn width(&self) -> u32 {
        self.info.width
    }

    pub fn height(&self) -> u32 {
        self.info.height
    }

    pub fn y_stride(&self) -> u32 {
        self.info.y_stride
    }

    pub fn uv_stride(&self) -> u32 {
        self.info.uv_stride
    }

    /// 0 = BT.601, 1 = BT.709, 2 = BT.2020.
    pub fn color_matrix(&self) -> u32 {
        self.info.color_matrix
    }

    /// 0 = Full range, 1 = Limited (studio/TV) range.
    pub fn color_range(&self) -> u32 {
        self.info.color_range
    }

    pub fn pts_ticks(&self) -> TimeTicks {
        self.info.pts_ticks
    }

    /// Zero-copy borrow of the tightly-packed Y luma plane (`width * height` bytes).
    pub fn y_plane(&self) -> &[u8] {
        let ptr = unsafe { sys::nle_nv12_frame_buffer_y_data(self.raw.as_ptr()) };
        if ptr.is_null() || self.info.y_byte_len == 0 {
            return &[];
        }
        unsafe { slice::from_raw_parts(ptr, self.info.y_byte_len) }
    }

    /// Zero-copy borrow of the tightly-packed interleaved UV chroma plane (`width * (height / 2)` bytes).
    pub fn uv_plane(&self) -> &[u8] {
        let ptr = unsafe { sys::nle_nv12_frame_buffer_uv_data(self.raw.as_ptr()) };
        if ptr.is_null() || self.info.uv_byte_len == 0 {
            return &[];
        }
        unsafe { slice::from_raw_parts(ptr, self.info.uv_byte_len) }
    }
}

impl Drop for Nv12VideoFrame {
    fn drop(&mut self) {
        unsafe { sys::nle_nv12_frame_buffer_release(self.raw.as_ptr()) }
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

    pub fn start_capture(&mut self) -> Result<(), EngineError> {
        let st = unsafe { sys::nle_audio_capture_start(self.raw.as_ptr()) };
        check_status(st)
    }

    pub fn stop_capture(&mut self) {
        unsafe { sys::nle_audio_capture_stop(self.raw.as_ptr()) }
    }

    pub fn is_capture_running(&self) -> bool {
        unsafe { sys::nle_audio_capture_is_running(self.raw.as_ptr()) != 0 }
    }

    pub fn read_captured_pcm(&mut self, out: &mut [f32], max_frames: usize) -> usize {
        unsafe { sys::nle_audio_capture_read_pcm(self.raw.as_ptr(), out.as_mut_ptr(), max_frames) }
    }

    pub fn capture_level_db(&self) -> f32 {
        unsafe { sys::nle_audio_capture_get_level_db(self.raw.as_ptr()) }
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

    pub fn process_midi_stereo(
        &self,
        events: &[MidiRealtimeEvent],
        interleaved_stereo: &mut [f32],
        sample_rate: u32,
    ) -> Result<(), EngineError> {
        if interleaved_stereo.len() % 2 != 0 {
            return Err(EngineError::InvalidArg);
        }
        let frames = interleaved_stereo.len() / 2;
        check_status(unsafe {
            sys::nle_vst3_process_midi_stereo(
                self.raw.as_ptr(),
                if events.is_empty() { ptr::null() } else { events.as_ptr() },
                events.len(),
                interleaved_stereo.as_mut_ptr(),
                frames,
                sample_rate,
            )
        })
    }

    pub(crate) fn as_raw_ptr(&self) -> *mut sys::NleVst3PluginHandle {
        self.raw.as_ptr()
    }
}

/* ==================== Phase 5: Eval, PNG/Base64, Export & MIDI FFI ==================== */

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiDeviceInfo {
    pub device_index: u32,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct ImportedMidiFile {
    pub notes: Vec<nle_core::MidiNote>,
    pub tempos: Vec<nle_core::TempoChange>,
    pub duration_ticks: i64,
}

fn to_c_tempos(changes: &[nle_core::TempoChange]) -> Vec<sys::NleTempoChange> {
    changes
        .iter()
        .map(|c| sys::NleTempoChange {
            tick: c.tick,
            bpm: c.bpm,
            numerator: c.numerator,
            denominator: c.denominator,
        })
        .collect()
}

fn to_c_notes(notes: &[nle_core::MidiNote]) -> Vec<sys::NleMidiNote> {
    notes
        .iter()
        .map(|n| sys::NleMidiNote {
            start_tick: n.start_tick,
            duration_tick: n.duration_tick,
            pitch: n.pitch,
            velocity: n.velocity,
            channel: n.channel,
            _pad: 0,
        })
        .collect()
}

fn to_c_cc(cc_events: &[nle_core::MidiCcEvent]) -> Vec<sys::NleMidiCcEvent> {
    cc_events
        .iter()
        .map(|c| sys::NleMidiCcEvent {
            tick: c.tick,
            controller: c.controller,
            value: c.value,
            channel: c.channel,
            _pad: 0,
        })
        .collect()
}

fn to_c_bends(bends: &[nle_core::MidiPitchBendEvent]) -> Vec<sys::NleMidiPitchBendEvent> {
    bends
        .iter()
        .map(|b| sys::NleMidiPitchBendEvent {
            tick: b.tick,
            value: b.value,
            channel: b.channel,
            _pad: 0,
        })
        .collect()
}

pub fn eval_cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    unsafe { sys::nle_eval_cubic_bezier(x1, y1, x2, y2, t) }
}

pub fn eval_midi_tick_to_sample(
    changes: &[nle_core::TempoChange],
    midi_tick: i64,
    sample_rate: u32,
) -> Result<i64, EngineError> {
    let c_tempos = to_c_tempos(changes);
    let mut out = 0i64;
    check_status(unsafe {
        sys::nle_eval_midi_tick_to_sample(
            if c_tempos.is_empty() { ptr::null() } else { c_tempos.as_ptr() },
            c_tempos.len(),
            midi_tick,
            sample_rate,
            &mut out,
        )
    })?;
    Ok(out)
}

pub fn eval_sample_to_midi_tick(
    changes: &[nle_core::TempoChange],
    sample_index: i64,
    sample_rate: u32,
) -> Result<i64, EngineError> {
    let c_tempos = to_c_tempos(changes);
    let mut out = 0i64;
    check_status(unsafe {
        sys::nle_eval_sample_to_midi_tick(
            if c_tempos.is_empty() { ptr::null() } else { c_tempos.as_ptr() },
            c_tempos.len(),
            sample_index,
            sample_rate,
            &mut out,
        )
    })?;
    Ok(out)
}

pub fn has_stb_image_write() -> bool {
    unsafe { sys::nle_proc_has_stb_image_write() != 0 }
}

pub fn encode_rgba8_to_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, EngineError> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or(EngineError::InvalidArg)?;
    if rgba.len() < expected || width == 0 || height == 0 {
        return Err(EngineError::InvalidArg);
    }
    let mut out = vec![0u8; expected + 1024];
    let mut len = 0usize;
    let st = unsafe {
        sys::nle_proc_encode_rgba8_to_png(rgba.as_ptr(), width, height, out.as_mut_ptr(), out.len(), &mut len)
    };
    if st == NleStatus::ErrOutOfMemory && len > 0 {
        out.resize(len, 0);
        check_status(unsafe {
            sys::nle_proc_encode_rgba8_to_png(rgba.as_ptr(), width, height, out.as_mut_ptr(), out.len(), &mut len)
        })?;
    } else {
        check_status(st)?;
    }
    out.truncate(len);
    Ok(out)
}

pub fn encode_rgba8_to_base64_png(rgba: &[u8], width: u32, height: u32) -> Result<String, EngineError> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or(EngineError::InvalidArg)?;
    if rgba.len() < expected || width == 0 || height == 0 {
        return Err(EngineError::InvalidArg);
    }
    let mut out = vec![0u8; (expected * 4 / 3) + 2048];
    let mut len = 0usize;
    let st = unsafe {
        sys::nle_proc_encode_rgba8_to_base64_png(
            rgba.as_ptr(),
            width,
            height,
            out.as_mut_ptr() as *mut c_char,
            out.len(),
            &mut len,
        )
    };
    if st == NleStatus::ErrOutOfMemory && len > 0 {
        out.resize(len + 1, 0);
        check_status(unsafe {
            sys::nle_proc_encode_rgba8_to_base64_png(
                rgba.as_ptr(),
                width,
                height,
                out.as_mut_ptr() as *mut c_char,
                out.len(),
                &mut len,
            )
        })?;
    } else {
        check_status(st)?;
    }
    out.truncate(len);
    String::from_utf8(out).map_err(|_| EngineError::Internal)
}

impl NleEngine {
    pub fn export_video_audio(
        &self,
        output_path: &str,
        config: MediaExportConfig,
        video_frames_rgba8: &[&[u8]],
        interleaved_audio_pcm: &[f32],
    ) -> Result<(), EngineError> {
        let c_out = CString::new(output_path).map_err(|_| EngineError::InteriorNul)?;
        let ptrs: Vec<*const u8> = video_frames_rgba8.iter().map(|f| f.as_ptr()).collect();
        let ch = config.audio_channels.max(1) as usize;
        let audio_frames = interleaved_audio_pcm.len() / ch;
        check_status(unsafe {
            sys::nle_media_export_video_audio(
                self.raw.as_ptr(),
                c_out.as_ptr(),
                &config,
                if ptrs.is_empty() { ptr::null() } else { ptrs.as_ptr() },
                ptrs.len(),
                if interleaved_audio_pcm.is_empty() {
                    ptr::null()
                } else {
                    interleaved_audio_pcm.as_ptr()
                },
                audio_frames,
            )
        })
    }
}

pub fn has_tinysoundfont() -> bool {
    unsafe { sys::nle_midi_has_tsf() != 0 }
}

pub fn midi_list_input_devices() -> Result<Vec<MidiDeviceInfo>, EngineError> {
    let mut raw = vec![
        sys::NleMidiDeviceInfo {
            device_index: 0,
            name: [0; 128],
        };
        32
    ];
    let mut count = 0usize;
    check_status(unsafe {
        sys::nle_midi_list_input_devices(raw.as_mut_ptr(), raw.len(), &mut count)
    })?;
    Ok(raw[..count]
        .iter()
        .map(|d| MidiDeviceInfo {
            device_index: d.device_index,
            name: unsafe { CStr::from_ptr(d.name.as_ptr()) }
                .to_string_lossy()
                .into_owned(),
        })
        .collect())
}

pub fn midi_import_smf_file(path: &str) -> Result<ImportedMidiFile, EngineError> {
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    let mut raw_notes = vec![sys::NleMidiNote::default(); 4096];
    let mut note_count = 0usize;
    let mut raw_tempos = vec![sys::NleTempoChange::default(); 128];
    let mut tempo_count = 0usize;
    let mut duration_ticks = 0i64;
    check_status(unsafe {
        sys::nle_midi_import_smf_file(
            c_path.as_ptr(),
            raw_notes.as_mut_ptr(),
            raw_notes.len(),
            &mut note_count,
            raw_tempos.as_mut_ptr(),
            raw_tempos.len(),
            &mut tempo_count,
            &mut duration_ticks,
        )
    })?;
    let notes = raw_notes[..note_count]
        .iter()
        .map(|n| nle_core::MidiNote::new(n.start_tick, n.duration_tick, n.pitch, n.velocity, n.channel))
        .collect();
    let tempos = raw_tempos[..tempo_count]
        .iter()
        .map(|t| nle_core::TempoChange {
            tick: t.tick,
            bpm: t.bpm,
            numerator: t.numerator,
            denominator: t.denominator,
        })
        .collect();
    Ok(ImportedMidiFile {
        notes,
        tempos,
        duration_ticks,
    })
}

pub fn midi_export_smf_file(
    path: &str,
    notes: &[nle_core::MidiNote],
    cc_events: &[nle_core::MidiCcEvent],
    tempos: &[nle_core::TempoChange],
) -> Result<(), EngineError> {
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    let c_notes = to_c_notes(notes);
    let c_cc = to_c_cc(cc_events);
    let c_tempos = to_c_tempos(tempos);
    check_status(unsafe {
        sys::nle_midi_export_smf_file(
            c_path.as_ptr(),
            if c_notes.is_empty() { ptr::null() } else { c_notes.as_ptr() },
            c_notes.len(),
            if c_cc.is_empty() { ptr::null() } else { c_cc.as_ptr() },
            c_cc.len(),
            if c_tempos.is_empty() { ptr::null() } else { c_tempos.as_ptr() },
            c_tempos.len(),
        )
    })
}

/// Safe RAII handle to a standalone C++20 MIDI Engine.
pub struct MidiEngine {
    raw: NonNull<sys::NleMidiEngineHandle>,
}

unsafe impl Send for MidiEngine {}
unsafe impl Sync for MidiEngine {}

impl Drop for MidiEngine {
    fn drop(&mut self) {
        unsafe { sys::nle_midi_destroy(self.raw.as_ptr()) };
    }
}

impl AudioEngine {
    /// Returns a safe non-owning handle bound to this `AudioEngine`'s embedded lock-free MIDI synth.
    pub fn midi_engine(&self) -> Option<BorrowedMidiEngine<'_>> {
        let raw = unsafe { sys::nle_audio_get_midi_engine(self.raw.as_ptr()) };
        NonNull::new(raw).map(|nn| BorrowedMidiEngine {
            raw: nn,
            _marker: std::marker::PhantomData,
        })
    }
}

/// Borrowed safe view of `AudioEngine`'s embedded real-time MIDI engine.
pub struct BorrowedMidiEngine<'a> {
    raw: NonNull<sys::NleMidiEngineHandle>,
    _marker: std::marker::PhantomData<&'a AudioEngine>,
}

impl MidiEngine {
    pub fn new(sample_rate: u32) -> Result<Self, EngineError> {
        let mut raw: *mut sys::NleMidiEngineHandle = ptr::null_mut();
        check_status(unsafe { sys::nle_midi_create(sample_rate, &mut raw) })?;
        let raw = NonNull::new(raw).ok_or(EngineError::Internal)?;
        Ok(Self { raw })
    }

    pub fn set_synth_mode(&self, mode: MidiSynthMode) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_midi_set_synth_mode(self.raw.as_ptr(), mode) })
    }

    pub fn synth_mode(&self) -> MidiSynthMode {
        unsafe { sys::nle_midi_get_synth_mode(self.raw.as_ptr()) }
    }

    pub fn set_polysynth_params(&self, params: PolySynthParams) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_midi_set_polysynth_params(self.raw.as_ptr(), &params) })
    }

    pub fn load_soundfont(&self, sf2_path: &str) -> Result<(), EngineError> {
        let c_path = CString::new(sf2_path).map_err(|_| EngineError::InteriorNul)?;
        check_status(unsafe { sys::nle_midi_load_soundfont(self.raw.as_ptr(), c_path.as_ptr()) })
    }

    pub fn is_soundfont_loaded(&self) -> bool {
        unsafe { sys::nle_midi_is_soundfont_loaded(self.raw.as_ptr()) != 0 }
    }

    pub fn set_metronome(&self, enabled: bool, bpm: f64, numerator: u32, gain: f32) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_midi_set_metronome(self.raw.as_ptr(), u32::from(enabled), bpm, numerator, gain)
        })
    }

    pub fn set_transport_playing(&self, playing: bool) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_midi_set_transport_playing(self.raw.as_ptr(), u32::from(playing)) })
    }

    pub fn note_on(&self, channel: u8, pitch: u8, velocity: u8) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_midi_note_on(self.raw.as_ptr(), channel, pitch, velocity) })
    }

    pub fn note_off(&self, channel: u8, pitch: u8) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_midi_note_off(self.raw.as_ptr(), channel, pitch) })
    }

    pub fn all_notes_off(&self) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_midi_all_notes_off(self.raw.as_ptr()) })
    }

    pub fn send_realtime_event(&self, status: u8, data1: u8, data2: u8) -> Result<(), EngineError> {
        let ev = sys::NleMidiRealtimeEvent {
            sample_offset: 0,
            status,
            data1,
            data2,
            _pad: 0,
        };
        check_status(unsafe { sys::nle_midi_send_realtime_event(self.raw.as_ptr(), &ev) })
    }

    pub fn open_input_device(&self, device_index: u32) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_midi_open_input_device(self.raw.as_ptr(), device_index) })
    }

    pub fn close_input_device(&self) {
        unsafe { sys::nle_midi_close_input_device(self.raw.as_ptr()) };
    }

    pub fn is_input_device_open(&self) -> bool {
        unsafe { sys::nle_midi_is_input_device_open(self.raw.as_ptr()) != 0 }
    }

    pub fn poll_recorded_events(&self, max_events: usize) -> Result<Vec<MidiRealtimeEvent>, EngineError> {
        let mut out = vec![MidiRealtimeEvent::default(); max_events.max(1)];
        let mut count = 0usize;
        check_status(unsafe {
            sys::nle_midi_poll_recorded_events(self.raw.as_ptr(), out.as_mut_ptr(), out.len(), &mut count)
        })?;
        out.truncate(count);
        Ok(out)
    }

    pub fn render_clip_pcm(
        &self,
        clip: &nle_core::MidiClipData,
        tempos: &[nle_core::TempoChange],
        vsti: Option<&Vst3Plugin>,
        frame_count: usize,
    ) -> Result<Vec<f32>, EngineError> {
        let c_notes = to_c_notes(&clip.notes);
        let c_cc = to_c_cc(&clip.cc_events);
        let c_bends = to_c_bends(&clip.pitch_bends);
        let c_tempos = to_c_tempos(tempos);
        let mut pcm = vec![0.0f32; frame_count * 2];
        check_status(unsafe {
            sys::nle_midi_render_clip_pcm(
                self.raw.as_ptr(),
                if c_notes.is_empty() { ptr::null() } else { c_notes.as_ptr() },
                c_notes.len(),
                if c_cc.is_empty() { ptr::null() } else { c_cc.as_ptr() },
                c_cc.len(),
                if c_bends.is_empty() { ptr::null() } else { c_bends.as_ptr() },
                c_bends.len(),
                if c_tempos.is_empty() { ptr::null() } else { c_tempos.as_ptr() },
                c_tempos.len(),
                vsti.map(|v| v.as_raw_ptr()).unwrap_or(ptr::null_mut()),
                pcm.as_mut_ptr(),
                frame_count,
            )
        })?;
        Ok(pcm)
    }

    pub fn bounce_clip_wav(
        &self,
        clip: &nle_core::MidiClipData,
        tempos: &[nle_core::TempoChange],
        vsti: Option<&Vst3Plugin>,
        frame_count: usize,
        output_wav_path: &str,
    ) -> Result<(), EngineError> {
        let c_out = CString::new(output_wav_path).map_err(|_| EngineError::InteriorNul)?;
        let c_notes = to_c_notes(&clip.notes);
        let c_cc = to_c_cc(&clip.cc_events);
        let c_bends = to_c_bends(&clip.pitch_bends);
        let c_tempos = to_c_tempos(tempos);
        check_status(unsafe {
            sys::nle_midi_bounce_clip_wav(
                self.raw.as_ptr(),
                if c_notes.is_empty() { ptr::null() } else { c_notes.as_ptr() },
                c_notes.len(),
                if c_cc.is_empty() { ptr::null() } else { c_cc.as_ptr() },
                c_cc.len(),
                if c_bends.is_empty() { ptr::null() } else { c_bends.as_ptr() },
                c_bends.len(),
                if c_tempos.is_empty() { ptr::null() } else { c_tempos.as_ptr() },
                c_tempos.len(),
                vsti.map(|v| v.as_raw_ptr()).unwrap_or(ptr::null_mut()),
                frame_count,
                c_out.as_ptr(),
            )
        })
    }
}

impl<'a> BorrowedMidiEngine<'a> {
    pub fn set_synth_mode(&self, mode: MidiSynthMode) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_midi_set_synth_mode(self.raw.as_ptr(), mode) })
    }

    pub fn set_polysynth_params(&self, params: PolySynthParams) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_midi_set_polysynth_params(self.raw.as_ptr(), &params) })
    }

    pub fn load_soundfont(&self, sf2_path: &str) -> Result<(), EngineError> {
        let c_path = CString::new(sf2_path).map_err(|_| EngineError::InteriorNul)?;
        check_status(unsafe { sys::nle_midi_load_soundfont(self.raw.as_ptr(), c_path.as_ptr()) })
    }

    pub fn is_soundfont_loaded(&self) -> bool {
        unsafe { sys::nle_midi_is_soundfont_loaded(self.raw.as_ptr()) != 0 }
    }

    pub fn set_metronome(&self, enabled: bool, bpm: f64, numerator: u32, gain: f32) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_midi_set_metronome(self.raw.as_ptr(), u32::from(enabled), bpm, numerator, gain)
        })
    }

    pub fn set_transport_playing(&self, playing: bool) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_midi_set_transport_playing(self.raw.as_ptr(), u32::from(playing)) })
    }

    pub fn note_on(&self, channel: u8, pitch: u8, velocity: u8) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_midi_note_on(self.raw.as_ptr(), channel, pitch, velocity) })
    }

    pub fn note_off(&self, channel: u8, pitch: u8) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_midi_note_off(self.raw.as_ptr(), channel, pitch) })
    }

    pub fn all_notes_off(&self) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_midi_all_notes_off(self.raw.as_ptr()) })
    }

    pub fn send_realtime_event(&self, status: u8, data1: u8, data2: u8) -> Result<(), EngineError> {
        let ev = sys::NleMidiRealtimeEvent {
            sample_offset: 0,
            status,
            data1,
            data2,
            _pad: 0,
        };
        check_status(unsafe { sys::nle_midi_send_realtime_event(self.raw.as_ptr(), &ev) })
    }

    pub fn open_input_device(&self, device_index: u32) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_midi_open_input_device(self.raw.as_ptr(), device_index) })
    }

    pub fn close_input_device(&self) {
        unsafe { sys::nle_midi_close_input_device(self.raw.as_ptr()) };
    }

    pub fn poll_recorded_events(&self, max_events: usize) -> Result<Vec<MidiRealtimeEvent>, EngineError> {
        let mut out = vec![MidiRealtimeEvent::default(); max_events.max(1)];
        let mut count = 0usize;
        check_status(unsafe {
            sys::nle_midi_poll_recorded_events(self.raw.as_ptr(), out.as_mut_ptr(), out.len(), &mut count)
        })?;
        out.truncate(count);
        Ok(out)
    }

    pub fn render_clip_pcm(
        &self,
        clip: &nle_core::MidiClipData,
        tempos: &[nle_core::TempoChange],
        vsti: Option<&Vst3Plugin>,
        frame_count: usize,
    ) -> Result<Vec<f32>, EngineError> {
        let c_notes = to_c_notes(&clip.notes);
        let c_cc = to_c_cc(&clip.cc_events);
        let c_bends = to_c_bends(&clip.pitch_bends);
        let c_tempos = to_c_tempos(tempos);
        let mut pcm = vec![0.0f32; frame_count * 2];
        check_status(unsafe {
            sys::nle_midi_render_clip_pcm(
                self.raw.as_ptr(),
                if c_notes.is_empty() { ptr::null() } else { c_notes.as_ptr() },
                c_notes.len(),
                if c_cc.is_empty() { ptr::null() } else { c_cc.as_ptr() },
                c_cc.len(),
                if c_bends.is_empty() { ptr::null() } else { c_bends.as_ptr() },
                c_bends.len(),
                if c_tempos.is_empty() { ptr::null() } else { c_tempos.as_ptr() },
                c_tempos.len(),
                vsti.map(|v| v.as_raw_ptr()).unwrap_or(ptr::null_mut()),
                pcm.as_mut_ptr(),
                frame_count,
            )
        })?;
        Ok(pcm)
    }

    pub fn bounce_clip_wav(
        &self,
        clip: &nle_core::MidiClipData,
        tempos: &[nle_core::TempoChange],
        vsti: Option<&Vst3Plugin>,
        frame_count: usize,
        output_wav_path: &str,
    ) -> Result<(), EngineError> {
        let c_out = CString::new(output_wav_path).map_err(|_| EngineError::InteriorNul)?;
        let c_notes = to_c_notes(&clip.notes);
        let c_cc = to_c_cc(&clip.cc_events);
        let c_bends = to_c_bends(&clip.pitch_bends);
        let c_tempos = to_c_tempos(tempos);
        check_status(unsafe {
            sys::nle_midi_bounce_clip_wav(
                self.raw.as_ptr(),
                if c_notes.is_empty() { ptr::null() } else { c_notes.as_ptr() },
                c_notes.len(),
                if c_cc.is_empty() { ptr::null() } else { c_cc.as_ptr() },
                c_cc.len(),
                if c_bends.is_empty() { ptr::null() } else { c_bends.as_ptr() },
                c_bends.len(),
                if c_tempos.is_empty() { ptr::null() } else { c_tempos.as_ptr() },
                c_tempos.len(),
                vsti.map(|v| v.as_raw_ptr()).unwrap_or(ptr::null_mut()),
                frame_count,
                c_out.as_ptr(),
            )
        })
    }
}

/* ==================== Phase 6.1: AU Spectral & EBU R128 LUFS FFI ==================== */

pub fn has_pocketfft() -> bool {
    unsafe { sys::nle_audio_has_pocketfft() != 0 }
}

pub fn render_spectrogram_rgba8(
    interleaved_pcm: &[f32],
    channels: u32,
    fft_size: u32,
    hop_size: u32,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, EngineError> {
    if channels == 0 || width == 0 || height == 0 {
        return Err(EngineError::InvalidArg);
    }
    let frames = interleaved_pcm.len() / channels as usize;
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    check_status(unsafe {
        sys::nle_audio_render_spectrogram_rgba8(
            interleaved_pcm.as_ptr(),
            frames,
            channels,
            fft_size,
            hop_size,
            width,
            height,
            rgba.as_mut_ptr(),
        )
    })?;
    Ok(rgba)
}

pub fn capture_noise_print(
    noise_pcm: &[f32],
    channels: u32,
    fft_size: u32,
) -> Result<Vec<f32>, EngineError> {
    if channels == 0 || fft_size < 64 {
        return Err(EngineError::InvalidArg);
    }
    let frames = noise_pcm.len() / channels as usize;
    let mut profile = vec![0.0_f32; (fft_size / 2 + 1) as usize];
    check_status(unsafe {
        sys::nle_audio_capture_noise_print(
            noise_pcm.as_ptr(),
            frames,
            channels,
            fft_size,
            profile.as_mut_ptr(),
            profile.len(),
        )
    })?;
    Ok(profile)
}

pub fn spectral_denoise(
    in_pcm: &[f32],
    channels: u32,
    fft_size: u32,
    noise_profile: &[f32],
    reduction_strength: f32,
) -> Result<Vec<f32>, EngineError> {
    if channels == 0 {
        return Err(EngineError::InvalidArg);
    }
    let frames = in_pcm.len() / channels as usize;
    let mut out = vec![0.0_f32; in_pcm.len()];
    check_status(unsafe {
        sys::nle_audio_spectral_denoise(
            in_pcm.as_ptr(),
            out.as_mut_ptr(),
            frames,
            channels,
            fft_size,
            noise_profile.as_ptr(),
            noise_profile.len(),
            reduction_strength,
        )
    })?;
    Ok(out)
}

pub fn spectral_attenuate_region(
    in_pcm: &[f32],
    sample_rate: u32,
    channels: u32,
    fft_size: u32,
    region: SpectralRegion,
) -> Result<Vec<f32>, EngineError> {
    if channels == 0 {
        return Err(EngineError::InvalidArg);
    }
    let frames = in_pcm.len() / channels as usize;
    let mut out = vec![0.0_f32; in_pcm.len()];
    check_status(unsafe {
        sys::nle_audio_spectral_attenuate_region(
            in_pcm.as_ptr(),
            out.as_mut_ptr(),
            frames,
            sample_rate,
            channels,
            fft_size,
            &region,
        )
    })?;
    Ok(out)
}

pub fn measure_loudness(
    interleaved_pcm: &[f32],
    sample_rate: u32,
    channels: u32,
) -> Result<LoudnessMetrics, EngineError> {
    if channels == 0 {
        return Err(EngineError::InvalidArg);
    }
    let frames = interleaved_pcm.len() / channels as usize;
    let mut out = LoudnessMetrics::default();
    check_status(unsafe {
        sys::nle_audio_measure_loudness(
            interleaved_pcm.as_ptr(),
            frames,
            sample_rate,
            channels,
            &mut out,
        )
    })?;
    Ok(out)
}

/* ==================== Phase 6.2: PS Sparse Tile Raster Document FFI ==================== */

#[derive(Debug, Clone, PartialEq)]
pub struct RasterLayerInfo {
    pub id: u32,
    pub name: String,
    pub visible: bool,
    pub opacity: f32,
    pub blend_mode: RasterBlendMode,
    pub has_mask: bool,
    pub allocated_tiles: u32,
}

pub struct RasterDocument {
    raw: NonNull<sys::NleRasterDocHandle>,
}

unsafe impl Send for RasterDocument {}

impl Drop for RasterDocument {
    fn drop(&mut self) {
        unsafe { sys::nle_raster_destroy(self.raw.as_ptr()) };
    }
}

impl RasterDocument {
    pub(crate) fn from_raw(raw: NonNull<sys::NleRasterDocHandle>) -> Self {
        Self { raw }
    }

    pub(crate) fn as_raw_ptr(&mut self) -> *mut sys::NleRasterDocHandle {
        self.raw.as_ptr()
    }

    pub(crate) fn raw_const(&self) -> *const sys::NleRasterDocHandle {
        self.raw.as_ptr()
    }

    pub fn new(width: u32, height: u32) -> Result<Self, EngineError> {
        let mut raw: *mut sys::NleRasterDocHandle = ptr::null_mut();
        check_status(unsafe { sys::nle_raster_create(width, height, &mut raw) })?;
        let raw = NonNull::new(raw).ok_or(EngineError::Internal)?;
        Ok(Self { raw })
    }

    pub fn import_psd(path: &str) -> Result<Self, EngineError> {
        let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
        let mut raw: *mut sys::NleRasterDocHandle = ptr::null_mut();
        check_status(unsafe { sys::nle_raster_import_psd(c_path.as_ptr(), &mut raw) })?;
        let raw = NonNull::new(raw).ok_or(EngineError::Internal)?;
        Ok(Self { raw })
    }

    pub fn width(&self) -> u32 {
        unsafe { sys::nle_raster_width(self.raw.as_ptr()) }
    }

    pub fn height(&self) -> u32 {
        unsafe { sys::nle_raster_height(self.raw.as_ptr()) }
    }

    pub fn layer_count(&self) -> usize {
        unsafe { sys::nle_raster_layer_count(self.raw.as_ptr()) }
    }

    pub fn allocated_tiles(&self) -> usize {
        unsafe { sys::nle_raster_allocated_tiles(self.raw.as_ptr()) }
    }

    pub fn add_layer(&self, name: &str) -> Result<u32, EngineError> {
        let c_name = CString::new(name).map_err(|_| EngineError::InteriorNul)?;
        let mut idx = 0u32;
        check_status(unsafe { sys::nle_raster_add_layer(self.raw.as_ptr(), c_name.as_ptr(), &mut idx) })?;
        Ok(idx)
    }

    pub fn remove_layer(&self, layer_index: u32) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_raster_remove_layer(self.raw.as_ptr(), layer_index) })
    }

    pub fn set_layer_props(
        &self,
        layer_index: u32,
        visible: bool,
        opacity: f32,
        blend_mode: RasterBlendMode,
    ) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_set_layer_props(
                self.raw.as_ptr(),
                layer_index,
                u32::from(visible),
                opacity,
                blend_mode,
            )
        })
    }

    pub fn layer_info(&self, layer_index: u32) -> Result<RasterLayerInfo, EngineError> {
        let mut raw = sys::NleRasterLayerInfo {
            id: 0,
            name: [0; 128],
            visible: 1,
            opacity: 1.0,
            blend_mode: RasterBlendMode::Normal,
            has_mask: 0,
            allocated_tiles: 0,
        };
        check_status(unsafe { sys::nle_raster_get_layer_info(self.raw.as_ptr(), layer_index, &mut raw) })?;
        let name = unsafe { CStr::from_ptr(raw.name.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        Ok(RasterLayerInfo {
            id: raw.id,
            name,
            visible: raw.visible != 0,
            opacity: raw.opacity,
            blend_mode: raw.blend_mode,
            has_mask: raw.has_mask != 0,
            allocated_tiles: raw.allocated_tiles,
        })
    }

    pub fn all_layers(&self) -> Vec<RasterLayerInfo> {
        (0..self.layer_count())
            .filter_map(|i| self.layer_info(i as u32).ok())
            .collect()
    }

    pub fn fill_layer_solid(&self, layer_index: u32, r: u8, g: u8, b: u8, a: u8) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_raster_fill_layer_solid(self.raw.as_ptr(), layer_index, r, g, b, a) })
    }

    pub fn paint_stroke(&self, layer_index: u32, stroke: BrushStroke) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_raster_paint_stroke(self.raw.as_ptr(), layer_index, &stroke) })
    }

    pub fn undo(&self) -> bool {
        unsafe { sys::nle_raster_undo(self.raw.as_ptr()) != 0 }
    }

    pub fn redo(&self) -> bool {
        unsafe { sys::nle_raster_redo(self.raw.as_ptr()) != 0 }
    }

    pub fn composite(&self) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_raster_composite(self.raw.as_ptr()) })
    }

    /// Zero-copy slice into C++20 composited RGBA8 canvas buffer.
    pub fn composite_rgba_slice(&self) -> &[u8] {
        let ptr = unsafe { sys::nle_raster_composite_data(self.raw.as_ptr()) };
        let len = unsafe { sys::nle_raster_composite_len(self.raw.as_ptr()) };
        if ptr.is_null() || len == 0 {
            &[]
        } else {
            unsafe { slice::from_raw_parts(ptr, len) }
        }
    }

    pub fn export_png(&self, path: &str) -> Result<(), EngineError> {
        let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
        check_status(unsafe { sys::nle_raster_export_png(self.raw.as_ptr(), c_path.as_ptr()) })
    }

    pub fn export_psd(&self, path: &str) -> Result<(), EngineError> {
        let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
        check_status(unsafe { sys::nle_raster_export_psd(self.raw.as_ptr(), c_path.as_ptr()) })
    }

    pub fn import_image(path: &str) -> Result<Self, EngineError> {
        let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
        let mut raw = ptr::null_mut();
        check_status(unsafe { sys::nle_raster_import_image(c_path.as_ptr(), &mut raw) })?;
        let raw = NonNull::new(raw).ok_or(EngineError::Internal)?;
        Ok(Self { raw })
    }

    pub fn adjust_layer_color(
        &self,
        layer_index: u32,
        brightness: f32,
        contrast: f32,
        saturation: f32,
    ) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_adjust_layer_color(
                self.raw.as_ptr(),
                layer_index,
                brightness,
                contrast,
                saturation,
            )
        })
    }

    pub fn move_layer(&self, from_index: u32, to_index: u32) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_move_layer(self.raw.as_ptr(), from_index, to_index)
        })
    }

    pub fn duplicate_layer(&self, layer_index: u32) -> Result<u32, EngineError> {
        let mut new_idx: u32 = 0;
        check_status(unsafe {
            sys::nle_raster_duplicate_layer(self.raw.as_ptr(), layer_index, &mut new_idx)
        })?;
        Ok(new_idx)
    }

    pub fn fill_rect(
        &self,
        layer_index: u32,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        rgba: [u8; 4],
    ) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_raster_fill_rect(
                self.raw.as_ptr(),
                layer_index,
                x,
                y,
                width,
                height,
                rgba[0],
                rgba[1],
                rgba[2],
                rgba[3],
            )
        })
    }
}

pub fn has_stb_image() -> bool {
    unsafe { sys::nle_raster_has_stb_image() != 0 }
}

/// Decodes a RIFF WAV file into interleaved stereo float32 PCM (`(pcm, sample_rate)`).
pub fn decode_wav_file(path: &str, max_frames: usize) -> Result<(Vec<f32>, u32), EngineError> {
    if max_frames == 0 {
        return Err(EngineError::InvalidArg);
    }
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    let mut pcm = vec![0.0_f32; max_frames * 2];
    let mut frames_read: usize = 0;
    let mut sample_rate: u32 = 0;
    check_status(unsafe {
        sys::nle_audio_decode_wav_file(
            c_path.as_ptr(),
            pcm.as_mut_ptr(),
            max_frames,
            &mut frames_read,
            &mut sample_rate,
        )
    })?;
    pcm.truncate(frames_read * 2);
    Ok((pcm, sample_rate))
}

/// Exports interleaved float32 PCM (1 or 2 channels) to a standard 16-bit RIFF WAV file via C++20.
pub fn export_wav_file(
    path: &str,
    interleaved_pcm: &[f32],
    sample_rate: u32,
    channels: u32,
) -> Result<(), EngineError> {
    if channels == 0 || channels > 2 || interleaved_pcm.is_empty() {
        return Err(EngineError::InvalidArg);
    }
    let ch = channels as usize;
    if interleaved_pcm.len() % ch != 0 {
        return Err(EngineError::InvalidArg);
    }
    let frame_count = interleaved_pcm.len() / ch;
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    check_status(unsafe {
        sys::nle_audio_export_wav_file(
            c_path.as_ptr(),
            interleaved_pcm.as_ptr(),
            frame_count,
            sample_rate,
            channels,
        )
    })
}

/// Applies primary Lift/Gamma/Gain, BT.709 saturation, temperature, and opacity in-place via C++20.
pub fn apply_color_grade_rgba8(
    grade: &nle_core::ColorGradeParams,
    opacity: f32,
    rgba: &mut [u8],
    width: u32,
    height: u32,
) -> Result<(), EngineError> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or(EngineError::InvalidArg)?;
    if rgba.len() < expected || expected == 0 {
        return Err(EngineError::InvalidArg);
    }
    let raw = sys::NleColorGradeParams {
        lift: grade.lift,
        gamma: grade.gamma,
        gain: grade.gain,
        saturation: grade.saturation,
        temperature: grade.temperature,
        opacity,
    };
    check_status(unsafe {
        sys::nle_apply_color_grade_rgba8(&raw, rgba.as_mut_ptr(), width, height)
    })
}

/// Composites a source RGBA8 layer scaled over a destination RGBA8 frame via C++20.
pub fn composite_overlay_rgba8(
    dst_rgba: &mut [u8],
    dst_width: u32,
    dst_height: u32,
    src_rgba: &[u8],
    src_width: u32,
    src_height: u32,
    opacity: f32,
) -> Result<(), EngineError> {
    let dst_need = (dst_width as usize)
        .checked_mul(dst_height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or(EngineError::InvalidArg)?;
    let src_need = (src_width as usize)
        .checked_mul(src_height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or(EngineError::InvalidArg)?;
    if dst_rgba.len() < dst_need || src_rgba.len() < src_need || dst_need == 0 || src_need == 0 {
        return Err(EngineError::InvalidArg);
    }
    check_status(unsafe {
        sys::nle_composite_overlay_rgba8(
            dst_rgba.as_mut_ptr(),
            dst_width,
            dst_height,
            src_rgba.as_ptr(),
            src_width,
            src_height,
            opacity,
        )
    })
}

/* ==================== Wave-3: Media Encoder Batch Transcoding Queue ==================== */

pub use sys::{
    NleEncoderAudioCodec as EncoderAudioCodec, NleEncoderJobState as EncoderJobState,
    NleEncoderRateControl as EncoderRateControl, NleEncoderScaleMode as EncoderScaleMode,
    NleEncoderVideoCodec as EncoderVideoCodec,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncoderCodecCap {
    pub codec_name: String,
    pub family: String,
    pub is_hardware: bool,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncoderCapabilities {
    pub ffmpeg_enabled: bool,
    pub codecs: Vec<EncoderCodecCap>,
}

#[derive(Debug, Clone)]
pub struct EncoderJobConfig {
    pub input_path: Option<String>,
    pub output_path: String,
    pub container_format: String,
    pub video_codec: EncoderVideoCodec,
    pub audio_codec: EncoderAudioCodec,
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub scale_mode: EncoderScaleMode,
    pub rate_control: EncoderRateControl,
    pub video_bitrate_kbps: u32,
    pub crf: u32,
    pub audio_sample_rate: u32,
    pub audio_channels: u32,
    pub audio_bitrate_kbps: u32,
    pub lut_cube_path: Option<String>,
    pub watermark_text: Option<String>,
    pub burn_timecode: bool,
    pub synthetic_frame_count: u32,
}

impl EncoderJobConfig {
    pub fn from_preset(
        preset: &nle_core::EncoderPreset,
        input_path: Option<String>,
        output_path: String,
    ) -> Self {
        let video_codec = match preset.video_codec.as_str() {
            "h264" => EncoderVideoCodec::H264,
            "hevc" => EncoderVideoCodec::Hevc,
            "prores_422_proxy" => EncoderVideoCodec::ProRes422Proxy,
            "dnxhd" => EncoderVideoCodec::Dnxhd,
            "vp9" => EncoderVideoCodec::Vp9,
            "av1" => EncoderVideoCodec::Av1,
            "gif" => EncoderVideoCodec::Gif,
            "png_sequence" => EncoderVideoCodec::PngSequence,
            _ => EncoderVideoCodec::None,
        };
        let audio_codec = match preset.audio_codec.as_str() {
            "aac" => EncoderAudioCodec::Aac,
            "flac" => EncoderAudioCodec::Flac,
            "pcm_s24le" => EncoderAudioCodec::PcmS24Le,
            "opus" => EncoderAudioCodec::Opus,
            "mp2" => EncoderAudioCodec::Mp2,
            "mp3" => EncoderAudioCodec::Mp3,
            _ => EncoderAudioCodec::None,
        };
        let scale_mode = match preset.scale_mode.as_str() {
            "fill_crop" => EncoderScaleMode::FillCrop,
            "stretch" => EncoderScaleMode::Stretch,
            _ => EncoderScaleMode::FitLetterbox,
        };
        let rate_control = match preset.rate_control.as_str() {
            "cbr" => EncoderRateControl::Cbr,
            "crf" => EncoderRateControl::Crf,
            _ => EncoderRateControl::Vbr,
        };
        Self {
            input_path,
            output_path,
            container_format: preset.container.clone(),
            video_codec,
            audio_codec,
            width: preset.width,
            height: preset.height,
            fps_num: preset.fps_num.max(1),
            fps_den: preset.fps_den.max(1),
            scale_mode,
            rate_control,
            video_bitrate_kbps: preset.video_bitrate_kbps,
            crf: preset.crf,
            audio_sample_rate: preset.audio_sample_rate,
            audio_channels: preset.audio_channels,
            audio_bitrate_kbps: preset.audio_bitrate_kbps,
            lut_cube_path: if preset.lut_cube_path.trim().is_empty() {
                None
            } else {
                Some(preset.lut_cube_path.clone())
            },
            watermark_text: if preset.watermark_text.trim().is_empty() {
                None
            } else {
                Some(preset.watermark_text.clone())
            },
            burn_timecode: preset.burn_timecode,
            synthetic_frame_count: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EncoderJobTelemetry {
    pub job_id: u64,
    pub state: EncoderJobState,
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

fn cbuf_to_string(buf: &[std::os::raw::c_char]) -> String {
    let bytes: Vec<u8> = buf
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn telemetry_from_raw(raw: &sys::NleEncoderJobTelemetry) -> EncoderJobTelemetry {
    EncoderJobTelemetry {
        job_id: raw.job_id,
        state: raw.state,
        progress_pct: raw.progress_pct,
        fps: raw.fps,
        speed_x: raw.speed_x,
        elapsed_sec: raw.elapsed_sec,
        eta_sec: raw.eta_sec,
        output_bytes: raw.output_bytes,
        is_hardware: raw.is_hardware != 0,
        selected_encoder: cbuf_to_string(&raw.selected_encoder),
        error_message: cbuf_to_string(&raw.error_message),
    }
}

pub fn probe_encoder_capabilities() -> Result<EncoderCapabilities, EngineError> {
    let mut raw: sys::NleEncoderCapabilities = unsafe { std::mem::zeroed() };
    check_status(unsafe { sys::nle_encoder_probe_capabilities(&mut raw) })?;
    let count = (raw.count as usize).min(raw.codecs.len());
    let mut codecs = Vec::with_capacity(count);
    for c in &raw.codecs[..count] {
        codecs.push(EncoderCodecCap {
            codec_name: cbuf_to_string(&c.codec_name),
            family: cbuf_to_string(&c.family),
            is_hardware: c.is_hardware != 0,
            available: c.available != 0,
        });
    }
    Ok(EncoderCapabilities {
        ffmpeg_enabled: raw.ffmpeg_enabled != 0,
        codecs,
    })
}

pub struct EncoderQueue {
    raw: NonNull<sys::NleEncoderQueueHandle>,
}

unsafe impl Send for EncoderQueue {}
unsafe impl Sync for EncoderQueue {}

impl EncoderQueue {
    pub fn new(max_concurrency: u32) -> Result<Self, EngineError> {
        let mut ptr = ptr::null_mut();
        check_status(unsafe { sys::nle_encoder_queue_create(max_concurrency, &mut ptr) })?;
        let raw = NonNull::new(ptr).ok_or(EngineError::Internal)?;
        Ok(Self { raw })
    }

    pub fn set_concurrency(&self, max_concurrency: u32) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_encoder_queue_set_concurrency(self.raw.as_ptr(), max_concurrency)
        })
    }

    fn with_raw_config<F, R>(cfg: &EncoderJobConfig, f: F) -> Result<R, EngineError>
    where
        F: FnOnce(&sys::NleEncoderJobConfig) -> Result<R, EngineError>,
    {
        let c_in = match &cfg.input_path {
            Some(s) if !s.is_empty() => Some(CString::new(s.as_str()).map_err(|_| EngineError::InteriorNul)?),
            _ => None,
        };
        let c_out = CString::new(cfg.output_path.as_str()).map_err(|_| EngineError::InteriorNul)?;
        let c_fmt = CString::new(cfg.container_format.as_str()).map_err(|_| EngineError::InteriorNul)?;
        let c_lut = match &cfg.lut_cube_path {
            Some(s) if !s.is_empty() => Some(CString::new(s.as_str()).map_err(|_| EngineError::InteriorNul)?),
            _ => None,
        };
        let c_wm = match &cfg.watermark_text {
            Some(s) if !s.is_empty() => Some(CString::new(s.as_str()).map_err(|_| EngineError::InteriorNul)?),
            _ => None,
        };
        let raw = sys::NleEncoderJobConfig {
            input_path_utf8: c_in.as_ref().map_or(ptr::null(), |c| c.as_ptr()),
            output_path_utf8: c_out.as_ptr(),
            container_format: c_fmt.as_ptr(),
            video_codec: cfg.video_codec,
            audio_codec: cfg.audio_codec,
            width: cfg.width,
            height: cfg.height,
            fps_num: cfg.fps_num,
            fps_den: cfg.fps_den,
            scale_mode: cfg.scale_mode,
            rate_control: cfg.rate_control,
            video_bitrate_kbps: cfg.video_bitrate_kbps,
            crf: cfg.crf,
            audio_sample_rate: cfg.audio_sample_rate,
            audio_channels: cfg.audio_channels,
            audio_bitrate_kbps: cfg.audio_bitrate_kbps,
            lut_cube_path_utf8: c_lut.as_ref().map_or(ptr::null(), |c| c.as_ptr()),
            watermark_text_utf8: c_wm.as_ref().map_or(ptr::null(), |c| c.as_ptr()),
            burn_timecode: u32::from(cfg.burn_timecode),
            synthetic_frame_count: cfg.synthetic_frame_count,
        };
        f(&raw)
    }

    pub fn submit(&self, cfg: &EncoderJobConfig) -> Result<u64, EngineError> {
        Self::with_raw_config(cfg, |raw| {
            let mut job_id: u64 = 0;
            check_status(unsafe {
                sys::nle_encoder_queue_submit(self.raw.as_ptr(), raw, &mut job_id)
            })?;
            Ok(job_id)
        })
    }

    pub fn submit_frames(
        &self,
        cfg: &EncoderJobConfig,
        rgba_frames: &[&[u8]],
        src_width: u32,
        src_height: u32,
        interleaved_stereo_pcm: &[f32],
    ) -> Result<u64, EngineError> {
        let expected_frame_bytes = (src_width as usize)
            .checked_mul(src_height as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or(EngineError::InvalidArg)?;
        if !rgba_frames.is_empty() {
            if expected_frame_bytes == 0 || rgba_frames.iter().any(|f| f.len() < expected_frame_bytes) {
                return Err(EngineError::InvalidArg);
            }
        }
        let ptrs: Vec<*const u8> = rgba_frames.iter().map(|f| f.as_ptr()).collect();
        let audio_frames = interleaved_stereo_pcm.len() / 2;
        Self::with_raw_config(cfg, |raw| {
            let mut job_id: u64 = 0;
            check_status(unsafe {
                sys::nle_encoder_queue_submit_frames(
                    self.raw.as_ptr(),
                    raw,
                    if ptrs.is_empty() { ptr::null() } else { ptrs.as_ptr() },
                    ptrs.len() as u32,
                    src_width,
                    src_height,
                    if audio_frames == 0 {
                        ptr::null()
                    } else {
                        interleaved_stereo_pcm.as_ptr()
                    },
                    audio_frames,
                    &mut job_id,
                )
            })?;
            Ok(job_id)
        })
    }

    pub fn start(&self) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_encoder_queue_start(self.raw.as_ptr()) })
    }

    pub fn pause_all(&self) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_encoder_queue_pause_all(self.raw.as_ptr()) })
    }

    pub fn resume_all(&self) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_encoder_queue_resume_all(self.raw.as_ptr()) })
    }

    pub fn pause_job(&self, job_id: u64) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_encoder_queue_pause_job(self.raw.as_ptr(), job_id) })
    }

    pub fn resume_job(&self, job_id: u64) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_encoder_queue_resume_job(self.raw.as_ptr(), job_id) })
    }

    pub fn cancel_job(&self, job_id: u64) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_encoder_queue_cancel_job(self.raw.as_ptr(), job_id) })
    }

    pub fn retry_job(&self, job_id: u64) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_encoder_queue_retry_job(self.raw.as_ptr(), job_id) })
    }

    pub fn move_job(&self, job_id: u64, target_index: u32) -> Result<(), EngineError> {
        check_status(unsafe {
            sys::nle_encoder_queue_move_job(self.raw.as_ptr(), job_id, target_index)
        })
    }

    pub fn clear_finished(&self) -> Result<(), EngineError> {
        check_status(unsafe { sys::nle_encoder_queue_clear_finished(self.raw.as_ptr()) })
    }

    pub fn job_telemetry(&self, job_id: u64) -> Result<EncoderJobTelemetry, EngineError> {
        let mut raw: sys::NleEncoderJobTelemetry = unsafe { std::mem::zeroed() };
        check_status(unsafe {
            sys::nle_encoder_queue_get_job_telemetry(self.raw.as_ptr(), job_id, &mut raw)
        })?;
        Ok(telemetry_from_raw(&raw))
    }

    pub fn snapshot(&self, max_items: usize) -> Result<Vec<EncoderJobTelemetry>, EngineError> {
        let cap = max_items.max(1);
        let mut buf: Vec<sys::NleEncoderJobTelemetry> =
            vec![unsafe { std::mem::zeroed() }; cap];
        let mut count: usize = 0;
        check_status(unsafe {
            sys::nle_encoder_queue_snapshot(self.raw.as_ptr(), buf.as_mut_ptr(), cap, &mut count)
        })?;
        Ok(buf[..count.min(cap)].iter().map(telemetry_from_raw).collect())
    }
}

impl Drop for EncoderQueue {
    fn drop(&mut self) {
        unsafe { sys::nle_encoder_queue_destroy(self.raw.as_ptr()) }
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
        assert_eq!(engine_version(), (1, 0, 1));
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

    #[test]
    fn ffi_phase5_eval_png_midi_synth_smf_bounce_and_live_mix() {
        let tempos = [nle_core::TempoChange {
            tick: 0,
            bpm: 120.0,
            numerator: 4,
            denominator: 4,
        }];
        assert_eq!(eval_midi_tick_to_sample(&tempos, 1920, 48_000).unwrap(), 48_000);
        assert_eq!(eval_sample_to_midi_tick(&tempos, 48_000, 48_000).unwrap(), 1920);
        assert!(eval_cubic_bezier(0.25, 0.1, 0.25, 1.0, 0.5) > 0.7);

        let rgba = vec![128u8; 8 * 8 * 4];
        let png = encode_rgba8_to_png(&rgba, 8, 8).expect("png");
        assert_eq!(&png[0..4], b"\x89PNG");
        let b64 = encode_rgba8_to_base64_png(&rgba, 8, 8).expect("b64");
        assert!(b64.starts_with("iVBORw0KGgo"));

        let clip = nle_core::MidiClipData::default();
        let mid_path = std::env::temp_dir().join("nle_ffi_phase5_test.mid");
        let mid_str = mid_path.to_string_lossy().to_string();
        midi_export_smf_file(&mid_str, &clip.notes, &clip.cc_events, &tempos).expect("export mid");
        let imported = midi_import_smf_file(&mid_str).expect("import mid");
        assert_eq!(imported.notes.len(), clip.notes.len());
        let _ = std::fs::remove_file(&mid_path);

        let midi = MidiEngine::new(48_000).expect("midi");
        let pcm = midi.render_clip_pcm(&clip, &tempos, None, 12_000).expect("render");
        assert!(pcm.iter().fold(0.0f32, |m, &s| m.max(s.abs())) > 0.02);

        let wav_path = std::env::temp_dir().join("nle_ffi_phase5_bounce.wav");
        let wav_str = wav_path.to_string_lossy().to_string();
        midi.bounce_clip_wav(&clip, &tempos, None, 12_000, &wav_str).expect("bounce");
        assert_eq!(std::fs::metadata(&wav_path).unwrap().len(), 44 + 12_000 * 4);
        let _ = std::fs::remove_file(&wav_path);

        let vsti = Vst3Plugin::load("builtin://polysynth-vsti").expect("vsti");
        midi.set_synth_mode(MidiSynthMode::Vsti).expect("vsti mode");
        let vsti_pcm = midi.render_clip_pcm(&clip, &tempos, Some(&vsti), 4800).expect("vsti render");
        assert!(vsti_pcm.iter().fold(0.0f32, |m, &s| m.max(s.abs())) > 0.02);

        let audio = AudioEngine::new(48_000, 2, 2048).expect("audio");
        let live_midi = audio.midi_engine().expect("embedded midi");
        live_midi.note_on(0, 60, 100).expect("note on");
        live_midi.set_metronome(true, 120.0, 4, 0.35).expect("metro");
        live_midi.set_transport_playing(true).expect("play");
        let mut mix_buf = vec![0.0f32; 1024 * 2];
        audio.render_mix(&mut mix_buf).expect("mix");
        assert!(mix_buf.iter().fold(0.0f32, |m, &s| m.max(s.abs())) > 0.02);

        let _devs = midi_list_input_devices().expect("list midi devices");
    }

    #[test]
    fn ffi_phase6_spectral_lufs_and_sparse_raster() {
        let sr = 48_000u32;
        let n = 16_000usize;
        let mut hum = vec![0.0_f32; n * 2];
        for i in 0..n {
            let t = i as f32 / sr as f32;
            let s = 0.25 * (2.0 * std::f32::consts::PI * 3000.0 * t).sin();
            hum[i * 2] = s;
            hum[i * 2 + 1] = s;
        }

        let spec = render_spectrogram_rgba8(&hum, 2, 512, 128, 64, 32).expect("spec");
        assert_eq!(spec.len(), 64 * 32 * 4);

        let prof = capture_noise_print(&hum, 2, 512).expect("noise print");
        let denoised = spectral_denoise(&hum, 2, 512, &prof, 1.0).expect("denoise");
        let orig_e: f32 = hum[4096..24000].iter().map(|x| x * x).sum();
        let den_e: f32 = denoised[4096..24000].iter().map(|x| x * x).sum();
        assert!(den_e < orig_e * 0.2);

        let repaired = spectral_attenuate_region(
            &hum,
            sr,
            2,
            512,
            SpectralRegion {
                start_frame: 0,
                end_frame: n,
                min_freq_hz: 2500.0,
                max_freq_hz: 3500.0,
                attenuation_db: -48.0,
            },
        )
        .expect("repair");
        let rep_e: f32 = repaired[4096..24000].iter().map(|x| x * x).sum();
        assert!(rep_e < orig_e * 0.1);

        let lufs = measure_loudness(&hum, sr, 2).expect("lufs");
        assert!(lufs.integrated_lufs > -30.0 && lufs.integrated_lufs < 0.0);
        assert!(lufs.true_peak_dbtp > -15.0 && lufs.true_peak_dbtp < 0.0);

        // PS Sparse Tile Document
        let doc = RasterDocument::new(640, 360).expect("raster doc");
        let tiles0 = doc.allocated_tiles();
        doc.paint_stroke(
            1,
            BrushStroke {
                x0: 50.0,
                y0: 50.0,
                x1: 90.0,
                y1: 90.0,
                radius_px: 14.0,
                hardness: 0.8,
                r: 240,
                g: 90,
                b: 30,
                a: 255,
                eraser: 0,
                paint_mask: 0,
            },
        )
        .expect("stroke");
        assert_eq!(doc.allocated_tiles(), tiles0 + 1);
        doc.composite().expect("comp");
        let off = (70 * 640 + 70) * 4;
        assert!(doc.composite_rgba_slice()[off] > 200);
        assert!(doc.undo());
        doc.composite().expect("comp undo");
        assert!(doc.composite_rgba_slice()[off] < 60);
        assert!(doc.redo());

        let psd = std::env::temp_dir().join("nle_ffi_phase6.psd");
        let psd_s = psd.to_string_lossy().to_string();
        doc.export_psd(&psd_s).expect("export psd");
        let imported = RasterDocument::import_psd(&psd_s).expect("import psd");
        assert_eq!((imported.width(), imported.height()), (640, 360));
        let _ = std::fs::remove_file(&psd);

        // C++20 primary color grade & overlay composite FFI verification
        let mut frame = vec![100u8, 100, 100, 255, 40, 40, 200, 255];
        let grade = nle_core::ColorGradeParams {
            gain: [1.3, 1.0, 0.9],
            temperature: 0.25,
            ..Default::default()
        };
        apply_color_grade_rgba8(&grade, 0.5, &mut frame, 2, 1).expect("grade ffi");
        assert!(frame[0] > 120 && frame[3] <= 128);
        let overlay = [240u8, 20, 20, 255];
        composite_overlay_rgba8(&mut frame, 2, 1, &overlay, 1, 1, 0.85).expect("overlay ffi");
        assert!(frame[0] > 200);

        // S05: Export + decode WAV round-trip via C++20 FFI
        let wav_path = std::env::temp_dir().join("nle_ffi_s05_roundtrip.wav");
        let wav_s = wav_path.to_string_lossy().to_string();
        let src_pcm = vec![0.5f32, -0.5, 0.25, -0.25, 0.75, -0.75, 0.0, 0.0];
        export_wav_file(&wav_s, &src_pcm, 48_000, 2).expect("export wav ffi");
        let (dec_pcm, dec_sr) = decode_wav_file(&wav_s, 32).expect("decode wav ffi");
        assert_eq!(dec_sr, 48_000);
        assert_eq!(dec_pcm.len(), 8);
        assert!((dec_pcm[0] - 0.5).abs() < 0.01 && (dec_pcm[1] + 0.5).abs() < 0.01);
        let _ = std::fs::remove_file(&wav_path);

        // S06: CoW sparse fill_rect, duplicate_layer, and move_layer via FFI
        let rdoc = RasterDocument::new(512, 512).expect("s06 raster");
        rdoc.fill_rect(1, 10, 10, 32, 32, [200, 60, 80, 255]).expect("fill_rect");
        let dup_idx = rdoc.duplicate_layer(1).expect("duplicate_layer");
        assert_eq!(dup_idx, 2);
        rdoc.move_layer(2, 1).expect("move_layer");
        assert!(rdoc.layer_info(1).expect("info").name.contains("Copy"));
        rdoc.fill_rect(1, 10, 10, 32, 32, [0, 0, 0, 0]).expect("clear_rect");
    }

    #[test]
    fn ffi_s10_s12_encoder_probe_and_background_queue_roundtrip() {
        let caps = probe_encoder_capabilities().expect("probe caps");
        assert!(caps.codecs.len() >= 16);
        assert!(caps.codecs.iter().any(|c| c.available));

        let queue = EncoderQueue::new(2).expect("create queue");
        let out_mp4 = std::env::temp_dir().join("nle_ffi_s12_enc.mp4");
        let _ = std::fs::remove_file(&out_mp4);
        let cfg = EncoderJobConfig {
            input_path: None,
            output_path: out_mp4.to_string_lossy().to_string(),
            container_format: "mp4".into(),
            video_codec: EncoderVideoCodec::H264,
            audio_codec: EncoderAudioCodec::Aac,
            width: 320,
            height: 180,
            fps_num: 30,
            fps_den: 1,
            scale_mode: EncoderScaleMode::FitLetterbox,
            rate_control: EncoderRateControl::Vbr,
            video_bitrate_kbps: 1500,
            crf: 22,
            audio_sample_rate: 48_000,
            audio_channels: 2,
            audio_bitrate_kbps: 128,
            lut_cube_path: None,
            watermark_text: Some("FFI".into()),
            burn_timecode: true,
            synthetic_frame_count: 10,
        };
        let job_id = queue.submit(&cfg).expect("submit");
        queue.start().expect("start");
        let mut done = false;
        for _ in 0..200 {
            let tel = queue.job_telemetry(job_id).expect("tel");
            if tel.state == EncoderJobState::Completed {
                assert!(tel.progress_pct >= 99.9);
                assert!(!tel.selected_encoder.is_empty());
                assert!(tel.output_bytes > 16);
                done = true;
                break;
            }
            assert_ne!(tel.state, EncoderJobState::Failed, "failed: {}", tel.error_message);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(done, "encoder job should complete");
        assert!(out_mp4.exists());
        let _ = std::fs::remove_file(&out_mp4);
    }

    #[test]
    fn composite_transform_handles_translate_crop_and_blend_modes() {
        let w = 16u32;
        let h = 16u32;
        let mut src = vec![0u8; (w * h * 4) as usize];
        for px in src.chunks_exact_mut(4) {
            px[0] = 200;
            px[1] = 100;
            px[2] = 50;
            px[3] = 255;
        }
        let mut dst = vec![0u8; (w * h * 4) as usize];
        composite_transform_rgba8(
            &src,
            w,
            h,
            &mut dst,
            w,
            h,
            TransformCompositeParams {
                crop_left: 0.5,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(dst[(8 * w as usize + 2) * 4], 0);
        assert_eq!(dst[(8 * w as usize + 12) * 4], 200);
    }

    #[test]
    fn decode_frame_nv12_and_backend_info_work_with_auto_threads() {
        let engine = NleEngine::new(EngineConfig {
            frame_cache_max_bytes: 64 * 1024 * 1024,
            decode_threads: 0,
            prefer_hw_decode: true,
        })
        .expect("engine create");

        let uri = "synthetic://bars?w=64&h=36&fps=30&dur=2";
        let f0 = engine.decode_frame_nv12(uri, 0).expect("synthetic nv12");
        assert_eq!(f0.width(), 64);
        assert_eq!(f0.height(), 36);
        assert_eq!(f0.y_stride(), 64);
        assert_eq!(f0.uv_stride(), 64);
        assert_eq!(f0.y_plane().len(), 64 * 36);
        assert_eq!(f0.uv_plane().len(), 64 * 18);
        assert_eq!(f0.color_matrix(), 1);
        assert_eq!(f0.color_range(), 1);

        let hits_before = engine.cache_hits();
        let _f0_cached = engine.decode_frame_nv12(uri, 0).expect("cached nv12");
        assert!(engine.cache_hits() > hits_before);

        let syn_backend = engine
            .decode_backend_info(Some(uri))
            .expect("synthetic backend info");
        assert!(!syn_backend.is_hardware);
        assert_eq!(syn_backend.decode_threads, 0);
        assert_eq!(syn_backend.backend_name, "synthetic");

        if has_ffmpeg() {
            let out_mp4 = std::env::temp_dir().join("nle_p0_nv12_session_test.mp4");
            let _ = std::fs::remove_file(&out_mp4);
            let queue = EncoderQueue::new(1).expect("enc queue");
            let cfg = EncoderJobConfig {
                input_path: None,
                output_path: out_mp4.to_string_lossy().into_owned(),
                container_format: "mp4".into(),
                video_codec: EncoderVideoCodec::H264,
                audio_codec: EncoderAudioCodec::None,
                width: 128,
                height: 72,
                fps_num: 30,
                fps_den: 1,
                scale_mode: EncoderScaleMode::Stretch,
                rate_control: EncoderRateControl::Vbr,
                video_bitrate_kbps: 1000,
                crf: 23,
                audio_sample_rate: 48_000,
                audio_channels: 0,
                audio_bitrate_kbps: 0,
                lut_cube_path: None,
                watermark_text: None,
                burn_timecode: false,
                synthetic_frame_count: 10,
            };
            let job = queue.submit(&cfg).expect("submit mp4");
            queue.start().expect("start mp4");
            let mut done = false;
            for _ in 0..300 {
                let tel = queue.job_telemetry(job).expect("tel");
                if tel.state == EncoderJobState::Completed {
                    done = true;
                    break;
                }
                assert_ne!(tel.state, EncoderJobState::Failed, "failed: {}", tel.error_message);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert!(done, "mp4 sample encode should complete");

            let path_str = out_mp4.to_string_lossy().into_owned();
            // Sequential decode across frames 0..4 without seeking, then seek back to 0.
            for idx in 0..4i64 {
                let pts = idx * 20_000;
                let frame = engine
                    .decode_frame_nv12(&path_str, pts)
                    .expect("real mp4 nv12 decode");
                assert_eq!(frame.width(), 128);
                assert_eq!(frame.height(), 72);
                assert_eq!(frame.y_plane().len(), 128 * 72);
                assert_eq!(frame.uv_plane().len(), 128 * 36);
            }
            engine.clear_cache();
            let sought = engine
                .decode_frame_nv12(&path_str, 0)
                .expect("seek back to 0");
            assert_eq!(sought.width(), 128);

            let backend = engine
                .decode_backend_info(Some(&path_str))
                .expect("real backend info");
            assert_eq!(backend.decode_threads, 0);
            assert!(
                backend.backend_name == "d3d11va"
                    || backend.backend_name == "software"
                    || backend.backend_name == "videotoolbox"
                    || backend.backend_name == "vaapi",
                "unexpected backend: {}",
                backend.backend_name
            );
            assert!(!backend.codec_name.is_empty());
            let _ = std::fs::remove_file(&out_mp4);
        }
    }
}
