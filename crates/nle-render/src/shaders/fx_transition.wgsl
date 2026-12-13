// params.x kind: 0 cross dissolve, 1 wipe left, 2 wipe right. params.y progress.
struct FxUniform {
    params: vec4<f32>,
    extra: vec4<f32>,
};

@group(0) @binding(0) var from_tex: texture_2d<f32>;
@group(0) @binding(1) var to_tex: texture_2d<f32>;
@group(0) @binding(2) var lin_sampler: sampler;
@group(0) @binding(3) var<uniform> u: FxUniform;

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
    let from_c = textureSample(from_tex, lin_sampler, in.uv);
    let to_c = textureSample(to_tex, lin_sampler, in.uv);
    let p = clamp(u.params.y, 0.0, 1.0);
    let kind = u32(u.params.x + 0.5);
    var mask = p;
    if (kind == 1u) {
        mask = step(1.0 - p, in.uv.x);
    } else if (kind == 2u) {
        mask = step(in.uv.x, p);
    }
    return mix(from_c, to_c, mask);
}
