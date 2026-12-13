//! Safe RAII Rust FFI wrapper for the zero-FFmpeg OS-native Media Foundation
//! hardware video (H.264/HEVC -> NV12) and audio (AAC/PCM -> f32) decoder.

use std::ffi::CString;
use std::path::Path;
use std::ptr::{self, NonNull};

use nle_core::TimeTicks;

use crate::{check_status, sys, EngineError};

pub use sys::{NleNativeMediaInfo as NativeMediaInfo, NleNativeNv12Frame as NativeNv12Frame};

/// Safe RAII handle to the zero-FFmpeg C++20 `NativeMfDecoder`.
pub struct NativeMediaDecoder {
    raw: NonNull<sys::NleNativeDecoderHandle>,
}

unsafe impl Send for NativeMediaDecoder {}
unsafe impl Sync for NativeMediaDecoder {}

impl Drop for NativeMediaDecoder {
    fn drop(&mut self) {
        unsafe { sys::nle_native_decoder_close(self.raw.as_ptr()) };
    }
}

impl NativeMediaDecoder {
    pub fn is_available() -> bool {
        unsafe { sys::nle_native_decoder_is_available() != 0 }
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, EngineError> {
        let path_str = path.as_ref().to_str().ok_or(EngineError::InvalidArg)?;
        let c_path = CString::new(path_str).map_err(|_| EngineError::InteriorNul)?;
        let mut out: *mut sys::NleNativeDecoderHandle = ptr::null_mut();
        let st = unsafe { sys::nle_native_decoder_open(c_path.as_ptr(), &mut out) };
        check_status(st)?;
        let raw = NonNull::new(out).ok_or(EngineError::Internal)?;
        Ok(Self { raw })
    }

    pub fn probe(&self) -> Result<NativeMediaInfo, EngineError> {
        let mut info = NativeMediaInfo::default();
        let st = unsafe { sys::nle_native_decoder_probe(self.raw.as_ptr(), &mut info) };
        check_status(st)?;
        Ok(info)
    }

    pub fn decode_nv12(
        &self,
        pts_ticks: TimeTicks,
        out_y: &mut [u8],
        out_uv: &mut [u8],
    ) -> Result<NativeNv12Frame, EngineError> {
        let mut frame = NativeNv12Frame::default();
        let st = unsafe {
            sys::nle_native_decoder_decode_nv12(
                self.raw.as_ptr(),
                pts_ticks,
                out_y.as_mut_ptr(),
                out_y.len(),
                out_uv.as_mut_ptr(),
                out_uv.len(),
                &mut frame,
            )
        };
        check_status(st)?;
        Ok(frame)
    }

    pub fn decode_audio_f32(
        &self,
        start_pts_ticks: TimeTicks,
        out_pcm: &mut [f32],
        channels: u32,
    ) -> Result<(usize, u32, u32), EngineError> {
        let max_frames = if channels == 0 {
            0
        } else {
            out_pcm.len() / channels as usize
        };
        let mut out_frames = 0usize;
        let mut out_sr = 0u32;
        let mut out_ch = 0u32;
        let st = unsafe {
            sys::nle_native_decoder_decode_audio_f32(
                self.raw.as_ptr(),
                start_pts_ticks,
                out_pcm.as_mut_ptr(),
                max_frames,
                &mut out_frames,
                &mut out_sr,
                &mut out_ch,
            )
        };
        check_status(st)?;
        Ok((out_frames, out_sr, out_ch))
    }
}
