//! EH-RENDER-BENCH-P25 regressions. Synthetic frames only; the 4K media matrix lives in the audit.

use nle_render::{
    DirtyRect, GpuRenderEngine, LayerParams, ScaleFilter, ToneMapMode, vram_budget_for,
};

#[test]
fn flush_delayed_readback_returns_every_staged_frame() {
    let mut engine = GpuRenderEngine::open(64 * 1024 * 1024).expect("open");
    let width = 16u32;
    let height = 8u32;
    let frame_count = 5usize;
    let mut textures = Vec::with_capacity(frame_count);
    let mut patterns = Vec::with_capacity(frame_count);
    for index in 0..frame_count {
        let level = 30 + (index as u8) * 40;
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        for pixel in pixels.chunks_exact_mut(4) {
            pixel[0] = level;
            pixel[1] = 255 - level;
            pixel[2] = 80 + index as u8;
            pixel[3] = 255;
        }
        let id = engine.alloc_rgba(width, height).expect("alloc");
        engine
            .upload_rgba_subrect(
                id,
                DirtyRect {
                    x: 0,
                    y: 0,
                    width,
                    height,
                },
                &pixels,
            )
            .expect("upload");
        textures.push(id);
        patterns.push(pixels);
    }

    let mut drained = Vec::new();
    for id in &textures {
        engine.stage_readback(*id, width, height).expect("stage");
        let mut ready = Vec::new();
        if engine
            .take_delayed_readback(&mut ready)
            .expect("take")
            .is_some()
        {
            drained.push(ready);
        }
    }
    let mut tail = Vec::new();
    while engine
        .flush_delayed_readback(&mut tail)
        .expect("flush")
        .is_some()
    {
        drained.push(std::mem::take(&mut tail));
    }

    assert_eq!(drained.len(), frame_count, "staged frames must all come back");
    for (index, frame) in drained.iter().enumerate() {
        assert_eq!(
            frame, &patterns[index],
            "frame {index} pixels differ from the staged texture"
        );
    }
}

#[test]
fn tone_map_sdr_stays_neutral_and_monotonic() {
    let mut engine = GpuRenderEngine::open(128 * 1024 * 1024).expect("open");
    engine.set_render_scale(nle_render::RenderScale::Full);
    let width = 16u32;
    let height = 16u32;
    let levels = [40u8, 140u8, 250u8];
    let mut textures = Vec::new();
    for level in levels {
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        for pixel in pixels.chunks_exact_mut(4) {
            pixel[0] = level;
            pixel[1] = level;
            pixel[2] = level;
            pixel[3] = 255;
        }
        let id = engine.alloc_rgba(width, height).expect("alloc");
        engine
            .upload_rgba_subrect(
                id,
                DirtyRect {
                    x: 0,
                    y: 0,
                    width,
                    height,
                },
                &pixels,
            )
            .expect("upload");
        textures.push(id);
    }

    let modes = [ToneMapMode::None, ToneMapMode::Aces, ToneMapMode::Reinhard];
    let mut luma = [[0u8; 3]; 3];
    for (mode_index, mode) in modes.iter().enumerate() {
        engine.set_tone_map(*mode);
        for (level_index, id) in textures.iter().enumerate() {
            let output = engine
                .render_external_layers(width, height, &[*id], &[LayerParams::default()], false)
                .expect("composite");
            let pixels = engine.read_rgba(output, width, height).expect("read");
            let center = ((height / 2) * width + (width / 2)) as usize * 4;
            luma[mode_index][level_index] = pixels[center];
            if *mode == ToneMapMode::None {
                assert!(
                    (pixels[center] as i16 - pixels[center + 1] as i16).abs() <= 3
                        && (pixels[center + 1] as i16 - pixels[center + 2] as i16).abs() <= 3,
                    "None gray cast at level {}: {:?}",
                    levels[level_index],
                    &pixels[center..center + 4]
                );
            }
        }
        assert!(
            luma[mode_index][0] < luma[mode_index][1] && luma[mode_index][1] < luma[mode_index][2],
            "{mode:?} is not monotonic: {:?}",
            luma[mode_index]
        );
    }

    if engine.uses_linear_target() {
        assert!(
            (luma[0][1] as i16 - levels[1] as i16).abs() <= 8,
            "None mid gray {} drifted from {}",
            luma[0][1],
            levels[1]
        );
        assert!(
            luma[1][2] + 4 < luma[0][2],
            "ACES highlight {} should sit below None {}",
            luma[1][2],
            luma[0][2]
        );
        assert!(
            luma[2][2] + 4 < luma[0][2],
            "Reinhard highlight {} should sit below None {}",
            luma[2][2],
            luma[0][2]
        );
    } else {
        assert_eq!(luma[0], luma[1]);
        assert_eq!(luma[1], luma[2]);
    }
}

#[test]
fn separable_bicubic_and_lanczos_4k_stay_resident() {
    let budget = vram_budget_for(3840, 2160);
    let mut engine = GpuRenderEngine::open(budget).expect("open 4K budget");
    assert!(
        engine.max_texture_2d() >= 3840,
        "adapter max texture {} is below 4K",
        engine.max_texture_2d()
    );
    engine.warmup().expect("pipelines");
    let width = 64u32;
    let height = 64u32;
    let pixels = vec![180u8; (width * height * 4) as usize];
    let source = engine.alloc_rgba(width, height).expect("source");
    engine
        .upload_rgba_subrect(
            source,
            DirtyRect {
                x: 0,
                y: 0,
                width,
                height,
            },
            &pixels,
        )
        .expect("upload");
    let layer = LayerParams {
        opacity: 0.85,
        pos_x: 0.02,
        ..LayerParams::default()
    };

    for filter in [ScaleFilter::Bicubic, ScaleFilter::Lanczos] {
        engine.set_scale_filter(filter);
        let _ = engine
            .render_external_layers(3840, 2160, &[source], &[layer], true)
            .expect("warmup filter");
        let creates = engine.gpu_texture_creates();
        let evictions = engine.pool_stats().evictions;
        assert_eq!(evictions, 0, "{filter:?} warmup evicted");
        for _ in 0..4 {
            let _ = engine
                .render_external_layers(3840, 2160, &[source], &[layer], true)
                .expect("steady filter");
        }
        assert_eq!(
            engine.pool_stats().evictions, 0,
            "{filter:?} steady state evicted"
        );
        assert_eq!(
            engine.gpu_texture_creates(),
            creates,
            "{filter:?} allocated after warmup"
        );
    }
}
