//! Release A/B bench: real H.264 decode, CPU composite vs GPU uber-shader.
//!
//! `nle-engine-ffi` is a dev-dependency only, so the production `nle-render` graph stays unchanged.

use std::env;
use std::path::PathBuf;
use std::time::Instant;

use nle_core::{ColorGradeParams, TICKS_PER_SECOND};
use nle_engine_ffi::{
    ColorMatrix, ColorRange, NativeMediaDecoder, NativeMovDemuxer, ProResDecoder,
};
use nle_render::ProResFrameUpload;
use nle_engine_ffi::{
    apply_color_grade_rgba8, composite_overlay_rgba8, EncoderAudioCodec, EncoderJobConfig,
    EncoderJobState, EncoderQueue, EncoderRateControl, EncoderScaleMode, EncoderVideoCodec,
    EngineConfig, NleEngine,
};
use nle_render::{
    GpuRenderEngine, LayerParams, RenderScale, ScaleFilter, YuvMatrix, YuvRange, MASK_GRADE,
    MASK_LUT,
};

fn main() {
    let mut input: Option<String> = None;
    let mut frames = 120u32;
    let mut warmup = 10u32;
    let mut layers = 4usize;
    let mut blur = false;
    let mut out_mp4: Option<String> = None;
    let mut scale = RenderScale::Full;
    let mut scale_filter = ScaleFilter::Bilinear;
    let mut async_readback = false;
    let mut native_prores = false;
    let mut native_mf = false;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--input" => input = args.next(),
            "--frames" => frames = args.next().and_then(|v| v.parse().ok()).unwrap_or(120),
            "--warmup" => warmup = args.next().and_then(|v| v.parse().ok()).unwrap_or(10),
            "--layers" => layers = args.next().and_then(|v| v.parse().ok()).unwrap_or(4),
            "--blur" => blur = true,
            "--out-mp4" => out_mp4 = args.next(),
            "--scale" => {
                scale = match args.next().as_deref() {
                    Some("full") => RenderScale::Full,
                    Some("half") => RenderScale::Half,
                    Some("quarter") => RenderScale::Quarter,
                    other => {
                        eprintln!("--scale expects full, half, or quarter, got {other:?}");
                        std::process::exit(2);
                    }
                };
            }
            "--scale-filter" => {
                scale_filter = match args.next().as_deref() {
                    Some("bilinear") => ScaleFilter::Bilinear,
                    Some("bicubic") => ScaleFilter::Bicubic,
                    Some("lanczos") => ScaleFilter::Lanczos,
                    other => {
                        eprintln!(
                            "--scale-filter expects bilinear, bicubic, or lanczos, got {other:?}"
                        );
                        std::process::exit(2);
                    }
                };
            }
            "--async-readback" => async_readback = true,
            "--native-prores" => native_prores = true,
            "--native-mf" => native_mf = true,
            "--help" => {
                println!(
                    "usage: real_media_bench [--native-prores | --native-mf] [--input file.mp4|.mov] [--frames 120] [--warmup 10] [--layers 4] [--blur] [--scale full|half|quarter] [--scale-filter bilinear|bicubic|lanczos] [--async-readback] [--out-mp4 out.mp4]"
                );
                return;
            }
            other => {
                eprintln!("unknown argument {other}");
                std::process::exit(2);
            }
        }
    }
    layers = layers.clamp(1, 4);
    if native_prores && native_mf {
        eprintln!("--native-prores and --native-mf are separate decode paths");
        std::process::exit(2);
    }
    if native_mf {
        if out_mp4.is_some() {
            eprintln!("--out-mp4 is not supported with --native-mf (zero-FFmpeg mode)");
            std::process::exit(2);
        }
        run_native_mf(
            input,
            frames.max(1),
            warmup,
            layers,
            blur,
            scale,
            scale_filter,
            async_readback,
        );
        return;
    }
    if native_prores {
        if out_mp4.is_some() {
            eprintln!("--out-mp4 is not supported with --native-prores (zero-FFmpeg mode)");
            std::process::exit(2);
        }
        run_native_prores(
            input,
            frames.max(1),
            warmup,
            layers,
            blur,
            scale,
            scale_filter,
            async_readback,
        );
        return;
    }
    let input_path = match input {
        Some(path) => path,
        None => generate_sample_mp4(960, 540, warmup + frames + 8),
    };

    let cpu_decoder = NleEngine::new(EngineConfig {
        frame_cache_max_bytes: 512 * 1024 * 1024,
        decode_threads: 0,
        prefer_hw_decode: true,
    })
    .expect("nle cpu decoder");
    let gpu_decoder = NleEngine::new(EngineConfig {
        frame_cache_max_bytes: 512 * 1024 * 1024,
        decode_threads: 0,
        prefer_hw_decode: true,
    })
    .expect("nle gpu decoder");
    let info = gpu_decoder.probe(&input_path).expect("probe");
    println!("EH-RENDER-BENCH-009 (P0 direct NV12 + persistent decoder + single-submit)");
    println!("input={input_path}");
    println!(
        "video={}x{} fps={}/{} duration_ticks={} measured_frames={frames} warmup={warmup} layers={layers} blur={blur} scale={scale:?} filter={scale_filter:?} async_readback={async_readback}",
        info.width, info.height, info.fps_num, info.fps_den, info.duration_ticks
    );

    let mut gpu = GpuRenderEngine::open(512 * 1024 * 1024).expect("gpu");
    gpu.set_render_scale(scale);
    gpu.set_scale_filter(scale_filter);
    gpu.warmup().expect("warmup pipelines");
    println!(
        "adapter={} software={} timestamp_query={}",
        gpu.adapter_name(),
        gpu.is_software(),
        gpu.timestamp_supported()
    );

    let fps_den = info.fps_den.max(1);
    let fps_num = info.fps_num.max(1);
    let mut cpu_decode = Vec::with_capacity(frames as usize);
    let mut cpu_render = Vec::with_capacity(frames as usize);
    let mut cpu_total = Vec::with_capacity(frames as usize);
    let mut gpu_decode = Vec::with_capacity(frames as usize);
    let mut gpu_upload = Vec::with_capacity(frames as usize);
    let mut gpu_sync = Vec::with_capacity(frames as usize);
    let mut gpu_ts = Vec::new();
    let mut gpu_readback = Vec::with_capacity(frames as usize);
    let mut gpu_total = Vec::with_capacity(frames as usize);
    let mut exported: Vec<Vec<u8>> = Vec::new();

    let total_needed = warmup + frames;
    let params = layer_params(layers);

    // PATH A: CPU RGBA8 decode + CPU composite/grade/blur
    for index in 0..total_needed {
        let pts = frame_pts(index, fps_num, fps_den);
        let t0 = Instant::now();
        let frame = cpu_decoder
            .decode_frame_rgba8(&input_path, pts)
            .unwrap_or_else(|err| panic!("cpu decode frame {index}: {err}"));
        let decode_ms = elapsed_ms(t0);
        let tight = tight_rgba(
            frame.as_rgba_slice(),
            frame.width(),
            frame.height(),
            frame.stride_bytes(),
        );
        let width = frame.width();
        let height = frame.height();

        if index < warmup {
            let _ = run_cpu(&tight, width, height, layers, blur);
            continue;
        }

        let t_cpu = Instant::now();
        let _cpu_frame = run_cpu(&tight, width, height, layers, blur);
        let render_ms = elapsed_ms(t_cpu);
        cpu_decode.push(decode_ms);
        cpu_render.push(render_ms);
        cpu_total.push(decode_ms + render_ms);
    }

    // PATH B: Direct NV12 decode -> single-submit GPU YUV->RGBA + uber-shader composite
    for index in 0..total_needed {
        let pts = frame_pts(index, fps_num, fps_den);
        let t0 = Instant::now();
        let nv12 = gpu_decoder
            .decode_frame_nv12(&input_path, pts)
            .unwrap_or_else(|err| panic!("nv12 decode frame {index}: {err}"));
        let decode_ms = elapsed_ms(t0);
        let width = nv12.width();
        let height = nv12.height();
        let matrix = yuv_matrix_from_ffi(nv12.color_matrix());
        let range = yuv_range_from_ffi(nv12.color_range());

        if index < warmup {
            let source = gpu
                .upload_nv12_frame(0, width, height, matrix, range, nv12.y_plane(), nv12.uv_plane())
                .expect("warmup nv12 upload");
            let _ = gpu
                .render_external_layers(width, height, &vec![source; layers], &params, blur)
                .expect("warmup composite");
            let _ = gpu.wait_idle().expect("warmup wait");
            continue;
        }

        let t_up = Instant::now();
        let source = gpu
            .upload_nv12_frame(0, width, height, matrix, range, nv12.y_plane(), nv12.uv_plane())
            .expect("nv12 upload");
        let upload_ms = elapsed_ms(t_up);
        let sources = vec![source; layers];
        let output = gpu
            .render_external_layers(width, height, &sources, &params, blur)
            .expect("gpu composite");
        let timing = gpu.wait_idle().expect("wait_idle");
        let (out_w, out_h) = gpu.output_size(width, height);
        let t_rb = Instant::now();
        if async_readback {
            gpu.stage_readback(output, out_w, out_h).expect("stage readback");
            let mut delayed = Vec::new();
            if gpu
                .take_delayed_readback(&mut delayed)
                .expect("take readback")
                .is_some()
                && out_mp4.is_some()
            {
                exported.push(delayed);
            }
        } else {
            let pixels = gpu.read_rgba(output, out_w, out_h).expect("readback");
            if out_mp4.is_some() {
                exported.push(pixels);
            }
        }
        let readback_ms = elapsed_ms(t_rb);
        gpu_decode.push(decode_ms);
        gpu_upload.push(upload_ms);
        gpu_sync.push(timing.wait_ms);
        if let Some(ts) = timing.timestamp_ms {
            gpu_ts.push(ts);
        }
        gpu_readback.push(readback_ms);
        gpu_total.push(decode_ms + upload_ms + timing.wait_ms + readback_ms);
    }

    if let Ok(backend) = gpu_decoder.decode_backend_info(Some(&input_path)) {
        println!(
            "decode_backend={} is_hardware={} codec={} decode_threads={}",
            backend.backend_name,
            backend.is_hardware,
            backend.codec_name,
            backend.decode_threads
        );
    }

    let sustained_fps = sustained_pipeline(
        &gpu_decoder,
        &mut gpu,
        &input_path,
        fps_num,
        fps_den,
        warmup,
        frames,
        layers,
        blur,
    );
    let pool = gpu.pool_stats();

    if async_readback {
        let mut flushed = 0u32;
        let mut tail = Vec::new();
        while gpu
            .flush_delayed_readback(&mut tail)
            .expect("flush readback")
            .is_some()
        {
            flushed += 1;
            if out_mp4.is_some() {
                exported.push(std::mem::take(&mut tail));
            }
        }
        println!("async_readback_flushed={flushed}");
    }

    if let Some(path) = out_mp4 {
        export_mp4(&path, &exported, info.width, info.height, fps_num, fps_den);
        println!("exported={path} frames={}", exported.len());
    }

    println!();
    println!("PATH A  CPU  decode_avg_ms={:.3} decode_p99_ms={:.3} render_avg_ms={:.3} render_p99_ms={:.3} total_avg_ms={:.3} total_p99_ms={:.3} fps={:.2} pass_60fps={:.1}% pass_30fps={:.1}%",
        avg(&cpu_decode), p99(&cpu_decode), avg(&cpu_render), p99(&cpu_render), avg(&cpu_total), p99(&cpu_total),
        fps_of(&cpu_total), pass_rate(&cpu_total, 16.7), pass_rate(&cpu_total, 33.3));
    println!("PATH B  GPU  decode_avg_ms={:.3} decode_p99_ms={:.3} upload_avg_ms={:.3} upload_p99_ms={:.3} gpu_sync_avg_ms={:.3} gpu_sync_p99_ms={:.3} timestamp_avg_ms={} readback_avg_ms={:.3} readback_p99_ms={:.3} total_sync_avg_ms={:.3} total_sync_p99_ms={:.3} sync_fps={:.2} sustained_pipeline_fps={:.2} pass_60fps={:.1}% pass_30fps={:.1}%",
        avg(&gpu_decode), p99(&gpu_decode), avg(&gpu_upload), p99(&gpu_upload), avg(&gpu_sync), p99(&gpu_sync),
        timestamp_text(&gpu_ts), avg(&gpu_readback), p99(&gpu_readback), avg(&gpu_total), p99(&gpu_total),
        fps_of(&gpu_total), sustained_fps, pass_rate(&gpu_total, 16.7), pass_rate(&gpu_total, 33.3));
    println!(
        "VRAM   hit_rate={:.4} gpu_texture_creates={} active_vram_mb={:.2} binding_rebuilds={} fresh_allocs={} evictions={}",
        pool.hit_rate(),
        gpu.gpu_texture_creates(),
        pool.active_vram_mb(),
        gpu.binding_rebuilds(),
        pool.fresh_allocs,
        pool.evictions
    );
    let speedup = avg(&cpu_total) / avg(&gpu_total).max(0.001);
    let cpu_fps = fps_of(&cpu_total);
    println!(
        "SPEEDUP cpu_total_avg/gpu_total_sync_avg={speedup:.2}x cpu_fps={cpu_fps:.2} gpu_sustained_fps={sustained_fps:.2}"
    );
}

