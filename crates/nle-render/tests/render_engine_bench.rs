//! Frame-graph planner, hash/readback helpers (pure), and GPU compositor bench / integration.

use nle_render::{
    aligned_bytes_per_row, frame_state_hash, plan_frame_graph, DirtyRect, FrameGraphDesc,
    GraphStage, GpuRenderEngine, LayerParams, YuvFrame, YuvLayout, YuvMatrix, YuvRange, MASK_CROP,
    MASK_GRADE, MASK_LUT,
};

#[test]
fn plan_frame_graph_four_layers_full_pipeline_order() {
    let graph = plan_frame_graph(FrameGraphDesc {
        layers: 4,
        color_convert: true,
        fx: true,
        readback: true,
    });
    assert_eq!(graph.stage_count(GraphStage::LayerComposite), 1);
    assert_eq!(graph.composite_draws(), 4);
    let order: Vec<_> = graph.passes.iter().map(|p| p.stage).collect();
    assert_eq!(
        order,
        vec![
            GraphStage::Upload,
            GraphStage::ColorConvert,
            GraphStage::LayerComposite,
            GraphStage::FxChain,
            GraphStage::Output,
            GraphStage::Readback,
        ]
    );
}

#[test]
fn frame_state_hash_stable_and_sensitive() {
    let payload = [10u8, 20, 30, 40, 50];
    let h1 = frame_state_hash(&payload);
    let h2 = frame_state_hash(&payload);
    assert_eq!(h1, h2);

    let mut tweaked = payload;
    tweaked[2] = 31;
    let h3 = frame_state_hash(&tweaked);
    assert_ne!(h1, h3);
}

#[test]
fn aligned_bytes_per_row_matches_wgpu_stride() {
    assert_eq!(aligned_bytes_per_row(1366), 5632);
    assert_eq!(aligned_bytes_per_row(1080), 4352);
    assert_eq!(aligned_bytes_per_row(1920), 1920 * 4);
}

fn bench_layers(rotation_rad: f32) -> [LayerParams; 4] {
    let mut layers = [LayerParams::default(); 4];
    for (i, layer) in layers.iter_mut().enumerate() {
        *layer = LayerParams {
            opacity: 0.9,
            blend: i as u32,
            rotation_rad,
            scale_x: 1.0,
            scale_y: 1.0,
            anchor_x: 0.5,
            anchor_y: 0.5,
            exposure: 0.1,
            contrast: 0.05,
            saturation: 1.1,
            temperature: 0.02,
            highlights: 0.05,
            shadows: -0.02,
            lut_intensity: 1.0,
            mask: MASK_GRADE | MASK_LUT,
            ..LayerParams::default()
        };
    }
    layers[1].crop = [0.02, 0.02, 0.02, 0.02];
    layers[1].mask |= MASK_CROP;
    layers
}

fn p99_ms(mut samples_ms: Vec<f32>) -> f32 {
    if samples_ms.is_empty() {
        return 0.0;
    }
    samples_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = samples_ms.len();
    let idx = (0.99_f32 * (n as f32 - 1.0)).round() as usize;
    samples_ms[idx.min(n - 1)]
}

fn pool_hit_rate_delta(before: nle_render::PoolStats, after: nle_render::PoolStats) -> f32 {
    let reused = after.reused_hits.saturating_sub(before.reused_hits);
    let fresh = after.fresh_allocs.saturating_sub(before.fresh_allocs);
    let total = reused + fresh;
    if total == 0 {
        1.0
    } else {
        reused as f32 / total as f32
    }
}

struct SizeBenchResult {
    avg_ms: f32,
    p99_ms: f32,
    hit_rate: f32,
}

