//! Release A/B bench: real H.264 decode, CPU composite vs GPU uber-shader.
//!
//! `nle-engine-ffi` is a dev-dependency only, so the production `nle-render` graph stays unchanged.

use std::env;
use std::path::PathBuf;
use std::time::Instant;

use nle_core::{ColorGradeParams, TICKS_PER_SECOND};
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
            "--help" => {
                println!(
                    "usage: real_media_bench [--input file.mp4] [--frames 120] [--warmup 10] [--layers 4] [--blur] [--scale full|half|quarter] [--scale-filter bilinear|bicubic|lanczos] [--async-readback] [--out-mp4 out.mp4]"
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
