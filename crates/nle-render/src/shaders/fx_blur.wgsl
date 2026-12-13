// Separable blur. params.x: 0 copy/downsample, 1 horizontal, 2 vertical.
// params.yz: source texel size. Linear offsets fold two gaussian taps into one fetch.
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

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let mode = u32(u.params.x + 0.5);
    if (mode == 0u) {
        return textureSample(src_tex, lin_sampler, in.uv);
    }
    let texel = u.params.yz;
    let dir = select(vec2<f32>(texel.x, 0.0), vec2<f32>(0.0, texel.y), mode == 2u);
    let w0 = 0.2270270270;
    let w1 = 0.3162162162;
    let w2 = 0.0702702703;
    var c = textureSample(src_tex, lin_sampler, in.uv) * w0;
    c += textureSample(src_tex, lin_sampler, in.uv + dir * 1.3846153846) * w1;
    c += textureSample(src_tex, lin_sampler, in.uv - dir * 1.3846153846) * w1;
    c += textureSample(src_tex, lin_sampler, in.uv + dir * 3.2307692308) * w2;
    c += textureSample(src_tex, lin_sampler, in.uv - dir * 3.2307692308) * w2;
    return c;
}
