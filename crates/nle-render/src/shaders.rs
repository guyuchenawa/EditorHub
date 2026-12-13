//! Embedded WGSL shaders for Phase 1 & Phase 2 GPU compositing, blend modes,
//! transitions, and 3-way color wheels.

/// Embedded WGSL shader for GPU 2D transform, opacity, and alpha compositing.
pub const COMPOSITE_WGSL: &str = r#"
struct CompositeUniforms {
    pos_offset: vec2<f32>,
    scale: vec2<f32>,
    rotation_rad: f32,
    opacity: f32,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;
@group(0) @binding(2) var<uniform> u: CompositeUniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0, -1.0), vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0,  1.0), vec2<f32>(-1.0,  1.0),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 0.0),
    );
    let c = cos(u.rotation_rad);
    let s = sin(u.rotation_rad);
    let scaled = corners[idx] * u.scale;
    let rotated = vec2<f32>(scaled.x * c - scaled.y * s, scaled.x * s + scaled.y * c);
    var out: VsOut;
    out.pos = vec4<f32>(rotated + u.pos_offset, 0.0, 1.0);
    out.uv = uvs[idx];
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let texel = textureSample(src_tex, src_sampler, in.uv);
    return vec4<f32>(texel.rgb, texel.a * clamp(u.opacity, 0.0, 1.0));
}
"#;

/// Embedded WGSL shader supporting `blend_mode: u32` (`0=Normal, 1=Multiply, 2=Screen, 3=Overlay, 4=Add`)
/// blending `base_tex` and `layer_tex` with opacity.
pub const BLEND_MODES_WGSL: &str = r#"
struct BlendUniforms {
    blend_mode: u32,
    opacity: f32,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var base_tex: texture_2d<f32>;
@group(0) @binding(1) var layer_tex: texture_2d<f32>;
@group(0) @binding(2) var tex_sampler: sampler;
@group(0) @binding(3) var<uniform> u: BlendUniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0, -1.0), vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0,  1.0), vec2<f32>(-1.0,  1.0),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 0.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(corners[idx], 0.0, 1.0);
    out.uv = uvs[idx];
    return out;
}

fn overlay_channel(b: f32, l: f32) -> f32 {
    if (b < 0.5) {
        return 2.0 * b * l;
    }
    return 1.0 - 2.0 * (1.0 - b) * (1.0 - l);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let base = textureSample(base_tex, tex_sampler, in.uv);
    let layer = textureSample(layer_tex, tex_sampler, in.uv);
    let alpha = clamp(layer.a * clamp(u.opacity, 0.0, 1.0), 0.0, 1.0);

    var blended = layer.rgb;
    switch (u.blend_mode) {
        case 1u: {
            // Multiply
            blended = base.rgb * layer.rgb;
        }
        case 2u: {
            // Screen
            blended = vec3<f32>(1.0) - (vec3<f32>(1.0) - base.rgb) * (vec3<f32>(1.0) - layer.rgb);
        }
        case 3u: {
            // Overlay
            blended = vec3<f32>(
                overlay_channel(base.r, layer.r),
                overlay_channel(base.g, layer.g),
                overlay_channel(base.b, layer.b),
            );
        }
        case 4u: {
            // Add
            blended = min(base.rgb + layer.rgb, vec3<f32>(1.0));
        }
        default: {
            // 0 = Normal
            blended = layer.rgb;
        }
    }

    let out_rgb = mix(base.rgb, blended, alpha);
    let out_a = clamp(base.a + alpha * (1.0 - base.a), 0.0, 1.0);
    return vec4<f32>(out_rgb, out_a);
}
"#;