fn sustained_pipeline(
    decoder: &NleEngine,
    gpu: &mut GpuRenderEngine,
    path: &str,
    fps_num: u32,
    fps_den: u32,
    warmup: u32,
    frames: u32,
    layers: usize,
    blur: bool,
) -> f32 {
    let params = layer_params(layers);
    let start_index = warmup;
    let pts0 = frame_pts(start_index, fps_num, fps_den);
    let first = decoder.decode_frame_nv12(path, pts0).expect("sustained nv12 decode");
    let width = first.width();
    let height = first.height();
    let matrix = yuv_matrix_from_ffi(first.color_matrix());
    let range = yuv_range_from_ffi(first.color_range());
    let source = gpu
        .upload_nv12_frame(0, width, height, matrix, range, first.y_plane(), first.uv_plane())
        .expect("sustained upload");
    let _ = gpu
        .render_external_layers(width, height, &vec![source; layers], &params, blur)
        .expect("sustained render");

    let started = Instant::now();
    for step in 1..frames {
        let pts = frame_pts(start_index + step, fps_num, fps_den);
        let frame = decoder.decode_frame_nv12(path, pts).expect("sustained nv12 decode");
        let _ = gpu.wait_idle().expect("sustained wait");
        let source = gpu
            .upload_nv12_frame(
                0,
                frame.width(),
                frame.height(),
                yuv_matrix_from_ffi(frame.color_matrix()),
                yuv_range_from_ffi(frame.color_range()),
                frame.y_plane(),
                frame.uv_plane(),
            )
            .expect("sustained upload");
        let _ = gpu
            .render_external_layers(frame.width(), frame.height(), &vec![source; layers], &params, blur)
            .expect("sustained render");
    }
    let _ = gpu.wait_idle().expect("sustained final");
    let secs = started.elapsed().as_secs_f32().max(0.000_1);
    (frames.saturating_sub(1).max(1) as f32) / secs
}

fn run_cpu(rgba: &[u8], width: u32, height: u32, layers: usize, blur: bool) -> Vec<u8> {
    let mut dst = vec![0u8; rgba.len()];
    let grade = ColorGradeParams {
        saturation: 1.1,
        temperature: 0.05,
        gain: [1.05, 1.0, 0.97],
        ..ColorGradeParams::default()
    };
    for layer in 0..layers {
        let mut src = rgba.to_vec();
        apply_color_grade_rgba8(&grade, 0.85, &mut src, width, height).expect("cpu grade");
        let opacity = 1.0 - layer as f32 * 0.15;
        composite_overlay_rgba8(&mut dst, width, height, &src, width, height, opacity)
            .expect("cpu composite");
    }
    if blur {
        separable_blur(&mut dst, width, height);
    }
    dst
}

fn yuv_matrix_from_ffi(code: u32) -> YuvMatrix {
    match code {
        0 => YuvMatrix::Bt601,
        2 => YuvMatrix::Bt2020,
        _ => YuvMatrix::Bt709,
    }
}

fn yuv_range_from_ffi(code: u32) -> YuvRange {
    if code == 0 {
        YuvRange::Full
    } else {
        YuvRange::Limited
    }
}

fn layer_params(layers: usize) -> Vec<LayerParams> {
    (0..layers)
        .map(|index| LayerParams {
            opacity: 1.0 - index as f32 * 0.12,
            pos_x: index as f32 * 0.01,
            pos_y: index as f32 * -0.008,
            scale_x: 1.0 - index as f32 * 0.02,
            scale_y: 1.0 - index as f32 * 0.02,
            mask: MASK_GRADE | MASK_LUT,
            exposure: 0.08,
            contrast: 0.06,
            saturation: 1.1,
            temperature: 0.04,
            highlights: 0.05,
            shadows: -0.03,
            lut_intensity: 1.0,
            ..LayerParams::default()
        })
        .collect()
}

fn separable_blur(pixels: &mut [u8], width: u32, height: u32) {
    let w = width as usize;
    let h = height as usize;
    let mut tmp = vec![0u8; pixels.len()];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u32; 4];
            for tap in [-2isize, -1, 0, 1, 2] {
                let sx = (x as isize + tap).clamp(0, w as isize - 1) as usize;
                let i = (y * w + sx) * 4;
                for c in 0..4 {
                    acc[c] += pixels[i + c] as u32;
                }
            }
            let o = (y * w + x) * 4;
            for c in 0..4 {
                tmp[o + c] = (acc[c] / 5) as u8;
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u32; 4];
            for tap in [-2isize, -1, 0, 1, 2] {
                let sy = (y as isize + tap).clamp(0, h as isize - 1) as usize;
                let i = (sy * w + x) * 4;
                for c in 0..4 {
                    acc[c] += tmp[i + c] as u32;
                }
            }
            let o = (y * w + x) * 4;
            for c in 0..4 {
                pixels[o + c] = (acc[c] / 5) as u8;
            }
        }
    }
}

