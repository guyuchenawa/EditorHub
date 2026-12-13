// NV12 and YUV420P to linear RGB.
// YuvUniform.flags: [matrix, range, bit_depth, 0]
//   matrix:    0 = BT.601, 1 = BT.709, 2 = BT.2020
//   range:     0 = full,   1 = limited
//   bit_depth: 0 = 8-bit,  1 = 10-bit P010
// 10-bit planes are R16Unorm / Rg16Unorm. P010 stores 10 bits in the high bits of
// uint16, so a unorm16 sample is already ~code/1023. Range expansion stays in float.
// Y is full-res (textureLoad). 4:2:0 chroma is hardware bilinear (textureSample).
struct YuvUniform {
    flags: vec4<u32>,
};

@group(0) @binding(0) var y_tex: texture_2d<f32>;
@group(0) @binding(1) var c1_tex: texture_2d<f32>;
@group(0) @binding(2) var c2_tex: texture_2d<f32>;
@group(0) @binding(3) var lin_sampler: sampler;
@group(0) @binding(4) var<uniform> u: YuvUniform;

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

// Even luma pixel (2i, 2j) samples chroma texel (i, j) at its center (top-left 4:2:0 co-site).
// The other pixels of the 2x2 quad bilinear-blend toward the next chroma sample.
fn chroma_uv(p: vec2<i32>, dims: vec2<u32>) -> vec2<f32> {
    return (vec2<f32>(p) * 0.5 + vec2<f32>(0.5)) / vec2<f32>(dims);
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

// Normalized 0..1 samples. Limited: Y black 64 / span 876, chroma neutral 512 / span 896.
fn convert10(y_n: f32, u_n: f32, v_n: f32) -> vec3<f32> {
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
        y = (y_n * 1023.0 - 64.0) / 876.0;
        cb = (u_n * 1023.0 - 512.0) / 896.0;
        cr = (v_n * 1023.0 - 512.0) / 896.0;
    } else {
        y = y_n;
        cb = (u_n * 1023.0 - 512.0) / 1023.0;
        cr = (v_n * 1023.0 - 512.0) / 1023.0;
    }
    let r = y + cr * (2.0 * (1.0 - kr));
    let b = y + cb * (2.0 * (1.0 - kb));
    let g = (y - kr * r - kb * b) / kg;
    return clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_nv12(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    // c2 stays bound (dummy R8 for NV12) so the shared layout matches fs_yuv420.
    let keep = textureLoad(c2_tex, vec2<i32>(0), 0).r * 0.0;
    let y_n = textureLoad(y_tex, p, 0).r;
    let cuv = chroma_uv(p, textureDimensions(c1_tex));
    let uv_n = textureSample(c1_tex, lin_sampler, cuv).rg;
    var rgb: vec3<f32>;
    if (u.flags.z == 1u) {
        rgb = convert10(y_n + keep, uv_n.r, uv_n.g);
    } else {
        rgb = convert(round(y_n * 255.0 + keep), round(uv_n.r * 255.0), round(uv_n.g * 255.0));
    }
    return vec4<f32>(rgb, 1.0);
}

@fragment
fn fs_yuv420(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    let y_n = textureLoad(y_tex, p, 0).r;
    let cuv = chroma_uv(p, textureDimensions(c1_tex));
    let u_n = textureSample(c1_tex, lin_sampler, cuv).r;
    let v_n = textureSample(c2_tex, lin_sampler, cuv).r;
    var rgb: vec3<f32>;
    if (u.flags.z == 1u) {
        rgb = convert10(y_n, u_n, v_n);
    } else {
        rgb = convert(round(y_n * 255.0), round(u_n * 255.0), round(v_n * 255.0));
    }
    return vec4<f32>(rgb, 1.0);
}
