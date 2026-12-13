// params.x: 0 bilinear, 1 Catmull-Rom bicubic, 2 Lanczos-3.
// params.yz: source texel size (1/width, 1/height).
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

fn cubic(x: f32) -> f32 {
    let a = abs(x);
    if (a <= 1.0) {
        return (1.5 * a - 2.5) * a * a + 1.0;
    }
    if (a < 2.0) {
        return ((-0.5 * a + 2.5) * a - 4.0) * a + 2.0;
    }
    return 0.0;
}

fn sinc(x: f32) -> f32 {
    if (abs(x) < 1e-6) {
        return 1.0;
    }
    let pi_x = 3.14159265 * x;
    return sin(pi_x) / pi_x;
}

fn lanczos3(x: f32) -> f32 {
    let a = abs(x);
    if (a >= 3.0) {
        return 0.0;
    }
    return sinc(x) * sinc(x / 3.0);
}

fn sample_at(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(src_tex, lin_sampler, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
}

fn bicubic_sample(uv: vec2<f32>) -> vec4<f32> {
    let texel = max(u.params.yz, vec2<f32>(1e-6));
    let coord = uv / texel - vec2<f32>(0.5);
    let base = floor(coord);
    let f = coord - base;
    var sum = vec4<f32>(0.0);
    var weight = 0.0;
    for (var y: i32 = -1; y <= 2; y = y + 1) {
        let wy = cubic(f.y - f32(y));
        for (var x: i32 = -1; x <= 2; x = x + 1) {
            let w = wy * cubic(f.x - f32(x));
            let p = (base + vec2<f32>(f32(x), f32(y)) + vec2<f32>(0.5)) * texel;
            sum = sum + sample_at(p) * w;
            weight = weight + w;
        }
    }
    return sum / max(weight, 1e-4);
}

fn lanczos_sample(uv: vec2<f32>) -> vec4<f32> {
    let texel = max(u.params.yz, vec2<f32>(1e-6));
    let coord = uv / texel - vec2<f32>(0.5);
    let base = floor(coord);
    let f = coord - base;
    var sum = vec4<f32>(0.0);
    var weight = 0.0;
    for (var y: i32 = -2; y <= 3; y = y + 1) {
        let wy = lanczos3(f.y - f32(y));
        for (var x: i32 = -2; x <= 3; x = x + 1) {
            let w = wy * lanczos3(f.x - f32(x));
            let p = (base + vec2<f32>(f32(x), f32(y)) + vec2<f32>(0.5)) * texel;
            sum = sum + sample_at(p) * w;
            weight = weight + w;
        }
    }
    return sum / max(weight, 1e-4);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let mode = u32(u.params.x + 0.5);
    if (mode == 1u) {
        return bicubic_sample(in.uv);
    }
    if (mode == 2u) {
        return lanczos_sample(in.uv);
    }
    return textureSample(src_tex, lin_sampler, in.uv);
}