fn tight_rgba(src: &[u8], width: u32, height: u32, stride: u32) -> Vec<u8> {
    let row = (width as usize) * 4;
    let tight = row * height as usize;
    if stride as usize == row && src.len() >= tight {
        return src[..tight].to_vec();
    }
    let mut out = vec![0u8; tight];
    let stride = stride as usize;
    for y in 0..height as usize {
        let n = row.min(src.len().saturating_sub(y * stride));
        out[y * row..y * row + n].copy_from_slice(&src[y * stride..y * stride + n]);
    }
    out
}

fn generate_sample_mp4(width: u32, height: u32, frames: u32) -> String {
    let path = env::temp_dir().join("eh-render-bench-009.mp4");
    let path_s = path.to_string_lossy().to_string();
    let _ = std::fs::remove_file(&path);
    let queue = EncoderQueue::new(1).expect("encoder queue");
    let cfg = EncoderJobConfig {
        input_path: None,
        output_path: path_s.clone(),
        container_format: "mp4".into(),
        video_codec: EncoderVideoCodec::H264,
        audio_codec: EncoderAudioCodec::Aac,
        width,
        height,
        fps_num: 30,
        fps_den: 1,
        scale_mode: EncoderScaleMode::FitLetterbox,
        rate_control: EncoderRateControl::Vbr,
        video_bitrate_kbps: 4000,
        crf: 20,
        audio_sample_rate: 48_000,
        audio_channels: 2,
        audio_bitrate_kbps: 128,
        lut_cube_path: None,
        watermark_text: Some("EH-RENDER-BENCH-009".into()),
        burn_timecode: true,
        synthetic_frame_count: frames,
    };
    let job = queue.submit(&cfg).expect("submit synthetic mp4");
    queue.start().expect("start encoder");
    for _ in 0..400 {
        let tel = queue.job_telemetry(job).expect("telemetry");
        if tel.state == EncoderJobState::Completed {
            println!(
                "generated_sample={} encoder={} bytes={}",
                path.display(),
                tel.selected_encoder,
                tel.output_bytes
            );
            return path_s;
        }
        if tel.state == EncoderJobState::Failed {
            panic!("sample encode failed: {}", tel.error_message);
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("sample encode timed out: {}", path.display());
}

fn export_mp4(path: &str, frames: &[Vec<u8>], width: u32, height: u32, fps_num: u32, fps_den: u32) {
    if frames.is_empty() {
        return;
    }
    let _ = std::fs::remove_file(path);
    let queue = EncoderQueue::new(1).expect("export queue");
    let cfg = EncoderJobConfig {
        input_path: None,
        output_path: path.to_string(),
        container_format: "mp4".into(),
        video_codec: EncoderVideoCodec::H264,
        audio_codec: EncoderAudioCodec::None,
        width,
        height,
        fps_num: fps_num.max(1),
        fps_den: fps_den.max(1),
        scale_mode: EncoderScaleMode::Stretch,
        rate_control: EncoderRateControl::Vbr,
        video_bitrate_kbps: 8000,
        crf: 18,
        audio_sample_rate: 48_000,
        audio_channels: 0,
        audio_bitrate_kbps: 0,
        lut_cube_path: None,
        watermark_text: None,
        burn_timecode: false,
        synthetic_frame_count: 0,
    };
    let refs: Vec<&[u8]> = frames.iter().map(|f| f.as_slice()).collect();
    let job = queue
        .submit_frames(&cfg, &refs, width, height, &[])
        .expect("submit readback");
    queue.start().expect("start export");
    for _ in 0..800 {
        let tel = queue.job_telemetry(job).expect("export tel");
        if tel.state == EncoderJobState::Completed {
            return;
        }
        if tel.state == EncoderJobState::Failed {
            eprintln!("export failed: {}", tel.error_message);
            let dump = PathBuf::from(format!("{path}.rgba"));
            let _ = std::fs::write(&dump, frames[0].as_slice());
            eprintln!("wrote fallback {}", dump.display());
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

fn frame_pts(index: u32, fps_num: u32, fps_den: u32) -> i64 {
    (index as i64) * (TICKS_PER_SECOND as i64) * (fps_den as i64) / (fps_num.max(1) as i64)
}

fn elapsed_ms(start: Instant) -> f32 {
    start.elapsed().as_secs_f32() * 1000.0
}

fn avg(values: &[f32]) -> f32 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f32>() / values.len() as f32
    }
}

fn p99(values: &[f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let mut copy = values.to_vec();
    copy.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let index = ((copy.len() - 1) as f32 * 0.99).round() as usize;
    copy[index]
}

fn fps_of(total_ms: &[f32]) -> f32 {
    let mean = avg(total_ms);
    if mean <= 0.0 {
        0.0
    } else {
        1000.0 / mean
    }
}

fn pass_rate(total_ms: &[f32], budget: f32) -> f32 {
    if total_ms.is_empty() {
        return 0.0;
    }
    let ok = total_ms.iter().filter(|v| **v <= budget).count();
    (ok as f32) * 100.0 / total_ms.len() as f32
}

fn timestamp_text(values: &[f32]) -> String {
    if values.is_empty() {
        "n/a".into()
    } else {
        format!("{:.3}", avg(values))
    }
}

fn timestamp_p99_text(values: &[f32]) -> String {
    if values.is_empty() {
        "n/a".into()
    } else {
        format!("{:.3}", p99(values))
    }
}

struct TempFileGuard(Option<PathBuf>);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn yuv_matrix_from_native(matrix: ColorMatrix) -> YuvMatrix {
    match matrix {
        ColorMatrix::Bt601 => YuvMatrix::Bt601,
        ColorMatrix::Bt709 => YuvMatrix::Bt709,
        ColorMatrix::Bt2020 => YuvMatrix::Bt2020,
    }
}

fn yuv_range_from_native(range: ColorRange) -> YuvRange {
    match range {
        ColorRange::Full => YuvRange::Full,
        ColorRange::Limited => YuvRange::Limited,
    }
}

#[allow(clippy::too_many_arguments)]
fn run_native_mf(
    input: Option<String>,
    frames: u32,
    warmup: u32,
    layers: usize,
    blur: bool,
    scale: RenderScale,
    scale_filter: ScaleFilter,
    async_readback: bool,
) {
    if !NativeMediaDecoder::is_available() {
        panic!("NativeMediaDecoder is not available on this OS");
    }
    let input_path = match input {
        Some(path) => path,
        None => write_embedded_mf_sample(),
    };
    let decoder = NativeMediaDecoder::open(&input_path)
        .unwrap_or_else(|err| panic!("NativeMediaDecoder::open({input_path}) failed: {err}"));
    let info = decoder.probe().expect("native mf probe");
    if info.has_video == 0 || info.width == 0 || info.height == 0 {
        panic!("native mf input has no video: {input_path}");
    }
    let mut gpu = GpuRenderEngine::open_for_frame(info.width, info.height).expect("gpu");
    gpu.set_render_scale(scale);
    gpu.set_scale_filter(scale_filter);
    gpu.warmup().expect("warmup pipelines");
    println!("NATIVE-MF-BENCH (Media Foundation NV12, NLE_ENABLE_FFMPEG off)");
    println!("input={input_path}");
    println!(
        "video={}x{} fps={}/{} duration_ticks={} measured_frames={frames} warmup={warmup} layers={layers} blur={blur} scale={scale:?} filter={scale_filter:?} async_readback={async_readback} hardware={}",
        info.width, info.height, info.fps_num, info.fps_den, info.duration_ticks, info.is_hardware
    );
    println!(
        "adapter={} software={} timestamp_query={}",
        gpu.adapter_name(),
        gpu.is_software(),
        gpu.timestamp_supported()
    );

    let fps_den = info.fps_den.max(1);
    let fps_num = info.fps_num.max(1);
    let ticks_per_frame = (TICKS_PER_SECOND as i64) * (fps_den as i64) / (fps_num as i64).max(1);
    let loop_frames = if ticks_per_frame > 0 && info.duration_ticks > 0 {
        (info.duration_ticks / ticks_per_frame).max(1)
    } else {
        1
    };
    let matrix = if info.height > 576 {
        YuvMatrix::Bt709
    } else {
        YuvMatrix::Bt601
    };
    let range = YuvRange::Limited;
    let params = layer_params(layers);
    let y_bytes = (info.width as usize) * (info.height as usize);
    let uv_bytes = y_bytes / 2;
    let mut y_plane = vec![0u8; y_bytes];
    let mut uv_plane = vec![0u8; uv_bytes];
    let mut sync_ms = Vec::with_capacity(frames as usize);
    let mut upload_ms = Vec::with_capacity(frames as usize);
    let mut decode_ms = Vec::with_capacity(frames as usize);

    for index in 0..warmup + frames {
        let pts = frame_pts((index as i64 % loop_frames) as u32, fps_num, fps_den);
        let t_dec = Instant::now();
        let frame = decoder
            .decode_nv12(pts, &mut y_plane, &mut uv_plane)
            .unwrap_or_else(|err| panic!("native mf decode {index}: {err}"));
        let dec = elapsed_ms(t_dec);
        let t_up = Instant::now();
        let source = gpu
            .upload_nv12_frame(
                0,
                frame.width,
                frame.height,
                matrix,
                range,
                &y_plane[..frame.y_bytes.min(y_plane.len())],
                &uv_plane[..frame.uv_bytes.min(uv_plane.len())],
            )
            .expect("mf nv12 upload");
        let up = elapsed_ms(t_up);
        let sources = vec![source; layers];
        let output = gpu
            .render_external_layers(frame.width, frame.height, &sources, &params, blur)
            .expect("mf composite");
        let t_sync = Instant::now();
        let timing = gpu.wait_idle().expect("mf wait");
        let sync = elapsed_ms(t_sync);
        let (ow, oh) = gpu.output_size(frame.width, frame.height);
        if async_readback {
            gpu.stage_readback(output, ow, oh).expect("mf stage");
            let mut delayed = Vec::new();
            let _ = gpu.take_delayed_readback(&mut delayed);
        } else {
            let _ = gpu.read_rgba(output, ow, oh).expect("mf readback");
        }
        if index >= warmup {
            decode_ms.push(dec);
            upload_ms.push(up);
            sync_ms.push(sync.max(timing.wait_ms));
        }
    }
    if async_readback {
        let mut tail = Vec::new();
        let mut flushed = 0u32;
        while gpu.flush_delayed_readback(&mut tail).expect("mf flush").is_some() {
            flushed += 1;
        }
        println!("async_readback_flushed={flushed}");
    }
    println!(
        "PATH B  GPU  decode_avg_ms={:.3} upload_avg_ms={:.3} gpu_sync_avg_ms={:.3} gpu_sync_p99_ms={:.3}",
        avg(&decode_ms),
        avg(&upload_ms),
        avg(&sync_ms),
        p99(&sync_ms)
    );
    let pool = gpu.pool_stats();
    println!(
        "VRAM   hit_rate={:.4} gpu_texture_creates={} active_vram_mb={:.2} binding_rebuilds={} evictions={}",
        pool.hit_rate(),
        gpu.gpu_texture_creates(),
        pool.active_vram_mb(),
        gpu.binding_rebuilds(),
        pool.evictions
    );
}

#[allow(clippy::too_many_arguments)]
fn run_native_prores(
    input: Option<String>,
    frames: u32,
    warmup: u32,
    layers: usize,
    blur: bool,
    scale: RenderScale,
    scale_filter: ScaleFilter,
    async_readback: bool,
) {
    let (input_path, _temp_guard) = match input {
        Some(path) => (path, TempFileGuard(None)),
        None => {
            let path = generate_synthetic_prores_mov(960, 540, warmup + frames + 8);
            let s = path.to_string_lossy().to_string();
            (s, TempFileGuard(Some(path)))
        }
    };

    let demuxer = NativeMovDemuxer::open(&input_path)
        .unwrap_or_else(|err| panic!("NativeMovDemuxer::open({input_path}) failed: {err}"));
    let info = demuxer.probe().expect("native mov probe");
    assert!(
        info.has_video != 0 && info.video_frame_count > 0,
        "input has no video frames: {input_path}"
    );
    let decoder = ProResDecoder::new(0).expect("native ProResDecoder");

    let mut gpu = GpuRenderEngine::open_for_frame(info.width, info.height).expect("gpu");
    gpu.set_render_scale(scale);
    gpu.set_scale_filter(scale_filter);
    gpu.warmup().expect("warmup pipelines");

    let fps_den = info.fps_den.max(1);
    let fps_num = info.fps_num.max(1);
    let frame_count = info.video_frame_count.max(1);
    let start_pts = demuxer
        .get_sample_info(0)
        .map(|s| s.pts_ticks)
        .unwrap_or(0);

    println!("NATIVE-PRORES-BENCH (Zero-FFmpeg MOV demux + C++20 ProRes entropy + WGSL GPU IDCT)");
    println!("input={input_path}");
    println!(
        "video={}x{} codec={:?} fps={}/{} video_frames={} duration_ticks={} measured_frames={frames} warmup={warmup} layers={layers} blur={blur} scale={scale:?} filter={scale_filter:?} async_readback={async_readback}",
        info.width,
        info.height,
        info.video_codec,
        fps_num,
        fps_den,
        info.video_frame_count,
        info.duration_ticks
    );
    println!(
        "adapter={} software={} timestamp_query={}",
        gpu.adapter_name(),
        gpu.is_software(),
        gpu.timestamp_supported()
    );

    let params = layer_params(layers);
    let mut packet_buf = Vec::new();
    let mut readback_buf = Vec::new();

    for index in 0..warmup {
        let frame_idx = (index as u64) % frame_count;
        let pts = start_pts + frame_pts(frame_idx as u32, fps_num, fps_den);
        let sample = demuxer.seek_pts(pts).expect("warmup seek_pts");
        let needed = sample.size_bytes as usize;
        if packet_buf.len() < needed {
            packet_buf.resize(needed, 0);
        }
        let packet_len = demuxer
            .read_sample_into(sample.sample_index, &mut packet_buf)
            .expect("warmup read_sample_into");
        let dct = decoder
            .decode_packet_dct(
                &packet_buf[..packet_len],
                sample.pts_ticks,
                info.color_matrix,
                info.color_range,
            )
            .expect("warmup decode_packet_dct");
        let dct_info = dct.info();
        let source = gpu
            .upload_prores_frame(
                0,
                &ProResFrameUpload {
                    width: dct_info.width,
                    height: dct_info.height,
                    mb_width: dct_info.mb_width,
                    mb_height: dct_info.mb_height,
                    matrix: yuv_matrix_from_native(dct_info.color_matrix),
                    range: yuv_range_from_native(dct_info.color_range),
                    luma_qmat: dct.luma_qmat(),
                    chroma_qmat: dct.chroma_qmat(),
                    mb_qscales: dct.mb_qscales(),
                    y_blocks_bytes: dct.y_blocks_bytes(),
                    u_blocks_bytes: dct.u_blocks_bytes(),
                    v_blocks_bytes: dct.v_blocks_bytes(),
                },
            )
            .expect("warmup upload_prores_frame");
        let sources = [source; 4];
        let _ = gpu
            .render_external_layers(
                dct_info.width,
                dct_info.height,
                &sources[..layers],
                &params,
                blur,
            )
            .expect("warmup composite");
        let _ = gpu.wait_idle().expect("warmup wait_idle");
    }

    let creates_after_warmup = gpu.gpu_texture_creates();
    let rebuilds_after_warmup = gpu.binding_rebuilds();

    let mut demux_ms_samples = Vec::with_capacity(frames as usize);
    let mut entropy_ms_samples = Vec::with_capacity(frames as usize);
    let mut upload_ms_samples = Vec::with_capacity(frames as usize);
    let mut gpu_sync_ms_samples = Vec::with_capacity(frames as usize);
    let mut gpu_ts_samples = Vec::with_capacity(frames as usize);
    let mut readback_ms_samples = Vec::with_capacity(frames as usize);
    let mut no_readback_total_samples = Vec::with_capacity(frames as usize);
    let mut total_sync_samples = Vec::with_capacity(frames as usize);

    for step in 0..frames {
        let index = warmup + step;
        let frame_idx = (index as u64) % frame_count;
        let target_pts = start_pts + frame_pts(frame_idx as u32, fps_num, fps_den);

        let t_demux = Instant::now();
        let sample = demuxer
            .seek_pts(target_pts)
            .unwrap_or_else(|err| panic!("seek_pts frame {index}: {err}"));
        let needed = sample.size_bytes as usize;
        if packet_buf.len() < needed {
            packet_buf.resize(needed, 0);
        }
        let packet_len = demuxer
            .read_sample_into(sample.sample_index, &mut packet_buf)
            .unwrap_or_else(|err| panic!("read_sample_into {}: {err}", sample.sample_index));
        let demux_ms = elapsed_ms(t_demux);

        let t_entropy = Instant::now();
        let dct = decoder
            .decode_packet_dct(
                &packet_buf[..packet_len],
                sample.pts_ticks,
                info.color_matrix,
                info.color_range,
            )
            .unwrap_or_else(|err| panic!("decode_packet_dct frame {index}: {err}"));
        let entropy_ms = elapsed_ms(t_entropy);

        let dct_info = dct.info();
        let width = dct_info.width;
        let height = dct_info.height;
        let t_upload = Instant::now();
        let source = gpu
            .upload_prores_frame(
                0,
                &ProResFrameUpload {
                    width,
                    height,
                    mb_width: dct_info.mb_width,
                    mb_height: dct_info.mb_height,
                    matrix: yuv_matrix_from_native(dct_info.color_matrix),
                    range: yuv_range_from_native(dct_info.color_range),
                    luma_qmat: dct.luma_qmat(),
                    chroma_qmat: dct.chroma_qmat(),
                    mb_qscales: dct.mb_qscales(),
                    y_blocks_bytes: dct.y_blocks_bytes(),
                    u_blocks_bytes: dct.u_blocks_bytes(),
                    v_blocks_bytes: dct.v_blocks_bytes(),
                },
            )
            .expect("upload_prores_frame");
        let upload_ms = elapsed_ms(t_upload);

        let sources = [source; 4];
        let t_sync = Instant::now();
        let output = gpu
            .render_external_layers(width, height, &sources[..layers], &params, blur)
            .expect("render_external_layers");
        let timing = gpu.wait_idle().expect("wait_idle");
        let gpu_sync_ms = elapsed_ms(t_sync);

        let (out_w, out_h) = gpu.output_size(width, height);
        let t_rb = Instant::now();
        if async_readback {
            gpu.stage_readback(output, out_w, out_h)
                .expect("stage_readback");
            let _ = gpu
                .take_delayed_readback(&mut readback_buf)
                .expect("take_delayed_readback");
        } else {
            gpu.read_rgba_into(output, out_w, out_h, &mut readback_buf)
                .expect("read_rgba_into");
        }
        let readback_ms = elapsed_ms(t_rb);

        demux_ms_samples.push(demux_ms);
        entropy_ms_samples.push(entropy_ms);
        upload_ms_samples.push(upload_ms);
        gpu_sync_ms_samples.push(gpu_sync_ms);
        if let Some(ts) = timing.timestamp_ms {
            gpu_ts_samples.push(ts);
        }
        readback_ms_samples.push(readback_ms);
        let no_rb = demux_ms + entropy_ms + upload_ms + gpu_sync_ms;
        no_readback_total_samples.push(no_rb);
        total_sync_samples.push(no_rb + readback_ms);
    }

    if async_readback {
        while gpu
            .flush_delayed_readback(&mut readback_buf)
            .expect("flush_delayed_readback")
            .is_some()
        {}
    }

    let sustained_fps = sustained_pipeline_native_prores(
        &demuxer,
        &decoder,
        &info,
        &mut gpu,
        start_pts,
        fps_num,
        fps_den,
        warmup,
        frames,
        layers,
        blur,
        &mut packet_buf,
    );

    let pool = gpu.pool_stats();
    let total_sync_fps = fps_of(&total_sync_samples);
    let no_readback_sync_fps = fps_of(&no_readback_total_samples);
    let steady_texture_creates = gpu.gpu_texture_creates().saturating_sub(creates_after_warmup);
    let steady_binding_rebuilds = gpu.binding_rebuilds().saturating_sub(rebuilds_after_warmup);

    println!();
    println!(
        "PRORES STAGE  demux_avg_ms={:.3} demux_p99_ms={:.3} entropy_avg_ms={:.3} entropy_p99_ms={:.3} upload_avg_ms={:.3} upload_p99_ms={:.3} gpu_sync_avg_ms={:.3} gpu_sync_p99_ms={:.3} timestamp_avg_ms={} timestamp_p99_ms={} readback_avg_ms={:.3} readback_p99_ms={:.3}",
        avg(&demux_ms_samples),
        p99(&demux_ms_samples),
        avg(&entropy_ms_samples),
        p99(&entropy_ms_samples),
        avg(&upload_ms_samples),
        p99(&upload_ms_samples),
        avg(&gpu_sync_ms_samples),
        p99(&gpu_sync_ms_samples),
        timestamp_text(&gpu_ts_samples),
        timestamp_p99_text(&gpu_ts_samples),
        avg(&readback_ms_samples),
        p99(&readback_ms_samples),
    );
    println!(
        "PRORES TOTAL  total_sync_avg_ms={:.3} total_sync_p99_ms={:.3} no_readback_avg_ms={:.3} no_readback_p99_ms={:.3} total_sync_fps={:.2} no_readback_sync_fps={:.2} sustained_pipeline_fps={:.2} pass_60fps={:.1}% pass_30fps={:.1}%",
        avg(&total_sync_samples),
        p99(&total_sync_samples),
        avg(&no_readback_total_samples),
        p99(&no_readback_total_samples),
        total_sync_fps,
        no_readback_sync_fps,
        sustained_fps,
        pass_rate(&no_readback_total_samples, 16.7),
        pass_rate(&no_readback_total_samples, 33.3),
    );
    println!(
        "VRAM   hit_rate={:.4} gpu_texture_creates={} steady_texture_creates={} active_vram_mb={:.2} binding_rebuilds={} steady_binding_rebuilds={} fresh_allocs={} evictions={}",
        pool.hit_rate(),
        gpu.gpu_texture_creates(),
        steady_texture_creates,
        pool.active_vram_mb(),
        gpu.binding_rebuilds(),
        steady_binding_rebuilds,
        pool.fresh_allocs,
        pool.evictions
    );
}

#[allow(clippy::too_many_arguments)]
fn sustained_pipeline_native_prores(
    demuxer: &NativeMovDemuxer,
    decoder: &ProResDecoder,
    info: &nle_engine_ffi::NativeMovInfo,
    gpu: &mut GpuRenderEngine,
    start_pts: i64,
    fps_num: u32,
    fps_den: u32,
    warmup: u32,
    frames: u32,
    layers: usize,
    blur: bool,
    packet_buf: &mut Vec<u8>,
) -> f32 {
    let params = layer_params(layers);
    let frame_count = info.video_frame_count.max(1);

    let decode_frame = |index: u32, buf: &mut Vec<u8>| {
        let frame_idx = (index as u64) % frame_count;
        let pts = start_pts + frame_pts(frame_idx as u32, fps_num, fps_den);
        let sample = demuxer.seek_pts(pts).expect("sustained seek_pts");
        let needed = sample.size_bytes as usize;
        if buf.len() < needed {
            buf.resize(needed, 0);
        }
        let len = demuxer
            .read_sample_into(sample.sample_index, buf)
            .expect("sustained read_sample_into");
        decoder
            .decode_packet_dct(
                &buf[..len],
                sample.pts_ticks,
                info.color_matrix,
                info.color_range,
            )
            .expect("sustained decode_packet_dct")
    };

    let dct0 = decode_frame(warmup, packet_buf);
    let dct0_info = dct0.info();
    let src0 = gpu
        .upload_prores_frame(
            0,
            &ProResFrameUpload {
                width: dct0_info.width,
                height: dct0_info.height,
                mb_width: dct0_info.mb_width,
                mb_height: dct0_info.mb_height,
                matrix: yuv_matrix_from_native(dct0_info.color_matrix),
                range: yuv_range_from_native(dct0_info.color_range),
                luma_qmat: dct0.luma_qmat(),
                chroma_qmat: dct0.chroma_qmat(),
                mb_qscales: dct0.mb_qscales(),
                y_blocks_bytes: dct0.y_blocks_bytes(),
                u_blocks_bytes: dct0.u_blocks_bytes(),
                v_blocks_bytes: dct0.v_blocks_bytes(),
            },
        )
        .expect("sustained upload 0");
    let sources0 = [src0; 4];
    let _ = gpu
        .render_external_layers(
            dct0_info.width,
            dct0_info.height,
            &sources0[..layers],
            &params,
            blur,
        )
        .expect("sustained render 0");
    drop(dct0);

    let started = Instant::now();
    for step in 1..frames {
        let dct = decode_frame(warmup + step, packet_buf);
        let _ = gpu.wait_idle().expect("sustained wait");
        let dct_info = dct.info();
        let src = gpu
            .upload_prores_frame(
                0,
                &ProResFrameUpload {
                    width: dct_info.width,
                    height: dct_info.height,
                    mb_width: dct_info.mb_width,
                    mb_height: dct_info.mb_height,
                    matrix: yuv_matrix_from_native(dct_info.color_matrix),
                    range: yuv_range_from_native(dct_info.color_range),
                    luma_qmat: dct.luma_qmat(),
                    chroma_qmat: dct.chroma_qmat(),
                    mb_qscales: dct.mb_qscales(),
                    y_blocks_bytes: dct.y_blocks_bytes(),
                    u_blocks_bytes: dct.u_blocks_bytes(),
                    v_blocks_bytes: dct.v_blocks_bytes(),
                },
            )
            .expect("sustained upload");
        let sources = [src; 4];
        let _ = gpu
            .render_external_layers(
                dct_info.width,
                dct_info.height,
                &sources[..layers],
                &params,
                blur,
            )
            .expect("sustained render");
    }
    let _ = gpu.wait_idle().expect("sustained final");
    let secs = started.elapsed().as_secs_f32().max(0.000_1);
    (frames.saturating_sub(1).max(1) as f32) / secs
}

fn generate_synthetic_prores_mov(width: u16, height: u16, total_frames: u32) -> PathBuf {
    const PROGRESSIVE_SCAN: [usize; 64] = [
        0, 1, 8, 9, 2, 3, 10, 11, 16, 17, 24, 25, 18, 19, 26, 27, 4, 5, 12, 13, 20, 21, 28, 29, 32,
        33, 40, 41, 34, 35, 42, 43, 6, 7, 14, 15, 22, 23, 30, 31, 36, 37, 44, 45, 48, 49, 56, 57,
        38, 39, 46, 47, 50, 51, 58, 59, 52, 53, 60, 61, 54, 55, 62, 63,
    ];

    #[derive(Clone, Copy)]
    struct Codebook {
        k_rice: u32,
        k_exp: u32,
        switch_bits: u32,
    }

    const FIRST_DC_CB: Codebook = Codebook {
        k_rice: 5,
        k_exp: 6,
        switch_bits: 0,
    };
    const DC_CBS: [Codebook; 7] = [
        Codebook { k_rice: 0, k_exp: 1, switch_bits: 0 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 0 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 0 },
        Codebook { k_rice: 2, k_exp: 3, switch_bits: 1 },
        Codebook { k_rice: 2, k_exp: 3, switch_bits: 1 },
        Codebook { k_rice: 3, k_exp: 4, switch_bits: 0 },
        Codebook { k_rice: 3, k_exp: 4, switch_bits: 0 },
    ];
    const AC_RUN_CBS: [Codebook; 16] = [
        Codebook { k_rice: 0, k_exp: 1, switch_bits: 2 },
        Codebook { k_rice: 0, k_exp: 1, switch_bits: 2 },
        Codebook { k_rice: 0, k_exp: 1, switch_bits: 1 },
        Codebook { k_rice: 0, k_exp: 1, switch_bits: 1 },
        Codebook { k_rice: 0, k_exp: 1, switch_bits: 0 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 1 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 1 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 1 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 1 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 0 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 0 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 0 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 0 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 0 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 0 },
        Codebook { k_rice: 2, k_exp: 3, switch_bits: 0 },
    ];
    const AC_LEVEL_CBS: [Codebook; 10] = [
        Codebook { k_rice: 0, k_exp: 1, switch_bits: 0 },
        Codebook { k_rice: 0, k_exp: 2, switch_bits: 2 },
        Codebook { k_rice: 0, k_exp: 1, switch_bits: 1 },
        Codebook { k_rice: 0, k_exp: 1, switch_bits: 2 },
        Codebook { k_rice: 0, k_exp: 1, switch_bits: 0 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 0 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 0 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 0 },
        Codebook { k_rice: 1, k_exp: 2, switch_bits: 0 },
        Codebook { k_rice: 2, k_exp: 3, switch_bits: 0 },
    ];

    struct BitWriter {
        bytes: Vec<u8>,
        cur: u8,
        bits: u8,
    }
    impl BitWriter {
        fn new() -> Self {
            Self {
                bytes: Vec::new(),
                cur: 0,
                bits: 0,
            }
        }
        fn write_bits(&mut self, val: u32, n: u32) {
            for i in (0..n).rev() {
                let bit = ((val >> i) & 1) as u8;
                self.cur = (self.cur << 1) | bit;
                self.bits += 1;
                if self.bits == 8 {
                    self.bytes.push(self.cur);
                    self.cur = 0;
                    self.bits = 0;
                }
            }
        }
        fn write_codeword(&mut self, cb: Codebook, val: u32) {
            let switch_limit = (cb.switch_bits + 1) << cb.k_rice;
            if val < switch_limit {
                let q = val >> cb.k_rice;
                let rem = val & ((1u32 << cb.k_rice) - 1);
                self.write_bits(0, q);
                self.write_bits(1, 1);
                self.write_bits(rem, cb.k_rice);
                return;
            }
            let mut adjusted = val - switch_limit;
            let mut m = 0u32;
            loop {
                let bucket = 1u32 << (m + cb.k_exp);
                if adjusted < bucket {
                    break;
                }
                adjusted -= bucket;
                m += 1;
            }
            let q = cb.switch_bits + 1 + m;
            self.write_bits(0, q);
            self.write_bits(1, 1);
            self.write_bits(adjusted, m + cb.k_exp);
        }
        fn finish(mut self) -> Vec<u8> {
            if self.bits > 0 {
                self.cur <<= 8 - self.bits;
                self.bytes.push(self.cur);
            }
            self.bytes
        }
    }

    fn encode_plane(blocks: &[i16], n_blocks: usize) -> Vec<u8> {
        let mut bw = BitWriter::new();
        let dc0 = blocks[0] as i32;
        let u0 = if dc0 >= 0 {
            (dc0 * 2) as u32
        } else {
            ((-dc0) * 2 - 1) as u32
        };
        bw.write_codeword(FIRST_DC_CB, u0);
        let mut prev_dc = dc0;
        let mut sign = 0u32;
        let mut prev_u = 5u32;
        for b in 1..n_blocks {
            let dc = blocks[b * 64] as i32;
            let diff = dc - prev_dc;
            prev_dc = dc;
            let u = if diff == 0 {
                0
            } else {
                let abs_diff = diff.unsigned_abs();
                let diff_sign = u32::from(diff < 0);
                if diff_sign == sign {
                    abs_diff * 2 - 1
                } else {
                    sign ^= 1;
                    abs_diff * 2
                }
            };
            bw.write_codeword(DC_CBS[(prev_u as usize).min(6)], u);
            prev_u = u;
        }
        let mut prev_pos = n_blocks - 1;
        let mut prev_run = 4u32;
        let mut prev_level = 2u32;
        let max_pos = 64 * n_blocks;
        for pos in n_blocks..max_pos {
            let block_idx = pos % n_blocks;
            let scan_idx = pos / n_blocks;
            let coeff = blocks[block_idx * 64 + PROGRESSIVE_SCAN[scan_idx]];
            if coeff == 0 {
                continue;
            }
            let run = (pos - prev_pos - 1) as u32;
            prev_pos = pos;
            let abs_coeff = coeff.unsigned_abs() as u32;
            let lev_m1 = abs_coeff - 1;
            let sign_bit = u32::from(coeff < 0);
            bw.write_codeword(AC_RUN_CBS[(prev_run as usize).min(15)], run);
            bw.write_codeword(AC_LEVEL_CBS[(prev_level as usize).min(9)], lev_m1);
            bw.write_bits(sign_bit, 1);
            prev_run = run;
            prev_level = abs_coeff;
        }
        bw.finish()
    }

    fn make_box(fourcc: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + payload.len());
        out.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
        out.extend_from_slice(fourcc);
        out.extend_from_slice(payload);
        out
    }

    fn make_fullbox(fourcc: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
        let mut payload = Vec::with_capacity(4 + body.len());
        payload.push(version);
        payload.push(((flags >> 16) & 0xFF) as u8);
        payload.push(((flags >> 8) & 0xFF) as u8);
        payload.push((flags & 0xFF) as u8);
        payload.extend_from_slice(body);
        make_box(fourcc, &payload)
    }

    let mb_width = (width as usize).div_ceil(16);
    let mb_height = (height as usize).div_ceil(16);
    let total_mbs = mb_width * mb_height;
    let luma_qmat = [4u8; 64];
    let chroma_qmat = [6u8; 64];

    let distinct = total_frames.clamp(1, 16) as usize;
    let mut unique_packets = Vec::with_capacity(distinct);
    let mut y_blocks = vec![0i16; total_mbs * 4 * 64];
    let mut u_blocks = vec![0i16; total_mbs * 2 * 64];
    let mut v_blocks = vec![0i16; total_mbs * 2 * 64];

    for f in 0..distinct {
        for mb in 0..total_mbs {
            let mb_x = mb % mb_width;
            let mb_y = mb / mb_width;
            for b in 0..4 {
                let base = (mb * 4 + b) * 64;
                y_blocks[base] = (((mb_x + mb_y + f + b) % 17) as i16 - 8) * 6;
                y_blocks[base + 1] = ((mb_x + f) % 5) as i16 - 2;
                y_blocks[base + 8] = ((mb_y + f) % 5) as i16 - 2;
            }
            for b in 0..2 {
                let base = (mb * 2 + b) * 64;
                u_blocks[base] = (((mb_x + f + b) % 9) as i16 - 4) * 3;
                v_blocks[base] = (((mb_y + f + b) % 9) as i16 - 4) * 3;
            }
        }

        let log2_slice_mb_w = 3u8;
        let slice_mb_width = 1usize << log2_slice_mb_w;
        let mut slices = Vec::new();
        for mb_y in 0..mb_height {
            let mut mb_x = 0usize;
            let mut rem = mb_width;
            let mut step = slice_mb_width;
            while rem > 0 {
                while step > rem {
                    step >>= 1;
                }
                let mb_idx_start = mb_y * mb_width + mb_x;
                let y_bytes = encode_plane(&y_blocks[mb_idx_start * 4 * 64..], 4 * step);
                let u_bytes = encode_plane(&u_blocks[mb_idx_start * 2 * 64..], 2 * step);
                let v_bytes = encode_plane(&v_blocks[mb_idx_start * 2 * 64..], 2 * step);
                let mut sl = Vec::with_capacity(8 + y_bytes.len() + u_bytes.len() + v_bytes.len());
                sl.push(8u8 << 3);
                sl.push(16);
                sl.extend_from_slice(&(y_bytes.len() as u16).to_be_bytes());
                sl.extend_from_slice(&(u_bytes.len() as u16).to_be_bytes());
                sl.extend_from_slice(&(v_bytes.len() as u16).to_be_bytes());
                sl.extend_from_slice(&y_bytes);
                sl.extend_from_slice(&u_bytes);
                sl.extend_from_slice(&v_bytes);
                slices.push(sl);
                mb_x += step;
                rem -= step;
            }
        }

        let hdr_size: u16 = 20 + 64 + 64;
        let pic_hdr_size = 8u32;
        let slice_table_size = (slices.len() * 2) as u32;
        let total_slice_bytes: u32 = slices.iter().map(|s| s.len() as u32).sum();
        let pic_data_size = pic_hdr_size + slice_table_size + total_slice_bytes;
        let frame_size = 8 + hdr_size as u32 + pic_data_size;

        let mut pkt = Vec::with_capacity(frame_size as usize);
        pkt.extend_from_slice(&frame_size.to_be_bytes());
        pkt.extend_from_slice(b"icpf");
        pkt.extend_from_slice(&hdr_size.to_be_bytes());
        pkt.extend_from_slice(&0u16.to_be_bytes());
        pkt.extend_from_slice(b"nle0");
        pkt.extend_from_slice(&width.to_be_bytes());
        pkt.extend_from_slice(&height.to_be_bytes());
        pkt.push(2u8 << 6); // 4:2:2 progressive
        pkt.push(0);
        pkt.push(1);
        pkt.push(1);
        pkt.push(1); // BT.709
        pkt.push(0x30);
        pkt.push(0);
        pkt.push(0x03);
        pkt.extend_from_slice(&luma_qmat);
        pkt.extend_from_slice(&chroma_qmat);
        pkt.push((pic_hdr_size as u8) << 3);
        pkt.extend_from_slice(&pic_data_size.to_be_bytes());
        pkt.extend_from_slice(&(slices.len() as u16).to_be_bytes());
        pkt.push(log2_slice_mb_w << 4);
        for sl in &slices {
            pkt.extend_from_slice(&(sl.len() as u16).to_be_bytes());
        }
        for sl in &slices {
            pkt.extend_from_slice(sl);
        }
        unique_packets.push(pkt);
    }

    let mut ftyp_payload = Vec::new();
    ftyp_payload.extend_from_slice(b"qt  ");
    ftyp_payload.extend_from_slice(&0x2005_0300u32.to_be_bytes());
    ftyp_payload.extend_from_slice(b"qt  ");
    let ftyp = make_box(b"ftyp", &ftyp_payload);

    let mdat_data_start = ftyp.len() + 8;
    let mut mdat_body = Vec::new();
    let mut unique_offsets = Vec::with_capacity(distinct);
    for pkt in &unique_packets {
        unique_offsets.push((mdat_data_start + mdat_body.len()) as u32);
        mdat_body.extend_from_slice(pkt);
    }
    let mdat = make_box(b"mdat", &mdat_body);

    let count = total_frames.max(1) as usize;
    let mut chunk_offsets = Vec::with_capacity(count);
    let mut sample_sizes = Vec::with_capacity(count);
    for i in 0..count {
        let u = i % distinct;
        chunk_offsets.push(unique_offsets[u]);
        sample_sizes.push(unique_packets[u].len() as u32);
    }

    let mut colr_payload = Vec::new();
    colr_payload.extend_from_slice(b"nclx");
    colr_payload.extend_from_slice(&1u16.to_be_bytes());
    colr_payload.extend_from_slice(&1u16.to_be_bytes());
    colr_payload.extend_from_slice(&1u16.to_be_bytes());
    colr_payload.push(0x00);
    let colr = make_box(b"colr", &colr_payload);

    let mut entry_payload = vec![0u8; 78];
    entry_payload[7] = 1;
    entry_payload[24..26].copy_from_slice(&width.to_be_bytes());
    entry_payload[26..28].copy_from_slice(&height.to_be_bytes());
    entry_payload[67] = 0x18;
    entry_payload.extend_from_slice(&colr);
    let mut stsd_body = Vec::new();
    stsd_body.extend_from_slice(&1u32.to_be_bytes());
    stsd_body.extend_from_slice(&make_box(b"apch", &entry_payload));
    let stsd = make_fullbox(b"stsd", 0, 0, &stsd_body);

    // 30 fps: timescale 30000, delta 1000
    let mut stts_body = Vec::new();
    stts_body.extend_from_slice(&1u32.to_be_bytes());
    stts_body.extend_from_slice(&(count as u32).to_be_bytes());
    stts_body.extend_from_slice(&1000u32.to_be_bytes());
    let stts = make_fullbox(b"stts", 0, 0, &stts_body);

    let mut stsc_body = Vec::new();
    stsc_body.extend_from_slice(&1u32.to_be_bytes());
    stsc_body.extend_from_slice(&1u32.to_be_bytes());
    stsc_body.extend_from_slice(&1u32.to_be_bytes());
    stsc_body.extend_from_slice(&1u32.to_be_bytes());
    let stsc = make_fullbox(b"stsc", 0, 0, &stsc_body);

    let mut stsz_body = Vec::new();
    stsz_body.extend_from_slice(&0u32.to_be_bytes());
    stsz_body.extend_from_slice(&(sample_sizes.len() as u32).to_be_bytes());
    for sz in &sample_sizes {
        stsz_body.extend_from_slice(&sz.to_be_bytes());
    }
    let stsz = make_fullbox(b"stsz", 0, 0, &stsz_body);

    let mut stco_body = Vec::new();
    stco_body.extend_from_slice(&(chunk_offsets.len() as u32).to_be_bytes());
    for off in &chunk_offsets {
        stco_body.extend_from_slice(&off.to_be_bytes());
    }
    let stco = make_fullbox(b"stco", 0, 0, &stco_body);

    let mut stbl_payload = Vec::new();
    stbl_payload.extend_from_slice(&stsd);
    stbl_payload.extend_from_slice(&stts);
    stbl_payload.extend_from_slice(&stsc);
    stbl_payload.extend_from_slice(&stsz);
    stbl_payload.extend_from_slice(&stco);
    let minf = make_box(b"minf", &make_box(b"stbl", &stbl_payload));

    let duration = (count as u32) * 1000;
    let mut mdhd_body = Vec::new();
    mdhd_body.extend_from_slice(&0u32.to_be_bytes());
    mdhd_body.extend_from_slice(&0u32.to_be_bytes());
    mdhd_body.extend_from_slice(&30000u32.to_be_bytes());
    mdhd_body.extend_from_slice(&duration.to_be_bytes());
    mdhd_body.extend_from_slice(&0u32.to_be_bytes());
    let mdhd = make_fullbox(b"mdhd", 0, 0, &mdhd_body);

    let mut hdlr_body = Vec::new();
    hdlr_body.extend_from_slice(&0u32.to_be_bytes());
    hdlr_body.extend_from_slice(b"vide");
    hdlr_body.resize(20, 0);
    let hdlr = make_fullbox(b"hdlr", 0, 0, &hdlr_body);

    let mut mdia_payload = Vec::new();
    mdia_payload.extend_from_slice(&mdhd);
    mdia_payload.extend_from_slice(&hdlr);
    mdia_payload.extend_from_slice(&minf);
    let mdia = make_box(b"mdia", &mdia_payload);

    let mut tkhd_body = vec![0u8; 80];
    tkhd_body[8..12].copy_from_slice(&1u32.to_be_bytes());
    tkhd_body[72..76].copy_from_slice(&((width as u32) << 16).to_be_bytes());
    tkhd_body[76..80].copy_from_slice(&((height as u32) << 16).to_be_bytes());
    let tkhd = make_fullbox(b"tkhd", 0, 7, &tkhd_body);

    let mut trak_payload = Vec::new();
    trak_payload.extend_from_slice(&tkhd);
    trak_payload.extend_from_slice(&mdia);
    let trak = make_box(b"trak", &trak_payload);

    let mut mvhd_body = vec![0u8; 96];
    mvhd_body[8..12].copy_from_slice(&30000u32.to_be_bytes());
    mvhd_body[12..16].copy_from_slice(&duration.to_be_bytes());
    let mvhd = make_fullbox(b"mvhd", 0, 0, &mvhd_body);

    let mut moov_payload = Vec::new();
    moov_payload.extend_from_slice(&mvhd);
    moov_payload.extend_from_slice(&trak);
    let moov = make_box(b"moov", &moov_payload);

    let mut file = Vec::with_capacity(ftyp.len() + mdat.len() + moov.len());
    file.extend_from_slice(&ftyp);
    file.extend_from_slice(&mdat);
    file.extend_from_slice(&moov);

    let path = env::temp_dir().join(format!("eh-native-prores-bench-{}.mov", std::process::id()));
    std::fs::write(&path, &file).expect("write synthetic prores mov");
    println!(
        "generated_synthetic_prores={} size_bytes={} frames={count}",
        path.display(),
        file.len()
    );
    path
}

fn write_embedded_mf_sample() -> String {
    const SAMPLE: &[u8] = &[
        0, 0, 0, 32, 102, 116, 121, 112, 105, 115, 111, 109, 0, 0, 2, 0,
        105, 115, 111, 109, 105, 115, 111, 50, 97, 118, 99, 49, 109, 112, 52, 49,
        0, 0, 0, 8, 102, 114, 101, 101, 0, 0, 2, 116, 109, 100, 97, 116,
        0, 0, 0, 2, 9, 16, 0, 0, 0, 23, 103, 66, 192, 11, 149, 160,
        163, 126, 72, 64, 0, 0, 3, 0, 64, 0, 0, 15, 3, 104, 34, 17,
        168, 0, 0, 0, 4, 104, 206, 60, 128, 0, 0, 0, 51, 6, 5, 47,
        2, 248, 97, 80, 252, 112, 65, 114, 183, 50, 72, 243, 167, 42, 61, 52,
        77, 105, 99, 114, 111, 115, 111, 102, 116, 32, 72, 46, 50, 54, 52, 32,
        69, 110, 99, 111, 100, 101, 114, 32, 86, 49, 46, 53, 46, 51, 0, 128,
        0, 0, 0, 235, 6, 5, 231, 203, 178, 19, 146, 152, 115, 67, 218, 168,
        166, 199, 66, 152, 53, 108, 245, 115, 114, 99, 58, 51, 32, 104, 58, 57,
        48, 32, 119, 58, 49, 54, 48, 32, 102, 112, 115, 58, 51, 48, 46, 48,
        48, 48, 32, 112, 102, 58, 54, 54, 32, 108, 118, 108, 58, 50, 32, 98,
        58, 48, 32, 98, 113, 112, 58, 51, 32, 103, 111, 112, 58, 57, 48, 32,
        105, 100, 114, 58, 57, 48, 32, 115, 108, 99, 58, 49, 32, 99, 109, 112,
        58, 48, 32, 114, 99, 58, 49, 32, 113, 112, 58, 50, 54, 32, 114, 97,
        116, 101, 58, 50, 48, 48, 48, 48, 48, 32, 112, 101, 97, 107, 58, 48,
        32, 98, 117, 102, 102, 58, 55, 53, 48, 48, 48, 32, 114, 101, 102, 58,
        49, 32, 115, 114, 99, 104, 58, 51, 50, 32, 97, 115, 114, 99, 104, 58,
        49, 32, 115, 117, 98, 112, 58, 49, 32, 112, 97, 114, 58, 54, 32, 51,
        32, 51, 32, 114, 110, 100, 58, 48, 32, 99, 97, 98, 97, 99, 58, 48,
        32, 108, 112, 58, 50, 32, 99, 116, 110, 116, 58, 48, 32, 97, 117, 100,
        58, 49, 32, 108, 97, 116, 58, 48, 32, 119, 114, 107, 58, 56, 32, 118,
        117, 105, 58, 49, 32, 108, 121, 114, 58, 49, 32, 60, 60, 0, 128, 0,
        0, 0, 51, 101, 136, 128, 75, 201, 138, 223, 125, 247, 223, 125, 247, 223,
        93, 117, 215, 93, 117, 215, 93, 117, 215, 93, 117, 215, 93, 117, 215, 93,
        117, 215, 93, 117, 215, 93, 117, 215, 93, 117, 215, 93, 117, 215, 93, 117,
        215, 93, 117, 215, 93, 120, 0, 0, 0, 2, 9, 48, 0, 0, 0, 6,
        97, 154, 3, 151, 131, 216, 0, 0, 0, 2, 9, 48, 0, 0, 0, 6,
        97, 154, 5, 151, 131, 216, 0, 0, 0, 2, 9, 48, 0, 0, 0, 6,
        97, 154, 7, 151, 131, 216, 0, 0, 0, 2, 9, 48, 0, 0, 0, 6,
        97, 154, 9, 151, 131, 216, 0, 0, 0, 2, 9, 48, 0, 0, 0, 6,
        97, 154, 11, 151, 131, 216, 0, 0, 0, 2, 9, 48, 0, 0, 0, 6,
        97, 154, 13, 151, 131, 216, 0, 0, 0, 2, 9, 48, 0, 0, 0, 6,
        97, 154, 15, 151, 131, 216, 0, 0, 0, 2, 9, 48, 0, 0, 0, 6,
        97, 154, 17, 151, 131, 216, 0, 0, 0, 2, 9, 48, 0, 0, 0, 7,
        97, 154, 19, 133, 120, 61, 128, 0, 0, 0, 2, 9, 48, 0, 0, 0,
        7, 97, 154, 21, 130, 94, 15, 96, 0, 0, 0, 2, 9, 48, 0, 0,
        0, 7, 97, 154, 23, 131, 94, 15, 96, 0, 0, 0, 2, 9, 48, 0,
        0, 0, 7, 97, 154, 25, 129, 23, 131, 216, 0, 0, 0, 2, 9, 48,
        0, 0, 0, 7, 97, 154, 27, 129, 87, 131, 216, 0, 0, 0, 2, 9,
        48, 0, 0, 0, 7, 97, 154, 29, 129, 87, 131, 216, 0, 0, 3, 94,
        109, 111, 111, 118, 0, 0, 0, 108, 109, 118, 104, 100, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 232, 0, 0, 1, 244,
        0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2,
        0, 0, 2, 137, 116, 114, 97, 107, 0, 0, 0, 92, 116, 107, 104, 100,
        0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
        0, 0, 0, 0, 0, 0, 1, 244, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 64, 0, 0, 0, 0, 160, 0, 0,
        0, 90, 0, 0, 0, 0, 0, 36, 101, 100, 116, 115, 0, 0, 0, 28,
        101, 108, 115, 116, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 244,
        0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 2, 1, 109, 100, 105, 97,
        0, 0, 0, 32, 109, 100, 104, 100, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 60, 0, 0, 0, 30, 0, 85, 196, 0, 0,
        0, 0, 0, 45, 104, 100, 108, 114, 0, 0, 0, 0, 0, 0, 0, 0,
        118, 105, 100, 101, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        86, 105, 100, 101, 111, 72, 97, 110, 100, 108, 101, 114, 0, 0, 0, 1,
        172, 109, 105, 110, 102, 0, 0, 0, 20, 118, 109, 104, 100, 0, 0, 0,
        1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 36, 100, 105, 110,
        102, 0, 0, 0, 28, 100, 114, 101, 102, 0, 0, 0, 0, 0, 0, 0,
        1, 0, 0, 0, 12, 117, 114, 108, 32, 0, 0, 0, 1, 0, 0, 1,
        108, 115, 116, 98, 108, 0, 0, 0, 184, 115, 116, 115, 100, 0, 0, 0,
        0, 0, 0, 0, 1, 0, 0, 0, 168, 97, 118, 99, 49, 0, 0, 0,
        0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 160, 0, 90, 0, 72, 0, 0, 0, 72, 0,
        0, 0, 0, 0, 0, 0, 1, 21, 76, 97, 118, 99, 54, 49, 46, 49,
        57, 46, 49, 48, 49, 32, 104, 50, 54, 52, 95, 109, 102, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 24, 255, 255, 0, 0, 0, 46, 97,
        118, 99, 67, 1, 66, 192, 11, 255, 225, 0, 23, 103, 66, 192, 11, 149,
        160, 163, 126, 72, 64, 0, 0, 3, 0, 64, 0, 0, 15, 3, 104, 34,
        17, 168, 1, 0, 4, 104, 206, 60, 128, 0, 0, 0, 16, 112, 97, 115,
        112, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 20, 98, 116, 114,
        116, 0, 0, 0, 0, 0, 3, 13, 64, 0, 0, 38, 192, 0, 0, 0,
        24, 115, 116, 116, 115, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0,
        15, 0, 0, 2, 0, 0, 0, 0, 20, 115, 116, 115, 115, 0, 0, 0,
        0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 28, 115, 116, 115,
        99, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0,
        15, 0, 0, 0, 1, 0, 0, 0, 80, 115, 116, 115, 122, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 15, 0, 0, 1, 134, 0, 0, 0,
        16, 0, 0, 0, 16, 0, 0, 0, 16, 0, 0, 0, 16, 0, 0, 0,
        16, 0, 0, 0, 16, 0, 0, 0, 16, 0, 0, 0, 16, 0, 0, 0,
        17, 0, 0, 0, 17, 0, 0, 0, 17, 0, 0, 0, 17, 0, 0, 0,
        17, 0, 0, 0, 17, 0, 0, 0, 20, 115, 116, 99, 111, 0, 0, 0,
        0, 0, 0, 0, 1, 0, 0, 0, 48, 0, 0, 0, 97, 117, 100, 116,
        97, 0, 0, 0, 89, 109, 101, 116, 97, 0, 0, 0, 0, 0, 0, 0,
        33, 104, 100, 108, 114, 0, 0, 0, 0, 0, 0, 0, 0, 109, 100, 105,
        114, 97, 112, 112, 108, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 44, 105, 108, 115, 116, 0, 0, 0, 36, 169, 116, 111, 111, 0, 0,
        0, 28, 100, 97, 116, 97, 0, 0, 0, 1, 0, 0, 0, 0, 76, 97,
        118, 102, 54, 49, 46, 55, 46, 49, 48, 51,
    ];
    let path = std::env::temp_dir().join("eh-render-bench-mf.mp4");
    std::fs::write(&path, SAMPLE).expect("write embedded mf sample");
    path.to_string_lossy().to_string()
}