fn bench_resolution(
    engine: &mut GpuRenderEngine,
    width: u32,
    height: u32,
    software: bool,
    expected_pipeline_builds: u64,
) -> SizeBenchResult {
    let pool_before = engine.pool_stats();
    let mut warmup_layers = bench_layers(-1.0);
    let warmup_stats = engine
        .render_layers(width, height, &warmup_layers, true)
        .expect("warmup render");
    assert!(!warmup_stats.skipped);
    assert!(
        warmup_stats.passes == 7 || warmup_stats.passes == 8,
        "unexpected pass count {}",
        warmup_stats.passes
    );
    assert_eq!(warmup_stats.clears, 1);

    let tex_after_warmup = engine.gpu_texture_creates();
    let binds_after_warmup = engine.binding_rebuilds();

    let mut timings = Vec::with_capacity(120);
    for frame in 0..120_u32 {
        warmup_layers = bench_layers(frame as f32 * 0.002);
        let stats = engine
            .render_layers(width, height, &warmup_layers, true)
            .expect("frame render");
        assert!(!stats.skipped);
        timings.push(stats.elapsed_ms);
    }

    assert_eq!(engine.gpu_texture_creates(), tex_after_warmup);
    assert_eq!(engine.binding_rebuilds(), binds_after_warmup);
    assert_eq!(engine.pipeline_builds(), expected_pipeline_builds);

    let pool_after = engine.pool_stats();
    let hit_rate = pool_hit_rate_delta(pool_before, pool_after);
    assert!(
        hit_rate >= 0.98,
        "pool hit rate {hit_rate} < 0.98 (reused delta {}, fresh delta {})",
        pool_after.reused_hits.saturating_sub(pool_before.reused_hits),
        pool_after.fresh_allocs.saturating_sub(pool_before.fresh_allocs)
    );

    let avg_ms = timings.iter().sum::<f32>() / timings.len() as f32;
    let p99_ms = p99_ms(timings);
    let fresh_delta = pool_after
        .fresh_allocs
        .saturating_sub(pool_before.fresh_allocs);
    println!(
        "resolution {width}x{height} avg_ms={avg_ms:.3} p99_ms={p99_ms:.3} hit_rate={hit_rate:.4} fresh_delta={fresh_delta} software={software}",
    );

    SizeBenchResult {
        avg_ms,
        p99_ms,
        hit_rate,
    }
}

const COLOR_BARS: [[f32; 3]; 8] = [
    [1.0, 1.0, 1.0],
    [1.0, 1.0, 0.0],
    [0.0, 1.0, 1.0],
    [0.0, 1.0, 0.0],
    [1.0, 0.0, 1.0],
    [1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.0, 0.0, 0.0],
];

fn yuv_sample(kr: f32, kg: f32, kb: f32, full_range: bool, rgb: [f32; 3]) -> (u8, u8, u8) {
    let [r, g, b] = rgb;
    let y = kr * r + kg * g + kb * b;
    let cb = (b - y) / (2.0 * (1.0 - kb));
    let cr = (r - y) / (2.0 * (1.0 - kr));
    if full_range {
        (
            (y * 255.0).round().clamp(0.0, 255.0) as u8,
            (128.0 + cb * 255.0).round().clamp(0.0, 255.0) as u8,
            (128.0 + cr * 255.0).round().clamp(0.0, 255.0) as u8,
        )
    } else {
        (
            (16.0 + 219.0 * y).round().clamp(0.0, 255.0) as u8,
            (128.0 + 224.0 * cb).round().clamp(0.0, 255.0) as u8,
            (128.0 + 224.0 * cr).round().clamp(0.0, 255.0) as u8,
        )
    }
}

fn encode_yuv_planes(
    kr: f32,
    kg: f32,
    kb: f32,
    full_range: bool,
    layout: YuvLayout,
) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    const W: u32 = 16;
    const H: u32 = 2;
    let mut y_plane = vec![0u8; (W * H) as usize];
    let half_w = (W / 2) as usize;
    let half_h = (H / 2) as usize;
    let mut u_plane = vec![0u8; half_w * half_h];
    let mut v_plane = vec![0u8; half_w * half_h];
    let mut uv_interleaved = vec![0u8; half_w * half_h * 2];

    for block in 0..8 {
        let bx = (block * 2) as u32;
        let (y_u8, u_u8, v_u8) = yuv_sample(kr, kg, kb, full_range, COLOR_BARS[block]);

        for dy in 0..2 {
            for dx in 0..2 {
                let idx = ((bx + dx) + (dy * W)) as usize;
                y_plane[idx] = y_u8;
            }
        }
        u_plane[block] = u_u8;
        v_plane[block] = v_u8;
        uv_interleaved[block * 2] = u_u8;
        uv_interleaved[block * 2 + 1] = v_u8;
    }

    match layout {
        YuvLayout::Nv12 => (y_plane, uv_interleaved, vec![0u8]),
        YuvLayout::Yuv420p => (y_plane, u_plane, v_plane),
    }
}

