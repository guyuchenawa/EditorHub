// Apple ProRes 422 GPU Compute 8x8 IDCT + 10-bit 4:2:2 Chroma Reconstruction -> RGBA8.
//
// Pass 1 (`cs_idct`, @workgroup_size(8, 8, 1)):
//   Dispatched with (mb_width * 8, mb_height, 1) workgroups.
//   Each workgroup decodes one 8x8 block (blk_in_mb: 0..3 = Y TL/TR/BL/BR, 4..5 = U T/B, 6..7 = V T/B),
//   performs dequantization + a separable 1D even/odd butterfly IDCT in shared memory, and writes
//   clamped 10-bit spatial samples (0..1023) into race-free `decoded_yuv` (1 u32 per sample).
//
// Pass 2 (`cs_yuv422_to_rgba`, @workgroup_size(16, 16, 1)):
//   Dispatched with (ceil(width / 16), ceil(height / 16), 1) workgroups.
//   Reconstructs 10-bit 4:2:2 chroma across macroblock boundaries, applies BT.601/709/2020
//   Full/Limited YUV -> RGBA conversion, and writes directly to `out_tex` (rgba8unorm storage).

struct ProResParams {
    width: u32,
    height: u32,
    mb_width: u32,
    mb_height: u32,
    matrix: u32,
    range: u32,
    _pad0: u32,
    _pad1: u32,
};

@group(0) @binding(0) var<uniform> params: ProResParams;
@group(0) @binding(1) var<storage, read> y_blocks: array<u32>;
@group(0) @binding(2) var<storage, read> u_blocks: array<u32>;
@group(0) @binding(3) var<storage, read> v_blocks: array<u32>;
@group(0) @binding(4) var<storage, read> mb_qscales: array<u32>;
@group(0) @binding(5) var<storage, read> qmat: array<u32>;
@group(0) @binding(6) var<storage, read_write> decoded_yuv: array<u32>;
@group(0) @binding(7) var out_tex: texture_storage_2d<rgba8unorm, write>;

const C1: f32 = 0.49039264;
const C2: f32 = 0.46193977;
const C3: f32 = 0.41573481;
const C4: f32 = 0.35355339;
const C5: f32 = 0.27778512;
const C6: f32 = 0.19134172;
const C7: f32 = 0.09754516;

const COS_TABLE: array<f32, 64> = array<f32, 64>(
    C4,  C4,  C4,  C4,  C4,  C4,  C4,  C4,
    C1,  C3,  C5,  C7, -C7, -C5, -C3, -C1,
    C2,  C6, -C6, -C2, -C2, -C6,  C6,  C2,
    C3, -C7, -C1, -C5,  C5,  C1,  C7, -C3,
    C4, -C4, -C4,  C4,  C4, -C4, -C4,  C4,
    C5, -C1,  C7,  C3, -C3, -C7,  C1, -C5,
    C6, -C2,  C2, -C6, -C6,  C2, -C2,  C6,
    C7, -C5,  C3, -C1,  C1, -C3,  C5, -C7
);

var<workgroup> shared_block: array<f32, 64>;

