// Linear-light composite -> display. Optional tonemap, sRGB OETF, triangular dither.
// params.x ToneMapMode, round to nearest u32: 0 None, 1 ACES, 2 Reinhard.
// params.y dither seed. Mode 0 is clamp 0..1 with no tonemap (Rec.709 SDR).
struct FxUniform {
    params: vec4<f32>,
    extra: vec4<f32>,
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var lin_sampler: sampler;
@group(0) @binding(2) var<uniform> u: FxUniform;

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

fn aces_tonemap(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + vec3<f32>(b))) / (x * (c * x + vec3<f32>(d)) + vec3<f32>(e)), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn reinhard_tonemap(rgb: vec3<f32>) -> vec3<f32> {
    let x = max(rgb, vec3<f32>(0.0));
    return clamp(x / (vec3<f32>(1.0) + x), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn linear_to_srgb_channel(c: f32) -> f32 {
    if (c <= 0.0031308) {
        return c * 12.92;
    }
    return 1.055 * pow(max(c, 0.0), 1.0 / 2.4) - 0.055;
}

fn ign(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let src = textureSample(src_tex, lin_sampler, in.uv);
    let mode = u32(round(u.params.x));
    var mapped = clamp(src.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if (mode == 1u) {
        mapped = aces_tonemap(max(src.rgb, vec3<f32>(0.0)));
    } else if (mode == 2u) {
        mapped = reinhard_tonemap(src.rgb);
    }
    var display = vec3<f32>(
        linear_to_srgb_channel(mapped.r),
        linear_to_srgb_channel(mapped.g),
        linear_to_srgb_channel(mapped.b),
    );
    let px = in.pos.xy + vec2<f32>(0.0, u.params.y);
    let dither = ign(px) + ign(px + vec2<f32>(17.0, 23.0)) - 1.0;
    display = clamp(display + vec3<f32>(dither / 255.0), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(display, src.a);
}
