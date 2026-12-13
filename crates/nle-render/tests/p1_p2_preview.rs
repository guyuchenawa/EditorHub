//! P1 readback reuse / preview scale / VRAM budget and P2 occlusion, FX, scale kernel.

use nle_core::Transform2D;
use nle_render::{
    first_visible_layer, layer_params_from_node, vram_budget_for, DirtyRect, EvaluatedTransform,
    GpuRenderEngine, LayerParams, PostFx, RenderGraphPlan, RenderLayerSource, RenderNode,
    RenderScale, ScaleFilter, ToneMapMode, YuvMatrix, YuvRange, DEFAULT_VRAM_BUDGET, FX_PRESENT_WGSL,
    FX_SCALE_WGSL,
};
use uuid::Uuid;

#[test]
fn preview_budget_occlusion_and_shader_wiring() {
    assert_eq!(DEFAULT_VRAM_BUDGET, 512 * 1024 * 1024);
    assert_eq!(vram_budget_for(3840, 2160), 1024 * 1024 * 1024);
    assert_eq!(vram_budget_for(1920, 1080), 512 * 1024 * 1024);
    assert_eq!(RenderScale::Half.output_size(3840, 2160), (1920, 1080));
    assert_eq!(RenderScale::Quarter.output_size(3840, 2160), (960, 540));
    assert_eq!(RenderScale::Half.output_size(1, 1), (1, 1));

    let mut layers = [LayerParams::default(); 4];
    for layer in &mut layers {
        layer.opacity = 0.25;
    }
    layers[2].opacity = 1.0;
    assert_eq!(first_visible_layer(&layers), 2);
    layers[2].rotation_rad = 0.4;
    assert_eq!(first_visible_layer(&layers), 0);

    assert!(FX_SCALE_WGSL.contains("bicubic") || FX_SCALE_WGSL.contains("Catmull"));
    assert!(FX_SCALE_WGSL.contains("fs_horizontal"));
    assert!(FX_SCALE_WGSL.contains("fs_vertical"));
    assert!(FX_SCALE_WGSL.contains("lanczos3"));
    assert!(FX_PRESENT_WGSL.contains("linear_to_srgb_channel"));
    assert!(FX_PRESENT_WGSL.contains("aces_tonemap"));

    let mut transform = Transform2D::default();
    transform.opacity = 0.5;
    transform.crop_left = 0.1;
    let node = RenderNode {
        id: 1,
        clip_id: Uuid::nil(),
        track_index: 0,
        source: RenderLayerSource::PlaceholderOverlay {
            progress: 1.0,
            status_message: String::new(),
            failed: false,
        },
        evaluated_opacity: 0.5,
        evaluated_transform: EvaluatedTransform::evaluate(&transform, 0),
        transform,
        inputs: Vec::new(),
    };
    let params = layer_params_from_node(&node);
    assert!((params.opacity - 0.5).abs() < 1e-6);
    assert!(params.mask & 1 != 0);
}

#[test]
fn half_scale_fx_and_readback_reuse_the_same_buffer() {
    let mut engine = GpuRenderEngine::open(256 * 1024 * 1024).expect("open");
    engine.set_render_scale(RenderScale::Half);
    engine.set_scale_filter(ScaleFilter::Lanczos);
    engine.set_post_fx(PostFx {
        chroma_key: true,
        vignette: true,
        chromatic: true,
        grain: true,
        transition: Some(0),
        transition_progress: 0.4,
    });
    let stats = engine
        .render_layers(640, 360, &[LayerParams::default(); 4], true)
        .expect("half-res preview");
    assert!(!stats.skipped);
    assert_eq!(engine.output_size(640, 360), (320, 180));

    engine.set_render_scale(RenderScale::Full);
    engine.set_scale_filter(ScaleFilter::Bicubic);
    let width = 64u32;
    let height = 36u32;
    let bytes = (width * height * 4) as usize;
    let pixels = vec![180u8; bytes];
    let rect = DirtyRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let bottom = engine.alloc_rgba(width, height).expect("bottom");
    let top = engine.alloc_rgba(width, height).expect("top");
    engine
        .upload_rgba_subrect(bottom, rect, &pixels)
        .expect("upload bottom");
    engine
        .upload_rgba_subrect(top, rect, &pixels)
        .expect("upload top");

    let mut covered = Transform2D::default();
    covered.opacity = 1.0;
    let mut partial = Transform2D::default();
    partial.opacity = 0.2;
    let plan = RenderGraphPlan {
        pts: 0,
        width,
        height,
        layers: vec![layer_node(&partial, 0), layer_node(&covered, 1)],
        active_subtitle: None,
    };
    let output = engine
        .render_plan(&plan, &[bottom, top], true)
        .expect("render plan");
    let (out_w, out_h) = engine.output_size(width, height);
    let mut buf = Vec::new();
    engine
        .read_rgba_into(output, out_w, out_h, &mut buf)
        .expect("read into");
    assert_eq!(buf.len(), (out_w * out_h * 4) as usize);
    let ptr = buf.as_ptr();
    let cap = buf.capacity();
    engine
        .read_rgba_into(output, out_w, out_h, &mut buf)
        .expect("reuse readback");
    assert_eq!(buf.as_ptr(), ptr);
    assert_eq!(buf.capacity(), cap);

    engine.stage_readback(output, out_w, out_h).expect("stage 0");
    engine.stage_readback(output, out_w, out_h).expect("stage 1");
    let mut delayed = Vec::new();
    assert!(engine
        .take_delayed_readback(&mut delayed)
        .expect("early take")
        .is_none());
    engine.stage_readback(output, out_w, out_h).expect("stage 2");
    assert!(engine
        .take_delayed_readback(&mut delayed)
        .expect("delayed take")
        .is_some());
    assert_eq!(delayed.len(), (out_w * out_h * 4) as usize);
}

