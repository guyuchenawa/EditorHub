//! 4K pool budget and steady-state churn. Synthetic layers only; no media decode.

use nle_render::{GpuRenderEngine, LayerParams, MASK_GRADE, MASK_LUT};

const BUDGET: usize = 512 * 1024 * 1024;

fn graded_layers(rotation_rad: f32) -> [LayerParams; 4] {
    let mut layers = [LayerParams::default(); 4];
    for (index, layer) in layers.iter_mut().enumerate() {
        *layer = LayerParams {
            opacity: 0.9,
            blend: index as u32,
            rotation_rad,
            scale_x: 1.0,
            scale_y: 1.0,
            anchor_x: 0.5,
            anchor_y: 0.5,
            exposure: 0.08,
            contrast: 0.05,
            saturation: 1.1,
            temperature: 0.02,
            lut_intensity: 1.0,
            mask: MASK_GRADE | MASK_LUT,
            ..LayerParams::default()
        };
    }
    layers
}

#[test]
fn four_k_budget_holds_and_steady_state_does_not_churn() {
    let mut engine = GpuRenderEngine::open(BUDGET).expect("open 512 MiB pool");
    assert!(
        engine.max_texture_2d() >= 3840,
        "adapter max texture {} is below 4K",
        engine.max_texture_2d()
    );
    engine.warmup().expect("pipelines");

    let warmup = engine
        .render_layers(3840, 2160, &graded_layers(-1.0), true)
        .expect("4K warmup");
    assert!(!warmup.skipped);

    let after_warmup = engine.pool_stats();
    assert!(
        after_warmup.budget_bytes >= BUDGET,
        "budget {} < {BUDGET}",
        after_warmup.budget_bytes
    );
    assert!(after_warmup.allocated_bytes <= after_warmup.budget_bytes);
    assert_eq!(
        after_warmup.evictions, 0,
        "warmup evicted {}",
        after_warmup.evictions
    );
    let creates = engine.gpu_texture_creates();
    let rebuilds = engine.binding_rebuilds();
    assert!(creates > 0, "warmup should allocate the 4K targets");

    for frame in 0..16u32 {
        let stats = engine
            .render_layers(3840, 2160, &graded_layers(frame as f32 * 0.01), true)
            .expect("steady frame");
        assert!(!stats.skipped);
    }

    let steady = engine.pool_stats();
    assert_eq!(steady.evictions, 0, "steady state evicted");
    assert_eq!(
        engine.gpu_texture_creates(),
        creates,
        "texture creates grew after warmup"
    );
    assert_eq!(
        engine.binding_rebuilds(),
        rebuilds,
        "bindings rebuilt after warmup"
    );
    assert!(steady.allocated_bytes <= steady.budget_bytes);
    assert!(steady.active_vram_mb() > 0.0);
}