fn check_yuv_roundtrip(
    engine: &mut GpuRenderEngine,
    matrix: YuvMatrix,
    range: YuvRange,
    layout: YuvLayout,
    kr: f32,
    kg: f32,
    kb: f32,
    full_range: bool,
) -> u8 {
    let (y, c1, c2) = encode_yuv_planes(kr, kg, kb, full_range, layout);
    let c2_ref: &[u8] = match layout {
        YuvLayout::Nv12 => &[0u8],
        YuvLayout::Yuv420p => &c2,
    };
    let rgba = engine
        .convert_yuv(YuvFrame {
            width: 16,
            height: 2,
            matrix,
            range,
            layout,
            y: &y,
            c1: &c1,
            c2: c2_ref,
        })
        .expect("yuv convert");

    let mut max_err = 0u8;
    for (i, expected_rgb) in COLOR_BARS.iter().enumerate() {
        let x = (i * 2) as usize;
        let base = (x + 0) * 4;
        let got = [rgba[base], rgba[base + 1], rgba[base + 2]];
        let want = [
            (expected_rgb[0] * 255.0).round() as u8,
            (expected_rgb[1] * 255.0).round() as u8,
            (expected_rgb[2] * 255.0).round() as u8,
        ];
        for ch in 0..3 {
            let diff = got[ch].abs_diff(want[ch]);
            if diff >= 2 {
                panic!(
                    "YUV {:?}/{:?}/{:?} color {i} ch {ch}: got {:?} want {:?}",
                    matrix, range, layout, got, want
                );
            }
            max_err = max_err.max(diff);
        }
    }
    max_err
}

fn run_yuv_suite(engine: &mut GpuRenderEngine) -> u8 {
    let mut max_err = 0u8;
    max_err = max_err.max(check_yuv_roundtrip(
        engine,
        YuvMatrix::Bt709,
        YuvRange::Limited,
        YuvLayout::Nv12,
        0.2126,
        0.7152,
        0.0722,
        false,
    ));
    max_err = max_err.max(check_yuv_roundtrip(
        engine,
        YuvMatrix::Bt709,
        YuvRange::Limited,
        YuvLayout::Yuv420p,
        0.2126,
        0.7152,
        0.0722,
        false,
    ));
    for (matrix, kr, kg, kb) in [
        (YuvMatrix::Bt601, 0.299_f32, 0.587, 0.114),
        (YuvMatrix::Bt2020, 0.2627, 0.6780, 0.0593),
    ] {
        max_err = max_err.max(check_yuv_roundtrip(
            engine,
            matrix,
            YuvRange::Limited,
            YuvLayout::Nv12,
            kr,
            kg,
            kb,
            false,
        ));
    }
    max_err = max_err.max(check_yuv_roundtrip(
        engine,
        YuvMatrix::Bt709,
        YuvRange::Full,
        YuvLayout::Nv12,
        0.2126,
        0.7152,
        0.0722,
        true,
    ));
    max_err
}

fn dirty_upload_checks(engine: &mut GpuRenderEngine) {
    let w1366 = 1366u32;
    let h768 = 768u32;
    let id = engine.alloc_rgba(w1366, h768).expect("alloc 1366x768");
    let white = vec![255u8; (w1366 * h768 * 4) as usize];
    engine
        .upload_rgba_subrect(
            id,
            DirtyRect {
                x: 0,
                y: 0,
                width: w1366,
                height: h768,
            },
            &white,
        )
        .expect("full white");
    let red_patch = vec![255u8, 0, 0, 255]
        .into_iter()
        .cycle()
        .take((7 * 5 * 4) as usize)
        .collect::<Vec<_>>();
    engine
        .upload_rgba_subrect(
            id,
            DirtyRect {
                x: 10,
                y: 20,
                width: 7,
                height: 5,
            },
            &red_patch,
        )
        .expect("red rect");
    let pixels = engine
        .read_rgba(id, w1366, h768)
        .expect("read 1366x768");
    assert_pixel(&pixels, w1366, 0, 0, [255, 255, 255, 255]);
    assert_pixel(&pixels, w1366, 10, 20, [255, 0, 0, 255]);
    assert_pixel(&pixels, w1366, 9, 20, [255, 255, 255, 255]);
    assert_pixel(&pixels, w1366, 17, 20, [255, 255, 255, 255]);
    assert!(engine.release_texture(id));

    let id2 = engine.alloc_rgba(1080, 1920).expect("alloc 1080x1920");
    let white2 = vec![255u8; (1080 * 1920 * 4) as usize];
    engine
        .upload_rgba_subrect(
            id2,
            DirtyRect {
                x: 0,
                y: 0,
                width: 1080,
                height: 1920,
            },
            &white2,
        )
        .expect("white portrait");
    engine
        .upload_rgba_subrect(
            id2,
            DirtyRect {
                x: 100,
                y: 100,
                width: 1,
                height: 1,
            },
            &[255, 0, 0, 255],
        )
        .expect("single red pixel");
    let px2 = engine.read_rgba(id2, 1080, 1920).expect("read portrait");
    assert_pixel(&px2, 1080, 100, 100, [255, 0, 0, 255]);
    assert!(engine.release_texture(id2));
}

