// One fragment shader for transform, crop, opacity, blend, primary grade, and a 3D LUT.
// Blend indices match nle_core::BlendMode discriminants.
// mask bits: 1 crop, 2 grade, 4 lut.
struct UberUniform {
    m0: vec4<f32>,
    m1: vec4<f32>,
    crop: vec4<f32>,
    grade0: vec4<f32>,
    grade1: vec4<f32>,
    flags: vec4<u32>,
    anchor: vec4<f32>,
};

@group(0) @binding(0) var base_tex: texture_2d<f32>;
@group(0) @binding(1) var layer_tex: texture_2d<f32>;
@group(0) @binding(2) var lut_tex: texture_3d<f32>;
@group(0) @binding(3) var lin_sampler: sampler;
@group(0) @binding(4) var<uniform> u: UberUniform;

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

fn soft_light_channel(b: f32, s: f32) -> f32 {
    if (s <= 0.5) {
        return b - (1.0 - 2.0 * s) * b * (1.0 - b);
    }
    let d = select(
        sqrt(max(b, 0.0)),
        ((16.0 * b - 12.0) * b + 4.0) * b,
        b <= 0.25,
    );
    return b + (2.0 * s - 1.0) * (d - b);
}

fn apply_grade(rgb_in: vec3<f32>) -> vec3<f32> {
    var rgb = rgb_in;
    if ((u.flags.y & 2u) == 0u) {
        return rgb;
    }
    rgb = rgb * exp2(u.grade0.x);
    rgb = (rgb - vec3<f32>(0.5)) * (1.0 + u.grade0.y) + vec3<f32>(0.5);
    let luma = dot(max(rgb, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
    rgb = mix(vec3<f32>(luma), rgb, max(u.grade0.z, 0.0));
    rgb = rgb + vec3<f32>(u.grade0.w * 0.1, 0.0, -u.grade0.w * 0.1);
    let hi = smoothstep(0.5, 1.0, luma);
    let sh = smoothstep(0.5, 0.0, luma);
    rgb = rgb + vec3<f32>(u.grade1.x * 0.25 * hi + u.grade1.y * 0.25 * sh);
    rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if ((u.flags.y & 4u) != 0u) {
        let size = vec3<f32>(textureDimensions(lut_tex));
        let uvw = (rgb * (size - vec3<f32>(1.0)) + vec3<f32>(0.5)) / size;
        let lut_c = textureSampleLevel(lut_tex, lin_sampler, uvw, 0.0).rgb;
        rgb = mix(rgb, lut_c, clamp(u.grade1.w, 0.0, 1.0));
    }
    return clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn srgb_to_linear_channel(c: f32) -> f32 {
    if (c <= 0.04045) {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

// flags.z == 1: layer sources are display-referred sRGB; convert to linear.
// flags.w (already_linear_base) != 0: base_tex is already linear; skip EOTF.
// The present pass applies the OETF. Pass already_linear only for base_tex.
fn working_rgb(rgb: vec3<f32>, already_linear: bool) -> vec3<f32> {
    if (u.flags.z == 0u || already_linear) {
        return rgb;
    }
    return vec3<f32>(
        srgb_to_linear_channel(rgb.r),
        srgb_to_linear_channel(rgb.g),
        srgb_to_linear_channel(rgb.b),
    );
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let base = textureSample(base_tex, lin_sampler, in.uv);
    let base_rgb = working_rgb(base.rgb, u.flags.w != 0u);
    let anchor = u.anchor.xy;
    let pos = u.m0.xy;
    let scale = max(abs(u.m0.zw), vec2<f32>(1e-4));
    let rot = u.m1.x;
    let p = in.uv - anchor - pos;
    let c = cos(rot);
    let s = sin(rot);
    let rp = vec2<f32>(p.x * c + p.y * s, -p.x * s + p.y * c);
    let src_uv = rp / scale + anchor;

    var inside = src_uv.x >= 0.0 && src_uv.x <= 1.0 && src_uv.y >= 0.0 && src_uv.y <= 1.0;
    if ((u.flags.y & 1u) != 0u) {
        inside = inside
            && src_uv.x >= u.crop.x
            && src_uv.x <= (1.0 - u.crop.y)
            && src_uv.y >= u.crop.z
            && src_uv.y <= (1.0 - u.crop.w);
    }
    let sampled = textureSample(layer_tex, lin_sampler, clamp(src_uv, vec2<f32>(0.0), vec2<f32>(1.0)));
    let layer_a = select(0.0, sampled.a, inside) * clamp(u.grade1.z, 0.0, 1.0);
    let layer_rgb = apply_grade(working_rgb(sampled.rgb, false));

    var blended = layer_rgb;
    switch (u.flags.x) {
        case 1u: { blended = base_rgb * layer_rgb; }
        case 2u: { blended = vec3<f32>(1.0) - (vec3<f32>(1.0) - base_rgb) * (vec3<f32>(1.0) - layer_rgb); }
        case 3u: {
            blended = vec3<f32>(
                overlay_channel(base_rgb.r, layer_rgb.r),
                overlay_channel(base_rgb.g, layer_rgb.g),
                overlay_channel(base_rgb.b, layer_rgb.b),
            );
        }
        case 4u: { blended = min(base_rgb + layer_rgb, vec3<f32>(1.0)); }
        case 5u: {
            blended = vec3<f32>(
                soft_light_channel(base_rgb.r, layer_rgb.r),
                soft_light_channel(base_rgb.g, layer_rgb.g),
                soft_light_channel(base_rgb.b, layer_rgb.b),
            );
        }
        case 6u: {
            blended = vec3<f32>(
                overlay_channel(layer_rgb.r, base_rgb.r),
                overlay_channel(layer_rgb.g, base_rgb.g),
                overlay_channel(layer_rgb.b, base_rgb.b),
            );
        }
        case 7u: { blended = min(base_rgb, layer_rgb); }
        case 8u: { blended = max(base_rgb, layer_rgb); }
        case 9u: { blended = abs(base_rgb - layer_rgb); }
        default: { blended = layer_rgb; }
    }

    let out_rgb = mix(base_rgb, blended, clamp(layer_a, 0.0, 1.0));
    let out_a = clamp(base.a + layer_a * (1.0 - base.a), 0.0, 1.0);
    return vec4<f32>(out_rgb, out_a);
}
