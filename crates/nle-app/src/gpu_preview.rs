use std::collections::HashMap;
use std::path::Path;

use nle_core::TimeTicks;
use nle_engine_ffi::native_prores::{ColorMatrix, ColorRange, NativeMovDemuxer, ProResDecoder};
use nle_engine_ffi::NativeMediaDecoder;
use nle_render::{
    GpuRenderEngine, PooledTextureId, ProResFrameUpload, ScaleFilter, ToneMapMode, YuvMatrix,
    YuvRange,
};
use nle_ui::{PreviewScaleFilter, PreviewToneMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeRouteKind {
    ProResMov,
    MediaFoundationVideo,
    FfmpegFallback,
}

fn is_non_file_uri(path: &str) -> bool {
    path.is_empty() || path.contains("://")
}

fn map_color_matrix(matrix: ColorMatrix) -> YuvMatrix {
    match matrix {
        ColorMatrix::Bt601 => YuvMatrix::Bt601,
        ColorMatrix::Bt709 => YuvMatrix::Bt709,
        ColorMatrix::Bt2020 => YuvMatrix::Bt2020,
    }
}

fn map_color_range(range: ColorRange) -> YuvRange {
    match range {
        ColorRange::Full => YuvRange::Full,
        ColorRange::Limited => YuvRange::Limited,
    }
}

/// Native-first decode router:
/// - ProRes `.mov` -> `NativeMovDemuxer` + `ProResDecoder` -> `GpuRenderEngine::upload_prores_frame`
/// - H.264 / HEVC `.mp4`/`.m4v`/`.mov` -> `NativeMediaDecoder::decode_nv12` -> `GpuRenderEngine::upload_nv12_frame`
/// - Other codecs or synthetic URIs -> FFmpeg / CPU fallback
pub struct NativeDecodeRouter {
    mov_demuxers: HashMap<String, NativeMovDemuxer>,
    prores_decoder: Option<ProResDecoder>,
    mf_decoders: HashMap<String, NativeMediaDecoder>,
    y_buf: Vec<u8>,
    uv_buf: Vec<u8>,
}

impl Default for NativeDecodeRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeDecodeRouter {
    pub fn new() -> Self {
        Self {
            mov_demuxers: HashMap::new(),
            prores_decoder: ProResDecoder::new(0).ok(),
            mf_decoders: HashMap::new(),
            y_buf: Vec::new(),
            uv_buf: Vec::new(),
        }
    }

    pub fn classify_path(path: &Path) -> NativeRouteKind {
        if path.to_str().is_some_and(is_non_file_uri) {
            return NativeRouteKind::FfmpegFallback;
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "mov" => NativeRouteKind::ProResMov,
            "mp4" | "m4v" => NativeRouteKind::MediaFoundationVideo,
            _ => NativeRouteKind::FfmpegFallback,
        }
    }

    pub fn try_upload_frame(
        &mut self,
        slot: usize,
        path: &str,
        pts_ticks: TimeTicks,
        gpu: &mut GpuRenderEngine,
    ) -> Option<PooledTextureId> {
        if is_non_file_uri(path) {
            return None;
        }
        let p = Path::new(path);
        match Self::classify_path(p) {
            NativeRouteKind::ProResMov => {
                if let Some(tex) = self.try_upload_prores(slot, path, pts_ticks, gpu) {
                    return Some(tex);
                }
                self.try_upload_mf_nv12(slot, path, pts_ticks, gpu)
            }
            NativeRouteKind::MediaFoundationVideo => {
                self.try_upload_mf_nv12(slot, path, pts_ticks, gpu)
            }
            NativeRouteKind::FfmpegFallback => None,
        }
    }

    fn try_upload_prores(
        &mut self,
        slot: usize,
        path: &str,
        pts_ticks: TimeTicks,
        gpu: &mut GpuRenderEngine,
    ) -> Option<PooledTextureId> {
        let decoder = self.prores_decoder.as_ref()?;
        if !self.mov_demuxers.contains_key(path) {
            let demuxer = NativeMovDemuxer::open(path).ok()?;
            self.mov_demuxers.insert(path.to_owned(), demuxer);
        }
        let demuxer = self.mov_demuxers.get(path)?;
        let dct = demuxer
            .extract_prores_dct_at_pts(decoder, pts_ticks)
            .ok()?;
        let info = dct.info();
        let upload = ProResFrameUpload {
            width: info.width,
            height: info.height,
            mb_width: info.mb_width,
            mb_height: info.mb_height,
            matrix: map_color_matrix(info.color_matrix),
            range: map_color_range(info.color_range),
            luma_qmat: dct.luma_qmat(),
            chroma_qmat: dct.chroma_qmat(),
            mb_qscales: dct.mb_qscales(),
            y_blocks_bytes: dct.y_blocks_bytes(),
            u_blocks_bytes: dct.u_blocks_bytes(),
            v_blocks_bytes: dct.v_blocks_bytes(),
        };
        gpu.upload_prores_frame(slot, &upload).ok()
    }

    fn try_upload_mf_nv12(
        &mut self,
        slot: usize,
        path: &str,
        pts_ticks: TimeTicks,
        gpu: &mut GpuRenderEngine,
    ) -> Option<PooledTextureId> {
        if !NativeMediaDecoder::is_available() {
            return None;
        }
        if !self.mf_decoders.contains_key(path) {
            let dec = NativeMediaDecoder::open(path).ok()?;
            self.mf_decoders.insert(path.to_owned(), dec);
        }
        let dec = self.mf_decoders.get(path)?;
        let info = dec.probe().ok()?;
        if info.has_video == 0 || info.width == 0 || info.height == 0 {
            return None;
        }
        let width = info.width as usize;
        let height = info.height as usize;
        let y_cap = width.checked_mul(height)?;
        let uv_w = width.checked_add(width & 1)?;
        let uv_h = (height + 1) / 2;
        let uv_cap = uv_w.checked_mul(uv_h)?;

        if self.y_buf.len() < y_cap {
            self.y_buf.resize(y_cap, 0);
        }
        if self.uv_buf.len() < uv_cap {
            self.uv_buf.resize(uv_cap, 0);
        }

        let nv12 = dec
            .decode_nv12(pts_ticks, &mut self.y_buf[..y_cap], &mut self.uv_buf[..uv_cap])
            .ok()?;
        let y_plane = self.y_buf.get(..nv12.y_bytes)?;
        let uv_plane = self.uv_buf.get(..nv12.uv_bytes)?;
        gpu.upload_nv12_frame(
            slot,
            nv12.width,
            nv12.height,
            YuvMatrix::Bt709,
            YuvRange::Limited,
            y_plane,
            uv_plane,
        )
        .ok()
    }

    #[allow(dead_code)]
    pub fn decode_audio_f32(
        &mut self,
        path: &str,
        start_pts_ticks: TimeTicks,
        max_frames: usize,
    ) -> Option<(u32, u32, Vec<f32>)> {
        if is_non_file_uri(path) || max_frames == 0 || !NativeMediaDecoder::is_available() {
            return None;
        }
        if !self.mf_decoders.contains_key(path) {
            let dec = NativeMediaDecoder::open(path).ok()?;
            self.mf_decoders.insert(path.to_owned(), dec);
        }
        let dec = self.mf_decoders.get(path)?;
        let info = dec.probe().ok()?;
        if info.has_audio == 0 || info.audio_channels == 0 {
            return None;
        }
        let channels = info.audio_channels;
        let buf_len = max_frames.checked_mul(channels as usize)?;
        let mut pcm_buf = vec![0.0_f32; buf_len];
        let (out_frames, out_sr, out_ch) = dec
            .decode_audio_f32(start_pts_ticks, &mut pcm_buf, channels)
            .ok()?;
        let used = out_frames.checked_mul(out_ch as usize)?;
        if used > pcm_buf.len() {
            return None;
        }
        pcm_buf.truncate(used);
        Some((out_sr, out_ch, pcm_buf))
    }
}

pub fn preview_filter_to_render(filter: PreviewScaleFilter) -> ScaleFilter {
    match filter {
        PreviewScaleFilter::Bilinear => ScaleFilter::Bilinear,
        PreviewScaleFilter::Bicubic => ScaleFilter::Bicubic,
        PreviewScaleFilter::Lanczos => ScaleFilter::Lanczos,
    }
}

pub fn preview_tone_map_to_render(mode: PreviewToneMap) -> ToneMapMode {
    match mode {
        PreviewToneMap::None => ToneMapMode::None,
        PreviewToneMap::Aces => ToneMapMode::Aces,
        PreviewToneMap::Reinhard => ToneMapMode::Reinhard,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_path_routes_extensions_and_rejects_synthetic_uris() {
        assert_eq!(
            NativeDecodeRouter::classify_path(Path::new("D:/media/clip.mov")),
            NativeRouteKind::ProResMov
        );
        assert_eq!(
            NativeDecodeRouter::classify_path(Path::new("D:/media/CLIP.MOV")),
            NativeRouteKind::ProResMov
        );
        assert_eq!(
            NativeDecodeRouter::classify_path(Path::new("D:/media/shot.mp4")),
            NativeRouteKind::MediaFoundationVideo
        );
        assert_eq!(
            NativeDecodeRouter::classify_path(Path::new("D:/media/shot.m4v")),
            NativeRouteKind::MediaFoundationVideo
        );
        assert_eq!(
            NativeDecodeRouter::classify_path(Path::new("D:/media/archive.mkv")),
            NativeRouteKind::FfmpegFallback
        );
        assert_eq!(
            NativeDecodeRouter::classify_path(Path::new("synthetic://bars?w=640&h=360")),
            NativeRouteKind::FfmpegFallback
        );
        assert_eq!(
            NativeDecodeRouter::classify_path(Path::new("synthetic://bars.mov")),
            NativeRouteKind::FfmpegFallback
        );
        assert_eq!(
            NativeDecodeRouter::classify_path(Path::new("photo://live")),
            NativeRouteKind::FfmpegFallback
        );
        assert_eq!(
            NativeDecodeRouter::classify_path(Path::new("")),
            NativeRouteKind::FfmpegFallback
        );
    }

    #[test]
    fn filter_and_tonemap_conversions_map_all_variants() {
        assert_eq!(
            preview_filter_to_render(PreviewScaleFilter::Bilinear),
            ScaleFilter::Bilinear
        );
        assert_eq!(
            preview_filter_to_render(PreviewScaleFilter::Bicubic),
            ScaleFilter::Bicubic
        );
        assert_eq!(
            preview_filter_to_render(PreviewScaleFilter::Lanczos),
            ScaleFilter::Lanczos
        );

        assert_eq!(
            preview_tone_map_to_render(PreviewToneMap::None),
            ToneMapMode::None
        );
        assert_eq!(
            preview_tone_map_to_render(PreviewToneMap::Aces),
            ToneMapMode::Aces
        );
        assert_eq!(
            preview_tone_map_to_render(PreviewToneMap::Reinhard),
            ToneMapMode::Reinhard
        );

        assert_eq!(map_color_matrix(ColorMatrix::Bt601), YuvMatrix::Bt601);
        assert_eq!(map_color_matrix(ColorMatrix::Bt709), YuvMatrix::Bt709);
        assert_eq!(map_color_matrix(ColorMatrix::Bt2020), YuvMatrix::Bt2020);
        assert_eq!(map_color_range(ColorRange::Full), YuvRange::Full);
        assert_eq!(map_color_range(ColorRange::Limited), YuvRange::Limited);
    }

    #[test]
    fn decode_audio_f32_rejects_synthetic_uris_and_zero_frames() {
        let mut router = NativeDecodeRouter::new();
        assert!(router.decode_audio_f32("synthetic://bars", 0, 1024).is_none());
        assert!(router.decode_audio_f32("", 0, 1024).is_none());
        assert!(router.decode_audio_f32("C:/nonexistent/audio.mp4", 0, 0).is_none());
        assert!(router
            .decode_audio_f32("C:/nonexistent/definitely_missing_file_12345.mp4", 0, 1024)
            .is_none());
    }
}
