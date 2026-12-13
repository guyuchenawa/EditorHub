use std::sync::Arc;

use nle_render::{
    vram_budget_for, GpuRenderEngine, LayerParams, ProResFrameUpload, YuvMatrix, YuvRange,
    DEFAULT_VRAM_BUDGET, PRORES_IDCT_WGSL,
};

fn build_cos_table_f64() -> [f64; 64] {
    let mut table = [0.0f64; 64];
    for u in 0..8usize {
        let cu = if u == 0 {
            1.0 / 2.0f64.sqrt()
        } else {
            1.0
        };
        for x in 0..8usize {
            let angle = ((2 * x + 1) as f64) * (u as f64) * std::f64::consts::PI / 16.0;
            table[u * 8 + x] = cu * angle.cos() * 0.5;
        }
    }
    table
}

fn idct_block_f64(
    coeffs: &[i16],
    qmat: &[u8; 64],
    qscale: u16,
    cos_table: &[f64; 64],
) -> [u32; 64] {
    let mut dequant = [0.0f64; 64];
    for k in 0..64 {
        dequant[k] = (coeffs[k] as f64) * (qmat[k] as f64) * (qscale as f64) * 0.25;
    }

    let mut row_tmp = [0.0f64; 64];
    for v in 0..8 {
        for x in 0..8 {
            let mut sum = 0.0f64;
            for u in 0..8 {
                sum += dequant[v * 8 + u] * cos_table[u * 8 + x];
            }
            row_tmp[v * 8 + x] = sum;
        }
    }

    let mut out = [0u32; 64];
    for y in 0..8 {
        for x in 0..8 {
            let mut sum = 0.0f64;
            for v in 0..8 {
                sum += row_tmp[v * 8 + x] * cos_table[v * 8 + y];
            }
            out[y * 8 + x] = (sum + 512.0).clamp(0.0, 1023.0).round() as u32;
        }
    }
    out
}

fn cpu_reference_prores_rgba(
    width: u32,
    height: u32,
    mb_width: u32,
    mb_height: u32,
    matrix: YuvMatrix,
    range: YuvRange,
    luma_qmat: &[u8; 64],
    chroma_qmat: &[u8; 64],
    mb_qscales: &[u16],
    y_blocks: &[i16],
    u_blocks: &[i16],
    v_blocks: &[i16],
) -> Vec<u8> {
    let cos_table = build_cos_table_f64();
    let y_stride = (mb_width * 16) as usize;
    let c_stride = (mb_width * 8) as usize;
    let total_rows = (mb_height * 16) as usize;

    let mut y_plane = vec![0u32; y_stride * total_rows];
    let mut u_plane = vec![0u32; c_stride * total_rows];
    let mut v_plane = vec![0u32; c_stride * total_rows];

    for mb_y in 0..mb_height as usize {
        for mb_x in 0..mb_width as usize {
            let mb_idx = mb_y * (mb_width as usize) + mb_x;
            let qscale = mb_qscales[mb_idx];

            for blk in 0..4usize {
                let start = (mb_idx * 4 + blk) * 64;
                let spatial =
                    idct_block_f64(&y_blocks[start..start + 64], luma_qmat, qscale, &cos_table);
                let bx = blk & 1;
                let by = blk >> 1;
                for ly in 0..8 {
                    for lx in 0..8 {
                        let px = mb_x * 16 + bx * 8 + lx;
                        let py = mb_y * 16 + by * 8 + ly;
                        y_plane[py * y_stride + px] = spatial[ly * 8 + lx];
                    }
                }
            }

            for blk in 0..2usize {
                let start = (mb_idx * 2 + blk) * 64;
                let u_spatial =
                    idct_block_f64(&u_blocks[start..start + 64], chroma_qmat, qscale, &cos_table);
                let v_spatial =
                    idct_block_f64(&v_blocks[start..start + 64], chroma_qmat, qscale, &cos_table);
                for ly in 0..8 {
                    for lx in 0..8 {
                        let cx = mb_x * 8 + lx;
                        let cy = mb_y * 16 + blk * 8 + ly;
                        u_plane[cy * c_stride + cx] = u_spatial[ly * 8 + lx];
                        v_plane[cy * c_stride + cx] = v_spatial[ly * 8 + lx];
                    }
                }
            }
        }
    }

    let (kr, kg, kb) = match matrix {
        YuvMatrix::Bt601 => (0.299f64, 0.587f64, 0.114f64),
        YuvMatrix::Bt709 => (0.2126f64, 0.7152f64, 0.0722f64),
        YuvMatrix::Bt2020 => (0.2627f64, 0.6780f64, 0.0593f64),
    };

    let w = width as usize;
    let h = height as usize;
    let max_cx = w.div_ceil(2) - 1;
    let mut rgba = vec![0u8; w * h * 4];

    for py in 0..h {
        for px in 0..w {
            let y10 = y_plane[py * y_stride + px] as f64;
            let cx = px >> 1;
            let (cb10, cr10) = if (px & 1) == 0 {
                (
                    u_plane[py * c_stride + cx] as f64,
                    v_plane[py * c_stride + cx] as f64,
                )
            } else {
                let cx1 = (cx + 1).min(max_cx);
                (
                    0.5 * (u_plane[py * c_stride + cx] as f64
                        + u_plane[py * c_stride + cx1] as f64),
                    0.5 * (v_plane[py * c_stride + cx] as f64
                        + v_plane[py * c_stride + cx1] as f64),
                )
            };

            let (y, cb, cr) = match range {
                YuvRange::Limited => (
                    (y10 - 64.0) / 876.0,
                    (cb10 - 512.0) / 896.0,
                    (cr10 - 512.0) / 896.0,
                ),
                YuvRange::Full => (
                    y10 / 1023.0,
                    (cb10 - 512.0) / 1023.0,
                    (cr10 - 512.0) / 1023.0,
                ),
            };

            let r = y + cr * (2.0 * (1.0 - kr));
            let b = y + cb * (2.0 * (1.0 - kb));
            let g = (y - kr * r - kb * b) / kg;

            let idx = (py * w + px) * 4;
            rgba[idx] = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
            rgba[idx + 1] = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
            rgba[idx + 2] = (b.clamp(0.0, 1.0) * 255.0).round() as u8;
            rgba[idx + 3] = 255;
        }
    }
    rgba
}