fn layer_node(transform: &Transform2D, id: usize) -> RenderNode {
    RenderNode {
        id,
        clip_id: Uuid::nil(),
        track_index: id,
        source: RenderLayerSource::PlaceholderOverlay {
            progress: 1.0,
            status_message: String::new(),
            failed: false,
        },
        evaluated_opacity: transform.opacity,
        evaluated_transform: EvaluatedTransform::evaluate(transform, 0),
        transform: transform.clone(),
        inputs: Vec::new(),
    }
}

#[test]
fn four_layer_linear_gray_is_not_crushed_by_repeated_eotf() {
    let mut engine = GpuRenderEngine::open(256 * 1024 * 1024).expect("open");
    engine.set_tone_map(ToneMapMode::None);
    engine.set_render_scale(RenderScale::Full);
    let width = 32u32;
    let height = 32u32;
    let gray = 128u8;
    let mut opaque = vec![gray; (width * height * 4) as usize];
    for pixel in opaque.chunks_exact_mut(4) {
        pixel[3] = 255;
    }
    let tex = engine.alloc_rgba(width, height).expect("gray");
    engine
        .upload_rgba_subrect(
            tex,
            DirtyRect {
                x: 0,
                y: 0,
                width,
                height,
            },
            &opaque,
        )
        .expect("upload");
    let layer = LayerParams {
        opacity: 0.5,
        ..LayerParams::default()
    };
    let output = engine
        .render_external_layers(width, height, &[tex, tex, tex, tex], &[layer; 4], false)
        .expect("composite");
    let read = engine.read_rgba(output, width, height).expect("read");
    let center = ((height / 2) * width + width / 2) as usize * 4;
    let got = read[center];
    let expected = if engine.uses_linear_target() {
        let mut rgb = 0.0f32;
        let sample = srgb_to_linear(gray as f32 / 255.0);
        for _ in 0..4 {
            rgb = rgb * 0.5 + sample * 0.5;
        }
        (linear_to_srgb(rgb) * 255.0).round() as u8
    } else {
        let mut value = 0.0f32;
        for _ in 0..4 {
            value = value * 0.5 + (gray as f32) * 0.5;
        }
        value.round() as u8
    };
    assert!(
        (got as i16 - expected as i16).abs() <= 4,
        "center {got} expected {expected} linear={}",
        engine.uses_linear_target()
    );
}

#[test]
fn lanczos_upsample_reuses_the_separable_target() {
    let mut engine = GpuRenderEngine::open(256 * 1024 * 1024).expect("open");
    engine.set_scale_filter(ScaleFilter::Lanczos);
    let width = 32u32;
    let height = 32u32;
    let pixels = vec![200u8; (width * height * 4) as usize];
    let tex = engine.alloc_rgba(width, height).expect("tex");
    engine
        .upload_rgba_subrect(
            tex,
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
        opacity: 0.9,
        pos_x: 0.02,
        ..LayerParams::default()
    };
    let _ = engine
        .render_external_layers(width, height, &[tex], &[layer], true)
        .expect("first lanczos");
    let creates = engine.gpu_texture_creates();
    let evictions = engine.pool_stats().evictions;
    let _ = engine
        .render_external_layers(width, height, &[tex], &[layer], true)
        .expect("second lanczos");
    assert_eq!(engine.pool_stats().evictions, evictions);
    assert_eq!(engine.gpu_texture_creates(), creates);
}

#[test]
fn p010_upload_reads_neutral_gray_or_reports_missing_feature() {
    let mut engine = GpuRenderEngine::open(128 * 1024 * 1024).expect("open");
    let width = 8u32;
    let height = 8u32;
    let code = 512u16 << 6;
    let mut y = vec![0u8; (width * height * 2) as usize];
    for pixel in y.chunks_exact_mut(2) {
        pixel.copy_from_slice(&code.to_le_bytes());
    }
    let mut uv = vec![0u8; ((width / 2) * (height / 2) * 4) as usize];
    for pixel in uv.chunks_exact_mut(4) {
        pixel[0..2].copy_from_slice(&code.to_le_bytes());
        pixel[2..4].copy_from_slice(&code.to_le_bytes());
    }
    if !engine.p010_supported() {
        let err = engine
            .upload_p010_frame(0, width, height, YuvMatrix::Bt709, YuvRange::Full, &y, &uv)
            .expect_err("unsupported p010");
        assert!(err.to_string().contains("P010"));
        return;
    }
    let id = engine
        .upload_p010_frame(0, width, height, YuvMatrix::Bt709, YuvRange::Full, &y, &uv)
        .expect("p010");
    let pixels = engine.read_rgba(id, width, height).expect("read p010");
    assert_eq!(pixels.len(), (width * height * 4) as usize);
    let mid = pixels[0];
    assert!(
        (mid as i16 - 128).abs() <= 8,
        "p010 neutral gray byte {mid}"
    );
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}
