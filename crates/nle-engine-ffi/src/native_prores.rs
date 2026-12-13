//! Safe RAII Rust FFI wrappers for the zero-FFmpeg native MOV/MP4 demuxer
//! and multi-threaded ProRes 422 DCT entropy decoder.

use std::ffi::CString;
use std::mem::size_of;
use std::path::Path;
use std::ptr::{self, NonNull};
use std::slice;

use nle_core::TimeTicks;

use crate::{check_status, sys, EngineError};

pub use sys::{
    NleCodecKind as CodecKind, NleColorMatrix as ColorMatrix, NleColorRange as ColorRange,
    NleMovSampleInfo as MovSampleInfo, NleNativeMovInfo as NativeMovInfo,
    NleProResDctInfo as ProResDctInfo,
};

fn checked_i16_slice<'a>(ptr: *const i16, len: usize) -> &'a [i16] {
    if ptr.is_null() || len == 0 {
        return &[];
    }
    let Some(byte_len) = len.checked_mul(size_of::<i16>()) else {
        return &[];
    };
    if byte_len > isize::MAX as usize {
        return &[];
    }
    unsafe { slice::from_raw_parts(ptr, len) }
}

fn checked_u16_slice<'a>(ptr: *const u16, len: usize) -> &'a [u16] {
    if ptr.is_null() || len == 0 {
        return &[];
    }
    let Some(byte_len) = len.checked_mul(size_of::<u16>()) else {
        return &[];
    };
    if byte_len > isize::MAX as usize {
        return &[];
    }
    unsafe { slice::from_raw_parts(ptr, len) }
}

fn checked_i16_as_bytes(blocks: &[i16]) -> &[u8] {
    let Some(byte_len) = blocks.len().checked_mul(size_of::<i16>()) else {
        return &[];
    };
    if byte_len == 0 || byte_len > isize::MAX as usize {
        return &[];
    }
    unsafe { slice::from_raw_parts(blocks.as_ptr().cast::<u8>(), byte_len) }
}

/// Safe RAII handle to the zero-FFmpeg C++20 `NativeMovDemuxer`.
pub struct NativeMovDemuxer {
    raw: NonNull<sys::NleNativeMovHandle>,
}

// Safety: C++ NativeMovDemuxer synchronizes all file seek/read calls via internal std::mutex.
unsafe impl Send for NativeMovDemuxer {}
unsafe impl Sync for NativeMovDemuxer {}

impl Drop for NativeMovDemuxer {
    fn drop(&mut self) {
        unsafe { sys::nle_mov_close(self.raw.as_ptr()) };
    }
}

impl NativeMovDemuxer {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, EngineError> {
        let path_str = path.as_ref().to_str().ok_or(EngineError::InvalidArg)?;
        let c_path = CString::new(path_str).map_err(|_| EngineError::InteriorNul)?;
        let mut out: *mut sys::NleNativeMovHandle = ptr::null_mut();
        let st = unsafe { sys::nle_mov_open(c_path.as_ptr(), &mut out) };
        check_status(st)?;
        let raw = NonNull::new(out).ok_or(EngineError::Internal)?;
        Ok(Self { raw })
    }

    pub fn probe(&self) -> Result<NativeMovInfo, EngineError> {
        let mut info = NativeMovInfo::default();
        let st = unsafe { sys::nle_mov_probe(self.raw.as_ptr(), &mut info) };
        check_status(st)?;
        Ok(info)
    }

    pub fn seek_pts(&self, pts_ticks: TimeTicks) -> Result<MovSampleInfo, EngineError> {
        let mut sample = MovSampleInfo::default();
        let st = unsafe { sys::nle_mov_seek_pts(self.raw.as_ptr(), pts_ticks, &mut sample) };
        check_status(st)?;
        Ok(sample)
    }

    pub fn get_sample_info(&self, sample_index: u64) -> Result<MovSampleInfo, EngineError> {
        let mut sample = MovSampleInfo::default();
        let st =
            unsafe { sys::nle_mov_get_sample_info(self.raw.as_ptr(), sample_index, &mut sample) };
        check_status(st)?;
        Ok(sample)
    }

    pub fn read_sample_into(
        &self,
        sample_index: u64,
        out_buf: &mut [u8],
    ) -> Result<usize, EngineError> {
        let mut out_bytes = 0usize;
        let st = unsafe {
            sys::nle_mov_read_sample(
                self.raw.as_ptr(),
                sample_index,
                out_buf.as_mut_ptr(),
                out_buf.len(),
                &mut out_bytes,
            )
        };
        check_status(st)?;
        Ok(out_bytes)
    }

    pub fn read_sample(&self, sample_index: u64) -> Result<Vec<u8>, EngineError> {
        let info = self.get_sample_info(sample_index)?;
        let size = usize::try_from(info.size_bytes).map_err(|_| EngineError::OutOfMemory)?;
        if size == 0 {
            return Ok(Vec::new());
        }
        let mut buf = vec![0u8; size];
        let n = self.read_sample_into(sample_index, &mut buf)?;
        buf.truncate(n);
        Ok(buf)
    }

    pub fn extract_prores_dct_at_pts(
        &self,
        decoder: &ProResDecoder,
        pts_ticks: TimeTicks,
    ) -> Result<ProResDctFrame, EngineError> {
        let mut out_dct: *mut sys::NleProResDctBuffer = ptr::null_mut();
        let st = unsafe {
            sys::nle_mov_extract_prores_dct_at_pts(
                self.raw.as_ptr(),
                decoder.raw.as_ptr(),
                pts_ticks,
                &mut out_dct,
            )
        };
        check_status(st)?;
        let raw = NonNull::new(out_dct).ok_or(EngineError::Internal)?;
        ProResDctFrame::from_raw(raw)
    }

