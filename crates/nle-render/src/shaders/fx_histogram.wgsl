@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> hist: array<atomic<u32>, 256>;

@compute @workgroup_size(16, 16, 1)
fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dim = textureDimensions(src_tex);
    if (gid.x >= dim.x || gid.y >= dim.y) {
        return;
    }
    let c = textureLoad(src_tex, vec2<i32>(gid.xy), 0);
    let luma = dot(c.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let bin = min(u32(clamp(luma, 0.0, 0.9999) * 256.0), 255u);
    atomicAdd(&hist[bin], 1u);
}
