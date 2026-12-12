// NV12 and YUV420P to linear RGB. matrix: 0=BT.601, 1=BT.709, 2=BT.2020. limited: 0=full, 1=limited.
struct YuvUniform {
    flags: vec4<u32>,
};

@group(0) @binding(0) var y_tex: texture_2d<f32>;
@group(0) @binding(1) var c1_tex: texture_2d<f32>;
@group(0) @binding(2) var c2_tex: texture_2d<f32>;
@group(0) @binding(3) var<uniform> u: YuvUniform;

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

fn convert(y8: f32, u8: f32, v8: f32) -> vec3<f32> {
    var kr = 0.2126;
    var kg = 0.7152;
    var kb = 0.0722;
    let matrix_id = u.flags.x;
    if (matrix_id == 0u) {
        kr = 0.299;
        kg = 0.587;
        kb = 0.114;
    } else if (matrix_id == 2u) {
        kr = 0.2627;
        kg = 0.6780;
        kb = 0.0593;
    }
    var y: f32;
    var cb: f32;
    var cr: f32;
    if (u.flags.y != 0u) {
        y = (y8 - 16.0) / 219.0;
        cb = (u8 - 128.0) / 224.0;
        cr = (v8 - 128.0) / 224.0;
    } else {
        y = y8 / 255.0;
        cb = (u8 - 128.0) / 255.0;
        cr = (v8 - 128.0) / 255.0;
    }
    let r = y + cr * (2.0 * (1.0 - kr));
    let b = y + cb * (2.0 * (1.0 - kb));
    let g = (y - kr * r - kb * b) / kg;
    return clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_nv12(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    let keep = textureLoad(c2_tex, vec2<i32>(0), 0).r * 0.0;
    let y8 = round(textureLoad(y_tex, p, 0).r * 255.0 + keep);
    let uv = textureLoad(c1_tex, p / 2, 0).rg;
    let u8 = round(uv.r * 255.0);
    let v8 = round(uv.g * 255.0);
    return vec4<f32>(convert(y8, u8, v8), 1.0);
}

@fragment
fn fs_yuv420(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    let y8 = round(textureLoad(y_tex, p, 0).r * 255.0);
    let half = p / 2;
    let u8 = round(textureLoad(c1_tex, half, 0).r * 255.0);
    let v8 = round(textureLoad(c2_tex, half, 0).r * 255.0);
    return vec4<f32>(convert(y8, u8, v8), 1.0);
}
