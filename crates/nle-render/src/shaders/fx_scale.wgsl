// Separable scale.
// fs_main is bilinear (params.x ignored).
// params.x: 1 = Catmull-Rom bicubic (4 taps), 2 = Lanczos-3 (6 taps).
// Any other value is bilinear in fs_horizontal and fs_vertical too.
// params.y: source texel width (1/src_width), used only by the horizontal pass.
// params.z: source texel height (1/src_height), used only by the vertical pass.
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

fn axis_uv(uv: vec2<f32>, sample_pos: f32, horizontal: bool) -> vec2<f32> {
    if (horizontal) {
        return vec2<f32>(sample_pos, uv.y);
    }
    return vec2<f32>(uv.x, sample_pos);
}

fn filter_1d(uv: vec2<f32>, texel: f32, horizontal: bool) -> vec4<f32> {
    let mode = u32(u.params.x + 0.5);
    if (mode != 1u && mode != 2u) {
        return textureSample(src_tex, lin_sampler, uv);
    }

    let safe = max(texel, 1e-6);
    let axis = select(uv.y, uv.x, horizontal);
    let coord = axis / safe - 0.5;
    let base = floor(coord);
    let f = coord - base;
    var sum = vec4<f32>(0.0);
    var weight = 0.0;

    if (mode == 1u) {
        for (var i: i32 = -1; i <= 2; i = i + 1) {
            let w = cubic(f - f32(i));
            let p = axis_uv(uv, (base + f32(i) + 0.5) * safe, horizontal);
            sum = sum + sample_at(p) * w;
            weight = weight + w;
        }
    } else {
        for (var i: i32 = -2; i <= 3; i = i + 1) {
            let w = lanczos3(f - f32(i));
            let p = axis_uv(uv, (base + f32(i) + 0.5) * safe, horizontal);
            sum = sum + sample_at(p) * w;
            weight = weight + w;
        }
    }
    return sum / max(weight, 1e-4);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(src_tex, lin_sampler, in.uv);
}

@fragment
fn fs_horizontal(in: VsOut) -> @location(0) vec4<f32> {
    return filter_1d(in.uv, u.params.y, true);
}

@fragment
fn fs_vertical(in: VsOut) -> @location(0) vec4<f32> {
    return filter_1d(in.uv, u.params.z, false);
}