/// Embedded WGSL shader supporting `transition_kind: u32`
/// (`0=CrossDissolve, 1=WipeLeft, 2=WipeRight, 3=SlideLeft`) with `progress: f32` in `[0.0, 1.0]`.
pub const TRANSITIONS_WGSL: &str = r#"
struct TransitionUniforms {
    transition_kind: u32,
    progress: f32,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var from_tex: texture_2d<f32>;
@group(0) @binding(1) var to_tex: texture_2d<f32>;
@group(0) @binding(2) var tex_sampler: sampler;
@group(0) @binding(3) var<uniform> u: TransitionUniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0, -1.0), vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0,  1.0), vec2<f32>(-1.0,  1.0),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 0.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(corners[idx], 0.0, 1.0);
    out.uv = uvs[idx];
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = clamp(u.progress, 0.0, 1.0);
    let is_slide = (u.transition_kind == 3u);
    let from_uv = select(in.uv, clamp(vec2<f32>(in.uv.x + p, in.uv.y), vec2<f32>(0.0), vec2<f32>(1.0)), is_slide);
    let to_uv = select(in.uv, clamp(vec2<f32>(in.uv.x - (1.0 - p), in.uv.y), vec2<f32>(0.0), vec2<f32>(1.0)), is_slide);

    let from_col = textureSample(from_tex, tex_sampler, from_uv);
    let to_col = textureSample(to_tex, tex_sampler, to_uv);

    switch (u.transition_kind) {
        case 1u: {
            // WipeLeft: incoming reveals from right edge moving left
            let mask = step(1.0 - p, in.uv.x);
            return mix(from_col, to_col, mask);
        }
        case 2u: {
            // WipeRight: incoming reveals from left edge moving right
            let mask = step(in.uv.x, p);
            return mix(from_col, to_col, mask);
        }
        case 3u: {
            // SlideLeft: outgoing slides left, incoming slides in from right
            let mask = step(1.0 - p, in.uv.x);
            return mix(from_col, to_col, mask);
        }
        default: {
            // 0 = CrossDissolve
            return mix(from_col, to_col, p);
        }
    }
}
"#;

/// Embedded WGSL shader applying 3-way Lift/Gamma/Gain color wheels, saturation, and temperature shift.
pub const COLOR_WHEELS_WGSL: &str = r#"
struct ColorWheelUniforms {
    lift: vec3<f32>,
    saturation: f32,
    gamma: vec3<f32>,
    temperature: f32,
    gain: vec3<f32>,
    _pad: f32,
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;
@group(0) @binding(2) var<uniform> u: ColorWheelUniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0, -1.0), vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0,  1.0), vec2<f32>(-1.0,  1.0),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 0.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(corners[idx], 0.0, 1.0);
    out.uv = uvs[idx];
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let texel = textureSample(src_tex, src_sampler, in.uv);
    var rgb = max(texel.rgb, vec3<f32>(0.0));

    // White-balance temperature shift (warm = +R / -B, cool = -R / +B)
    rgb = max(rgb + vec3<f32>(u.temperature * 0.1, 0.0, -u.temperature * 0.1), vec3<f32>(0.0));

    // 3-way Lift / Gain / Gamma color wheels
    rgb = rgb * u.gain + u.lift * (vec3<f32>(1.0) - rgb);
    let safe_gamma = max(u.gamma, vec3<f32>(0.001));
    rgb = pow(max(rgb, vec3<f32>(0.0)), vec3<f32>(1.0) / safe_gamma);

    // BT.709 luminance saturation adjustment
    let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    rgb = mix(vec3<f32>(luma), rgb, max(u.saturation, 0.0));

    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), texel.a);
}
"#;