@compute @workgroup_size(8, 8, 1)
fn cs_idct(
    @builtin(workgroup_id) wgid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let mb_x = wgid.x >> 3u;
    let blk_in_mb = wgid.x & 7u;
    let mb_y = wgid.y;
    if (mb_x >= params.mb_width || mb_y >= params.mb_height) {
        return;
    }

    let mb_idx = mb_y * params.mb_width + mb_x;
    let lx = lid.x;
    let ly = lid.y;
    let k = ly * 8u + lx;

    var word: u32;
    var qmat_base: u32;
    if (blk_in_mb < 4u) {
        let block_idx = mb_idx * 4u + blk_in_mb;
        let elem_idx = block_idx * 64u + k;
        word = y_blocks[elem_idx >> 1u];
        qmat_base = 0u;
    } else if (blk_in_mb < 6u) {
        let block_idx = mb_idx * 2u + (blk_in_mb - 4u);
        let elem_idx = block_idx * 64u + k;
        word = u_blocks[elem_idx >> 1u];
        qmat_base = 16u;
    } else {
        let block_idx = mb_idx * 2u + (blk_in_mb - 6u);
        let elem_idx = block_idx * 64u + k;
        word = v_blocks[elem_idx >> 1u];
        qmat_base = 16u;
    }

    let coeff_i32 = extractBits(bitcast<i32>(word), (k & 1u) * 16u, 16u);
    let qmat_word = qmat[qmat_base + (k >> 2u)];
    let qmat_val = f32(extractBits(qmat_word, (k & 3u) * 8u, 8u));
    let qscale_word = mb_qscales[mb_idx >> 1u];
    let qscale = f32(extractBits(qscale_word, (mb_idx & 1u) * 16u, 16u));

    shared_block[k] = f32(coeff_i32) * qmat_val * qscale * 0.25;
    workgroupBarrier();

    // Separable 1D even/odd butterfly. Row v = ly, spatial x = lx.
    let row_base = ly * 8u;
    let row_sum = idct8_at(
        shared_block[row_base],
        shared_block[row_base + 1u],
        shared_block[row_base + 2u],
        shared_block[row_base + 3u],
        shared_block[row_base + 4u],
        shared_block[row_base + 5u],
        shared_block[row_base + 6u],
        shared_block[row_base + 7u],
        lx,
    );
    workgroupBarrier();

    shared_block[k] = row_sum;
    workgroupBarrier();

    // Column butterfly. Frequency row v, spatial y = ly.
    let col_sum = idct8_at(
        shared_block[lx],
        shared_block[8u + lx],
        shared_block[16u + lx],
        shared_block[24u + lx],
        shared_block[32u + lx],
        shared_block[40u + lx],
        shared_block[48u + lx],
        shared_block[56u + lx],
        ly,
    );
    let sample10 = u32(round(clamp(col_sum + 512.0, 0.0, 1023.0)));

    let y_stride = params.mb_width * 16u;
    let c_stride = params.mb_width * 8u;
    let y_plane_len = y_stride * params.mb_height * 16u;
    let c_plane_len = c_stride * params.mb_height * 16u;

    if (blk_in_mb < 4u) {
        let bx = blk_in_mb & 1u;
        let by = blk_in_mb >> 1u;
        let px = mb_x * 16u + bx * 8u + lx;
        let py = mb_y * 16u + by * 8u + ly;
        decoded_yuv[py * y_stride + px] = sample10;
    } else if (blk_in_mb < 6u) {
        let local_blk = blk_in_mb - 4u;
        let cx = mb_x * 8u + lx;
        let cy = mb_y * 16u + local_blk * 8u + ly;
        decoded_yuv[y_plane_len + cy * c_stride + cx] = sample10;
    } else {
        let local_blk = blk_in_mb - 6u;
        let cx = mb_x * 8u + lx;
        let cy = mb_y * 16u + local_blk * 8u + ly;
        decoded_yuv[y_plane_len + c_plane_len + cy * c_stride + cx] = sample10;
    }
}

fn convert10_prores(y10: f32, cb10: f32, cr10: f32) -> vec3<f32> {
    var kr: f32 = 0.2126;
    var kg: f32 = 0.7152;
    var kb: f32 = 0.0722;
    if (params.matrix == 0u) {
        kr = 0.299;
        kg = 0.587;
        kb = 0.114;
    } else if (params.matrix == 2u) {
        kr = 0.2627;
        kg = 0.6780;
        kb = 0.0593;
    }

    var y: f32;
    var cb: f32;
    var cr: f32;
    if (params.range != 0u) {
        y = (y10 - 64.0) / 876.0;
        cb = (cb10 - 512.0) / 896.0;
        cr = (cr10 - 512.0) / 896.0;
    } else {
        y = y10 / 1023.0;
        cb = (cb10 - 512.0) / 1023.0;
        cr = (cr10 - 512.0) / 1023.0;
    }

    let r = y + cr * (2.0 * (1.0 - kr));
    let b = y + cb * (2.0 * (1.0 - kb));
    let g = (y - kr * r - kb * b) / kg;
    return clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
}