fn assert_pixel(buf: &[u8], stride: u32, x: u32, y: u32, rgba: [u8; 4]) {
    let i = ((y * stride + x) * 4) as usize;
    assert_eq!(&buf[i..i + 4], &rgba);
}

fn histogram_gray_bin(engine: &mut GpuRenderEngine) {
    let id = engine.alloc_rgba(16, 16).expect("hist alloc");
    let gray = [128u8, 128, 128, 255]
        .into_iter()
        .cycle()
        .take(16 * 16 * 4)
        .collect::<Vec<_>>();
    engine
        .upload_rgba_subrect(
            id,
            DirtyRect {
                x: 0,
                y: 0,
                width: 16,
                height: 16,
            },
            &gray,
        )
        .expect("gray upload");
    let bins = engine.histogram(id, 16, 16).expect("histogram");
    let total: u32 = bins.iter().sum();
    assert_eq!(total, 256, "histogram should cover 16x16 pixels");
    assert!(
        bins[128] == 256 || bins[127] == 256,
        "expected bin 127 or 128 to hold 256, got 127={} 128={}",
        bins[127],
        bins[128]
    );
    assert!(engine.release_texture(id));
}

#[test]
fn render_engine_bench() {
    let mut engine = GpuRenderEngine::open(512 * 1024 * 1024).unwrap_or_else(|e| {
        panic!("GpuRenderEngine::open failed: {e}");
    });

    let adapter = engine.adapter_name().to_string();
    let software = engine.is_software();
    println!("adapter_name={adapter} is_software={software}");

    engine.warmup().expect("engine warmup");
    let pipeline_builds_after_warmup = engine.pipeline_builds();
    let layout_creates_after_warmup = engine.layout_creates();
    println!(
        "post_warmup pipeline_builds={pipeline_builds_after_warmup} layout_creates={layout_creates_after_warmup}",
    );

    let r1080 = bench_resolution(
        &mut engine,
        1920,
        1080,
        software,
        pipeline_builds_after_warmup,
    );

    let (r4k_avg, hit4k) = if engine.max_texture_2d() >= 3840 {
        let r4k = bench_resolution(
            &mut engine,
            3840,
            2160,
            software,
            pipeline_builds_after_warmup,
        );
        (r4k.avg_ms, r4k.hit_rate)
    } else {
        println!(
            "max_texture_2d={} < 3840: skipping 4K bench section",
            engine.max_texture_2d()
        );
        (0.0_f32, 0.0_f32)
    };

    let skip_layers = bench_layers(42.0);
    let first = engine
        .render_layers(1920, 1080, &skip_layers, true)
        .expect("skip first");
    assert!(!first.skipped);
    let second = engine
        .render_layers(1920, 1080, &skip_layers, true)
        .expect("skip second");
    assert!(second.skipped);
    let skip_limit = if cfg!(debug_assertions) {
        5.0_f32
    } else {
        0.1_f32
    };
    assert!(
        second.elapsed_ms < skip_limit,
        "static skip elapsed {} >= {}",
        second.elapsed_ms,
        skip_limit
    );

    let yuv_max_err = run_yuv_suite(&mut engine);
    dirty_upload_checks(&mut engine);
    histogram_gray_bin(&mut engine);

    println!(
        "BENCH adapter={adapter} software={software} 1080p_avg={:.3} 1080p_p99={:.3} 4k_avg={:.3} hit1080={:.4} hit4k={:.4} yuv_max_err={yuv_max_err} skip_ms={:.4}",
        r1080.avg_ms,
        r1080.p99_ms,
        r4k_avg,
        r1080.hit_rate,
        hit4k,
        second.elapsed_ms,
    );
}