/// Embedded WGSL shader for HSL Secondary color qualification & selective grading.
pub const HSL_SECONDARY_WGSL: &str = r#"
struct HslSecondaryUniforms {
    hue_center_deg: f32,
    hue_width_deg: f32,
    sat_min: f32,
    sat_max: f32,
    lum_min: f32,
    lum_max: f32,
    softness: f32,
    hue_shift_deg: f32,
    sat_scale: f32,
    lum_offset: f32,
    show_mask: u32,
    _pad: u32,
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;
@group(0) @binding(2) var<uniform> u: HslSecondaryUniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0, -1.0), vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0,  1.0), vec2<f32>(-1.0,  1.0),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 0.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(corners[idx], 0.0, 1.0);
    out.uv = uvs[idx];
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let texel = textureSample(src_tex, src_sampler, in.uv);
    let max_c = max(texel.r, max(texel.g, texel.b));
    let min_c = min(texel.r, min(texel.g, texel.b));
    let l = 0.5 * (max_c + min_c);
    let delta = max_c - min_c;
    let s = select(0.0, delta / (1.0 - abs(2.0 * l - 1.0) + 1e-5), delta > 1e-5);
    var h = 0.0;
    if (delta > 1e-5) {
        if (max_c == texel.r) { h = ((texel.g - texel.b) / delta) * 60.0; }
        else if (max_c == texel.g) { h = (((texel.b - texel.r) / delta) + 2.0) * 60.0; }
        else { h = (((texel.r - texel.g) / delta) + 4.0) * 60.0; }
        if (h < 0.0) { h = h + 360.0; }
    }
    var hd = abs(h - u.hue_center_deg);
    if (hd > 180.0) { hd = 360.0 - hd; }
    let soft = max(u.softness, 0.01);
    let hm = clamp(1.0 - max(hd - u.hue_width_deg, 0.0) / (soft * 35.0), 0.0, 1.0);
    let sm = clamp(1.0 - max(u.sat_min - s, max(s - u.sat_max, 0.0)) / soft, 0.0, 1.0);
    let lm = clamp(1.0 - max(u.lum_min - l, max(l - u.lum_max, 0.0)) / soft, 0.0, 1.0);
    let matte = hm * sm * lm;
    if (u.show_mask != 0u) {
        return vec4<f32>(vec3<f32>(matte), texel.a);
    }
    let luma = dot(texel.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let graded = mix(vec3<f32>(luma), texel.rgb, 1.0 + (u.sat_scale - 1.0) * matte) + vec3<f32>(u.lum_offset * matte);
    return vec4<f32>(clamp(graded, vec3<f32>(0.0), vec3<f32>(1.0)), texel.a);
}
"#;

/// Embedded WGSL shader compositing a feathered 8-bit Bezier alpha mask onto a video texture.
pub const BEZIER_MASK_COMPOSITE_WGSL: &str = r#"
@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var mask_tex: texture_2d<f32>;
@group(0) @binding(2) var tex_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0, -1.0), vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>( 1.0,  1.0), vec2<f32>(-1.0,  1.0),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 0.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(corners[idx], 0.0, 1.0);
    out.uv = uvs[idx];
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let col = textureSample(src_tex, tex_sampler, in.uv);
    let m = textureSample(mask_tex, tex_sampler, in.uv).r;
    return vec4<f32>(col.rgb * m, col.a * m);
}
"#;

pub const YUV_TO_RGBA_WGSL: &str = include_str!("shaders/yuv_to_rgba.wgsl");
pub const PRORES_IDCT_WGSL: &str = include_str!("shaders/prores_idct.wgsl");
pub const COMPOSITE_UBER_WGSL: &str = include_str!("shaders/composite_uber.wgsl");
pub const FX_BLUR_WGSL: &str = include_str!("shaders/fx_blur.wgsl");
pub const FX_CHROMA_KEY_WGSL: &str = include_str!("shaders/fx_chroma_key.wgsl");
pub const FX_VIGNETTE_WGSL: &str = include_str!("shaders/fx_vignette.wgsl");
pub const FX_CHROMATIC_WGSL: &str = include_str!("shaders/fx_chromatic.wgsl");
pub const FX_GRAIN_WGSL: &str = include_str!("shaders/fx_grain.wgsl");
pub const FX_TRANSITION_WGSL: &str = include_str!("shaders/fx_transition.wgsl");
pub const FX_HISTOGRAM_WGSL: &str = include_str!("shaders/fx_histogram.wgsl");
pub const FX_PRESENT_WGSL: &str = include_str!("shaders/fx_present.wgsl");
pub const FX_SCALE_WGSL: &str = include_str!("shaders/fx_scale.wgsl");