@compute @workgroup_size(16, 16, 1)
fn cs_yuv422_to_rgba(@builtin(global_invocation_id) gid: vec3<u32>) {
    let px = gid.x;
    let py = gid.y;
    if (px >= params.width || py >= params.height) {
        return;
    }

    let y_stride = params.mb_width * 16u;
    let c_stride = params.mb_width * 8u;
    let y_plane_len = y_stride * params.mb_height * 16u;
    let c_plane_len = c_stride * params.mb_height * 16u;
    let u_offset = y_plane_len;
    let v_offset = y_plane_len + c_plane_len;

    let y10 = f32(decoded_yuv[py * y_stride + px]);
    let cx = px >> 1u;

    var cb10: f32;
    var cr10: f32;
    if ((px & 1u) == 0u) {
        cb10 = f32(decoded_yuv[u_offset + py * c_stride + cx]);
        cr10 = f32(decoded_yuv[v_offset + py * c_stride + cx]);
    } else {
        let max_cx = (params.width + 1u) / 2u - 1u;
        let cx1 = min(cx + 1u, max_cx);
        cb10 = 0.5 * (
            f32(decoded_yuv[u_offset + py * c_stride + cx])
            + f32(decoded_yuv[u_offset + py * c_stride + cx1])
        );
        cr10 = 0.5 * (
            f32(decoded_yuv[v_offset + py * c_stride + cx])
            + f32(decoded_yuv[v_offset + py * c_stride + cx1])
        );
    }

    let rgb = convert10_prores(y10, cb10, cr10);
    textureStore(out_tex, vec2<i32>(i32(px), i32(py)), vec4<f32>(rgb, 1.0));
}

// Separable 1D even/odd butterfly. Matches the cosine matrix to well under 1 LSB.
fn idct8_at(a0: f32, a1: f32, a2: f32, a3: f32, a4: f32, a5: f32, a6: f32, a7: f32, n: u32) -> f32 {
    let half = 0.5;
    let c1 = 0.9807852804032304;
    let c2 = 0.9238795325112867;
    let c3 = 0.8314696123025452;
    let c4 = 0.7071067811865476;
    let c5 = 0.5555702330196022;
    let c6 = 0.3826834323650898;
    let c7 = 0.19509032201612825;
    let b0 = a0 * c4 * half;
    let b1 = a1 * half;
    let b2 = a2 * half;
    let b3 = a3 * half;
    let b4 = a4 * half;
    let b5 = a5 * half;
    let b6 = a6 * half;
    let b7 = a7 * half;
    var ev: f32;
    var od: f32;
    if (n == 0u || n == 7u) {
        ev = b0 + b2 * c2 + b4 * c4 + b6 * c6;
        od = b1 * c1 + b3 * c3 + b5 * c5 + b7 * c7;
    } else if (n == 1u || n == 6u) {
        ev = b0 + b2 * c6 - b4 * c4 - b6 * c2;
        od = b1 * c3 - b3 * c7 - b5 * c1 - b7 * c5;
    } else if (n == 2u || n == 5u) {
        ev = b0 - b2 * c6 - b4 * c4 + b6 * c2;
        od = b1 * c5 - b3 * c1 + b5 * c7 + b7 * c3;
    } else {
        ev = b0 - b2 * c2 + b4 * c4 - b6 * c6;
        od = b1 * c7 - b3 * c5 + b5 * c3 - b7 * c1;
    }
    if (n < 4u) {
        return ev + od;
    }
    return ev - od;
}