fn pack_i16_le(slice: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(slice.len() * 2);
    for &v in slice {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

fn synthetic_prores_blocks(
    mb_width: u32,
    mb_height: u32,
    seed: u32,
) -> ([u8; 64], [u8; 64], Vec<u16>, Vec<i16>, Vec<i16>, Vec<i16>) {
    let total_mbs = (mb_width * mb_height) as usize;
    let mut luma_qmat = [4u8; 64];
    let mut chroma_qmat = [4u8; 64];
    for i in 0..64 {
        luma_qmat[i] = 4 + ((i * 3 + seed as usize) % 28) as u8;
        chroma_qmat[i] = 4 + ((i * 5 + 1 + seed as usize) % 32) as u8;
    }

    let qscale_palette = [1u16, 4, 17, 64, 128, 256, 384, 512, 33];
    let mb_qscales: Vec<u16> = (0..total_mbs)
        .map(|i| qscale_palette[(i + seed as usize) % qscale_palette.len()])
        .collect();

    let mut y_blocks = vec![0i16; total_mbs * 4 * 64];
    let mut u_blocks = vec![0i16; total_mbs * 2 * 64];
    let mut v_blocks = vec![0i16; total_mbs * 2 * 64];

    for mb in 0..total_mbs {
        for b in 0..4 {
            let base = (mb * 4 + b) * 64;
            // DC term covering full range around neutral 512 + AC gradient terms
            let dc_pattern = (((mb * 7 + b * 13 + seed as usize) % 9) as i16) - 4;
            y_blocks[base] = dc_pattern * 3;
            y_blocks[base + 1] = (((mb + b) % 5) as i16 - 2) * 2;
            y_blocks[base + 8] = (((mb * 3 + b) % 5) as i16 - 2) * 2;
            y_blocks[base + 9] = if (mb + b) % 2 == 0 { 1 } else { -1 };
            y_blocks[base + 19] = (((mb + seed as usize) % 3) as i16) - 1;
            y_blocks[base + 63] = if b == 3 { -1 } else { 1 };
        }
        for b in 0..2 {
            let base = (mb * 2 + b) * 64;
            u_blocks[base] = ((((mb * 5 + b * 3 + seed as usize) % 7) as i16) - 3) * 2;
            u_blocks[base + 1] = if (mb + b) % 2 == 0 { 2 } else { -2 };
            u_blocks[base + 10] = 1;
            v_blocks[base] = ((((mb * 11 + b * 7 + seed as usize) % 7) as i16) - 3) * 2;
            v_blocks[base + 8] = if (mb + b) % 2 == 0 { -2 } else { 2 };
            v_blocks[base + 17] = -1;
        }
    }

    (
        luma_qmat,
        chroma_qmat,
        mb_qscales,
        y_blocks,
        u_blocks,
        v_blocks,
    )
}

#[test]
fn prores_idct_wgsl_matches_cpu_f64_reference_across_matrices_ranges_and_odd_mbs() {
    assert!(PRORES_IDCT_WGSL.contains("cs_idct"));
    assert!(PRORES_IDCT_WGSL.contains("cs_yuv422_to_rgba"));
    assert!(PRORES_IDCT_WGSL.contains("idct8_at"));

    let mut engine = GpuRenderEngine::open(DEFAULT_VRAM_BUDGET).expect("open gpu");
    engine.warmup().expect("warmup");

    let cases = [
        (16u32, 16u32, YuvMatrix::Bt601, YuvRange::Limited, 1u32),
        (16u32, 16u32, YuvMatrix::Bt709, YuvRange::Full, 2u32),
        (48u32, 48u32, YuvMatrix::Bt709, YuvRange::Limited, 3u32),
        (48u32, 48u32, YuvMatrix::Bt2020, YuvRange::Full, 4u32),
        (48u32, 48u32, YuvMatrix::Bt2020, YuvRange::Limited, 5u32),
        (38u32, 26u32, YuvMatrix::Bt601, YuvRange::Full, 6u32),
    ];

    for (width, height, matrix, range, seed) in cases {
        let mb_width = width.div_ceil(16);
        let mb_height = height.div_ceil(16);
        let (luma_qmat, chroma_qmat, mb_qscales, y_blocks, u_blocks, v_blocks) =
            synthetic_prores_blocks(mb_width, mb_height, seed);
        let y_bytes = pack_i16_le(&y_blocks);
        let u_bytes = pack_i16_le(&u_blocks);
        let v_bytes = pack_i16_le(&v_blocks);

        let id = engine
            .upload_prores_frame(
                0,
                &ProResFrameUpload {
                    width,
                    height,
                    mb_width,
                    mb_height,
                    matrix,
                    range,
                    luma_qmat: &luma_qmat,
                    chroma_qmat: &chroma_qmat,
                    mb_qscales: &mb_qscales,
                    y_blocks_bytes: &y_bytes,
                    u_blocks_bytes: &u_bytes,
                    v_blocks_bytes: &v_bytes,
                },
            )
            .expect("upload prores");

        let gpu_rgba = engine.read_rgba(id, width, height).expect("read prores");
        let cpu_rgba = cpu_reference_prores_rgba(
            width,
            height,
            mb_width,
            mb_height,
            matrix,
            range,
            &luma_qmat,
            &chroma_qmat,
            &mb_qscales,
            &y_blocks,
            &u_blocks,
            &v_blocks,
        );
        assert_eq!(gpu_rgba.len(), cpu_rgba.len());

        let mut max_diff = 0i16;
        for (i, (&g, &c)) in gpu_rgba.iter().zip(cpu_rgba.iter()).enumerate() {
            let diff = (g as i16 - c as i16).abs();
            if diff > max_diff {
                max_diff = diff;
            }
            assert!(
                diff <= 1,
                "case {width}x{height} {matrix:?} {range:?} byte {i}: gpu={g} cpu={c} diff={diff}"
            );
        }
        assert!(max_diff <= 1);
    }
}

#[test]
fn prores_steady_state_4k_loop_has_zero_texture_creates_binding_rebuilds_and_evictions() {
    let width = 3840u32;
    let height = 2160u32;
    let mb_width = width.div_ceil(16);
    let mb_height = height.div_ceil(16);
    let mut engine = GpuRenderEngine::open(vram_budget_for(width, height)).expect("open 4k gpu");
    engine.warmup().expect("warmup");

    let (luma_qmat, chroma_qmat, mb_qscales, y_blocks, u_blocks, v_blocks) =
        synthetic_prores_blocks(mb_width, mb_height, 9);
    let y_bytes = pack_i16_le(&y_blocks);
    let u_bytes = pack_i16_le(&u_blocks);
    let v_bytes = pack_i16_le(&v_blocks);

    let frame = ProResFrameUpload {
        width,
        height,
        mb_width,
        mb_height,
        matrix: YuvMatrix::Bt709,
        range: YuvRange::Limited,
        luma_qmat: &luma_qmat,
        chroma_qmat: &chroma_qmat,
        mb_qscales: &mb_qscales,
        y_blocks_bytes: &y_bytes,
        u_blocks_bytes: &u_bytes,
        v_blocks_bytes: &v_bytes,
    };

    // Warmup frame
    let src0 = engine.upload_prores_frame(0, &frame).expect("warmup upload");
    let _out0 = engine
        .render_external_layers(width, height, &[src0], &[LayerParams::default()], false)
        .expect("warmup composite");
    engine.wait_idle().expect("warmup wait");

    let creates_after_warmup = engine.gpu_texture_creates();
    let rebuilds_after_warmup = engine.binding_rebuilds();
    assert_eq!(engine.pool_stats().evictions, 0);

    for _ in 0..16 {
        let src = engine.upload_prores_frame(0, &frame).expect("steady upload");
        let _out = engine
            .render_external_layers(width, height, &[src], &[LayerParams::default()], false)
            .expect("steady composite");
        engine.wait_idle().expect("steady wait");
    }

    assert_eq!(
        engine.gpu_texture_creates(),
        creates_after_warmup,
        "steady-state 4K loop created new GPU textures"
    );
    assert_eq!(
        engine.binding_rebuilds(),
        rebuilds_after_warmup,
        "steady-state 4K loop rebuilt bind groups"
    );
    assert_eq!(engine.pool_stats().evictions, 0);
}

#[test]
fn prores_validates_inputs_and_flushes_pending_slot_before_overwrite() {
    let mut engine = GpuRenderEngine::open(DEFAULT_VRAM_BUDGET).expect("open gpu");
    let (luma_qmat, chroma_qmat, mb_qscales, y_blocks, u_blocks, v_blocks) =
        synthetic_prores_blocks(1, 1, 1);
    let y_bytes = pack_i16_le(&y_blocks);
    let u_bytes = pack_i16_le(&u_blocks);
    let v_bytes = pack_i16_le(&v_blocks);

    // Invalid slot
    assert!(engine
        .upload_prores_frame(
            8,
            &ProResFrameUpload {
                width: 16,
                height: 16,
                mb_width: 1,
                mb_height: 1,
                matrix: YuvMatrix::Bt709,
                range: YuvRange::Limited,
                luma_qmat: &luma_qmat,
                chroma_qmat: &chroma_qmat,
                mb_qscales: &mb_qscales,
                y_blocks_bytes: &y_bytes,
                u_blocks_bytes: &u_bytes,
                v_blocks_bytes: &v_bytes,
            },
        )
        .is_err());

    // Zero qmat entry
    let mut bad_qmat = luma_qmat;
    bad_qmat[17] = 0;
    assert!(engine
        .upload_prores_frame(
            0,
            &ProResFrameUpload {
                width: 16,
                height: 16,
                mb_width: 1,
                mb_height: 1,
                matrix: YuvMatrix::Bt709,
                range: YuvRange::Limited,
                luma_qmat: &bad_qmat,
                chroma_qmat: &chroma_qmat,
                mb_qscales: &mb_qscales,
                y_blocks_bytes: &y_bytes,
                u_blocks_bytes: &u_bytes,
                v_blocks_bytes: &v_bytes,
            },
        )
        .is_err());

    // Mismatched mb_width
    assert!(engine
        .upload_prores_frame(
            0,
            &ProResFrameUpload {
                width: 16,
                height: 16,
                mb_width: 2,
                mb_height: 1,
                matrix: YuvMatrix::Bt709,
                range: YuvRange::Limited,
                luma_qmat: &luma_qmat,
                chroma_qmat: &chroma_qmat,
                mb_qscales: &mb_qscales,
                y_blocks_bytes: &y_bytes,
                u_blocks_bytes: &u_bytes,
                v_blocks_bytes: &v_bytes,
            },
        )
        .is_err());

    // Overwrite pending slot 0 with a second frame without intermediate readback
    let _id_a = engine
        .upload_prores_frame(
            0,
            &ProResFrameUpload {
                width: 16,
                height: 16,
                mb_width: 1,
                mb_height: 1,
                matrix: YuvMatrix::Bt709,
                range: YuvRange::Limited,
                luma_qmat: &luma_qmat,
                chroma_qmat: &chroma_qmat,
                mb_qscales: &mb_qscales,
                y_blocks_bytes: &y_bytes,
                u_blocks_bytes: &u_bytes,
                v_blocks_bytes: &v_bytes,
            },
        )
        .expect("upload a");

    let (luma_b, chroma_b, qscales_b, y_b, u_b, v_b) = synthetic_prores_blocks(2, 2, 11);
    let y_b_bytes = pack_i16_le(&y_b);
    let u_b_bytes = pack_i16_le(&u_b);
    let v_b_bytes = pack_i16_le(&v_b);
    let id_b = engine
        .upload_prores_frame(
            0,
            &ProResFrameUpload {
                width: 32,
                height: 32,
                mb_width: 2,
                mb_height: 2,
                matrix: YuvMatrix::Bt709,
                range: YuvRange::Full,
                luma_qmat: &luma_b,
                chroma_qmat: &chroma_b,
                mb_qscales: &qscales_b,
                y_blocks_bytes: &y_b_bytes,
                u_blocks_bytes: &u_b_bytes,
                v_blocks_bytes: &v_b_bytes,
            },
        )
        .expect("upload b");

    let got_b = engine.read_rgba(id_b, 32, 32).expect("read b");
    let ref_b = cpu_reference_prores_rgba(
        32,
        32,
        2,
        2,
        YuvMatrix::Bt709,
        YuvRange::Full,
        &luma_b,
        &chroma_b,
        &qscales_b,
        &y_b,
        &u_b,
        &v_b,
    );
    for (&g, &r) in got_b.iter().zip(ref_b.iter()) {
        assert!((g as i16 - r as i16).abs() <= 1);
    }
}

#[test]
fn p010_fallback_succeeds_without_16bit_norm_feature() {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
        ..Default::default()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
    }))
    .or_else(|| {
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: true,
            compatible_surface: None,
        }))
    })
    .expect("adapter");

    let info = adapter.get_info();
    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("p010-fallback-test"),
            required_features: wgpu::Features::empty(),
            required_limits: adapter.limits(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
        },
        None,
    ))
    .expect("device with Features::empty");

    let mut engine = GpuRenderEngine::from_shared_device(
        Arc::new(device),
        queue,
        format!("{} / {:?}", info.name, info.backend),
        info.device_type == wgpu::DeviceType::Cpu,
        DEFAULT_VRAM_BUDGET,
    )
    .expect("from_shared_device");

    assert!(!engine.p010_supported());

    let width = 16u32;
    let height = 16u32;
    let y_code = 512u16 << 6;
    let uv_code = 512u16 << 6;

    let mut y = vec![0u8; (width * height * 2) as usize];
    for pixel in y.chunks_exact_mut(2) {
        pixel.copy_from_slice(&y_code.to_le_bytes());
    }
    let mut uv = vec![0u8; ((width / 2) * (height / 2) * 4) as usize];
    for pixel in uv.chunks_exact_mut(4) {
        pixel[0..2].copy_from_slice(&uv_code.to_le_bytes());
        pixel[2..4].copy_from_slice(&uv_code.to_le_bytes());
    }

    let id = engine
        .upload_p010_frame(0, width, height, YuvMatrix::Bt709, YuvRange::Full, &y, &uv)
        .expect("p010 fallback should succeed");
    let rgba = engine.read_rgba(id, width, height).expect("read fallback");
    assert_eq!(rgba.len(), (width * height * 4) as usize);
    for (idx, px) in rgba.chunks_exact(4).enumerate() {
        for c in 0..3 {
            assert!(
                (px[c] as i16 - 128).abs() <= 4,
                "fallback pixel {idx} ch {c} = {}",
                px[c]
            );
        }
        assert_eq!(px[3], 255);
    }

    // Second call with bright limited-range luma (Y=940 -> 940>>2 = 235 -> 255 in limited->full)
    let bright_y = 940u16 << 6;
    for pixel in y.chunks_exact_mut(2) {
        pixel.copy_from_slice(&bright_y.to_le_bytes());
    }
    let id2 = engine
        .upload_p010_frame(0, width, height, YuvMatrix::Bt709, YuvRange::Limited, &y, &uv)
        .expect("second fallback upload");
    let rgba2 = engine.read_rgba(id2, width, height).expect("read bright");
    for (idx, px) in rgba2.chunks_exact(4).enumerate() {
        for c in 0..3 {
            assert!(
                px[c] >= 250,
                "bright limited-range pixel {idx} ch {c} = {}",
                px[c]
            );
        }
    }
}