    pub fn extract_prores_dct_frame(
        &self,
        decoder: &ProResDecoder,
        frame_index: u64,
    ) -> Result<ProResDctFrame, EngineError> {
        let mut out_dct: *mut sys::NleProResDctBuffer = ptr::null_mut();
        let st = unsafe {
            sys::nle_mov_extract_prores_dct_frame(
                self.raw.as_ptr(),
                decoder.raw.as_ptr(),
                frame_index,
                &mut out_dct,
            )
        };
        check_status(st)?;
        let raw = NonNull::new(out_dct).ok_or(EngineError::Internal)?;
        ProResDctFrame::from_raw(raw)
    }
}

/// Safe RAII handle to the multi-threaded C++20 `ProResEntropyDecoder`.
pub struct ProResDecoder {
    raw: NonNull<sys::NleProResDecoderHandle>,
}

// Safety: C++ ProResEntropyDecoder serializes job dispatch via submit_mutex_ and executes slices disjointly.
unsafe impl Send for ProResDecoder {}
unsafe impl Sync for ProResDecoder {}

impl Drop for ProResDecoder {
    fn drop(&mut self) {
        unsafe { sys::nle_prores_decoder_destroy(self.raw.as_ptr()) };
    }
}

impl ProResDecoder {
    pub fn new(worker_threads: u32) -> Result<Self, EngineError> {
        let mut out: *mut sys::NleProResDecoderHandle = ptr::null_mut();
        let st = unsafe { sys::nle_prores_decoder_create(worker_threads, &mut out) };
        check_status(st)?;
        let raw = NonNull::new(out).ok_or(EngineError::Internal)?;
        Ok(Self { raw })
    }

    pub fn decode_packet_dct(
        &self,
        packet_bytes: &[u8],
        pts_ticks: TimeTicks,
        fallback_matrix: ColorMatrix,
        fallback_range: ColorRange,
    ) -> Result<ProResDctFrame, EngineError> {
        if packet_bytes.is_empty() {
            return Err(EngineError::InvalidArg);
        }
        let mut out_dct: *mut sys::NleProResDctBuffer = ptr::null_mut();
        let st = unsafe {
            sys::nle_prores_decode_packet_dct(
                self.raw.as_ptr(),
                packet_bytes.as_ptr(),
                packet_bytes.len(),
                pts_ticks,
                fallback_matrix,
                fallback_range,
                &mut out_dct,
            )
        };
        check_status(st)?;
        let raw = NonNull::new(out_dct).ok_or(EngineError::Internal)?;
        ProResDctFrame::from_raw(raw)
    }
}

/// Zero-copy RAII view into decoded ProRes 422 DCT coefficient blocks and quantization metadata.
pub struct ProResDctFrame {
    raw: NonNull<sys::NleProResDctBuffer>,
    info: ProResDctInfo,
}

// Safety: ProResDctFrame is strictly immutable once returned across FFI.
unsafe impl Send for ProResDctFrame {}
unsafe impl Sync for ProResDctFrame {}

impl Drop for ProResDctFrame {
    fn drop(&mut self) {
        unsafe { sys::nle_prores_dct_release(self.raw.as_ptr()) };
    }
}

impl ProResDctFrame {
    fn from_raw(raw: NonNull<sys::NleProResDctBuffer>) -> Result<Self, EngineError> {
        let mut info = ProResDctInfo::default();
        let st = unsafe { sys::nle_prores_dct_info(raw.as_ptr(), &mut info) };
        if let Err(err) = check_status(st) {
            unsafe { sys::nle_prores_dct_release(raw.as_ptr()) };
            return Err(err);
        }
        Ok(Self { raw, info })
    }

    pub fn info(&self) -> &ProResDctInfo {
        &self.info
    }

    pub fn y_blocks(&self) -> &[i16] {
        let ptr = unsafe { sys::nle_prores_dct_y_blocks(self.raw.as_ptr()) };
        checked_i16_slice(ptr, self.info.y_i16_len)
    }

    pub fn u_blocks(&self) -> &[i16] {
        let ptr = unsafe { sys::nle_prores_dct_u_blocks(self.raw.as_ptr()) };
        checked_i16_slice(ptr, self.info.u_i16_len)
    }

    pub fn v_blocks(&self) -> &[i16] {
        let ptr = unsafe { sys::nle_prores_dct_v_blocks(self.raw.as_ptr()) };
        checked_i16_slice(ptr, self.info.v_i16_len)
    }

    pub fn y_blocks_bytes(&self) -> &[u8] {
        checked_i16_as_bytes(self.y_blocks())
    }

    pub fn u_blocks_bytes(&self) -> &[u8] {
        checked_i16_as_bytes(self.u_blocks())
    }

    pub fn v_blocks_bytes(&self) -> &[u8] {
        checked_i16_as_bytes(self.v_blocks())
    }

    pub fn slice_qscales(&self) -> &[u16] {
        let mut count = 0usize;
        let ptr = unsafe { sys::nle_prores_dct_slice_qscales(self.raw.as_ptr(), &mut count) };
        checked_u16_slice(ptr, count)
    }

    pub fn mb_qscales(&self) -> &[u16] {
        let mut count = 0usize;
        let ptr = unsafe { sys::nle_prores_dct_mb_qscales(self.raw.as_ptr(), &mut count) };
        checked_u16_slice(ptr, count)
    }

    pub fn luma_qmat(&self) -> &[u8; 64] {
        &self.info.luma_qmat
    }

    pub fn chroma_qmat(&self) -> &[u8; 64] {
        &self.info.chroma_qmat
    }
}
