use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr;

use nle_engine_ffi::sys;
use nle_engine_ffi::{
    CodecKind, ColorMatrix, ColorRange, EngineError, NativeMovDemuxer, ProResDecoder,
};

const PROGRESSIVE_SCAN: [usize; 64] = [
    0, 1, 8, 9, 2, 3, 10, 11, 16, 17, 24, 25, 18, 19, 26, 27, 4, 5, 12, 13, 20, 21, 28, 29, 32,
    33, 40, 41, 34, 35, 42, 43, 6, 7, 14, 15, 22, 23, 30, 31, 36, 37, 44, 45, 48, 49, 56, 57, 38,
    39, 46, 47, 50, 51, 58, 59, 52, 53, 60, 61, 54, 55, 62, 63,
];

#[derive(Clone, Copy)]
struct Codebook {
    k_rice: u32,
    k_exp: u32,
    switch_bits: u32,
}

const FIRST_DC_CB: Codebook = Codebook {
    k_rice: 5,
    k_exp: 6,
    switch_bits: 0,
};

const DC_CBS: [Codebook; 7] = [
    Codebook {
        k_rice: 0,
        k_exp: 1,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 2,
        k_exp: 3,
        switch_bits: 1,
    },
    Codebook {
        k_rice: 2,
        k_exp: 3,
        switch_bits: 1,
    },
    Codebook {
        k_rice: 3,
        k_exp: 4,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 3,
        k_exp: 4,
        switch_bits: 0,
    },
];

const AC_RUN_CBS: [Codebook; 16] = [
    Codebook {
        k_rice: 0,
        k_exp: 1,
        switch_bits: 2,
    },
    Codebook {
        k_rice: 0,
        k_exp: 1,
        switch_bits: 2,
    },
    Codebook {
        k_rice: 0,
        k_exp: 1,
        switch_bits: 1,
    },
    Codebook {
        k_rice: 0,
        k_exp: 1,
        switch_bits: 1,
    },
    Codebook {
        k_rice: 0,
        k_exp: 1,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 1,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 1,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 1,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 1,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 2,
        k_exp: 3,
        switch_bits: 0,
    },
];

const AC_LEVEL_CBS: [Codebook; 10] = [
    Codebook {
        k_rice: 0,
        k_exp: 1,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 0,
        k_exp: 2,
        switch_bits: 2,
    },
    Codebook {
        k_rice: 0,
        k_exp: 1,
        switch_bits: 1,
    },
    Codebook {
        k_rice: 0,
        k_exp: 1,
        switch_bits: 2,
    },
    Codebook {
        k_rice: 0,
        k_exp: 1,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 1,
        k_exp: 2,
        switch_bits: 0,
    },
    Codebook {
        k_rice: 2,
        k_exp: 3,
        switch_bits: 0,
    },
];

struct BitWriter {
    bytes: Vec<u8>,
    cur: u8,
    bits: u8,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            cur: 0,
            bits: 0,
        }
    }

    fn write_bits(&mut self, val: u32, n: u32) {
        for i in (0..n).rev() {
            let bit = ((val >> i) & 1) as u8;
            self.cur = (self.cur << 1) | bit;
            self.bits += 1;
            if self.bits == 8 {
                self.bytes.push(self.cur);
                self.cur = 0;
                self.bits = 0;
            }
        }
    }

    fn write_codeword(&mut self, cb: Codebook, val: u32) {
        let switch_limit = (cb.switch_bits + 1) << cb.k_rice;
        if val < switch_limit {
            let q = val >> cb.k_rice;
            let rem = val & ((1u32 << cb.k_rice) - 1);
            self.write_bits(0, q);
            self.write_bits(1, 1);
            self.write_bits(rem, cb.k_rice);
            return;
        }
        let mut adjusted = val - switch_limit;
        let mut m = 0u32;
        loop {
            let bucket = 1u32 << (m + cb.k_exp);
            if adjusted < bucket {
                break;
            }
            adjusted -= bucket;
            m += 1;
        }
        let q = cb.switch_bits + 1 + m;
        self.write_bits(0, q);
        self.write_bits(1, 1);
        self.write_bits(adjusted, m + cb.k_exp);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.cur <<= 8 - self.bits;
            self.bytes.push(self.cur);
        }
        self.bytes
    }
}

fn encode_plane(blocks: &[i16], n_blocks: usize) -> Vec<u8> {
    let mut bw = BitWriter::new();
    let dc0 = blocks[0] as i32;
    let u0 = if dc0 >= 0 {
        (dc0 * 2) as u32
    } else {
        ((-dc0) * 2 - 1) as u32
    };
    bw.write_codeword(FIRST_DC_CB, u0);

    let mut prev_dc = dc0;
    let mut sign = 0u32;
    let mut prev_u = 5u32;

    for b in 1..n_blocks {
        let dc = blocks[b * 64] as i32;
        let diff = dc - prev_dc;
        prev_dc = dc;
        let u = if diff == 0 {
            0
        } else {
            let abs_diff = diff.unsigned_abs();
            let diff_sign = u32::from(diff < 0);
            if diff_sign == sign {
                abs_diff * 2 - 1
            } else {
                sign ^= 1;
                abs_diff * 2
            }
        };
        bw.write_codeword(DC_CBS[(prev_u as usize).min(6)], u);
        prev_u = u;
    }

    let mut prev_pos = n_blocks - 1;
    let mut prev_run = 4u32;
    let mut prev_level = 2u32;
    let max_pos = 64 * n_blocks;
    for pos in n_blocks..max_pos {
        let block_idx = pos % n_blocks;
        let scan_idx = pos / n_blocks;
        let raster_idx = PROGRESSIVE_SCAN[scan_idx];
        let coeff = blocks[block_idx * 64 + raster_idx];
        if coeff == 0 {
            continue;
        }
        let run = (pos - prev_pos - 1) as u32;
        prev_pos = pos;
        let abs_coeff = coeff.unsigned_abs() as u32;
        let lev_m1 = abs_coeff - 1;
        let sign_bit = u32::from(coeff < 0);
        bw.write_codeword(AC_RUN_CBS[(prev_run as usize).min(15)], run);
        bw.write_codeword(AC_LEVEL_CBS[(prev_level as usize).min(9)], lev_m1);
        bw.write_bits(sign_bit, 1);
        prev_run = run;
        prev_level = abs_coeff;
    }

    bw.finish()
}

fn build_synthetic_prores_packet(
    width: u16,
    height: u16,
    log2_slice_mb_w: u8,
    chroma_format: u8,
    matrix_coeff: u8,
    luma_qmat: &[u8; 64],
    chroma_qmat: &[u8; 64],
    slice_raw_qscales: &[u8],
    y_blocks: &[i16],
    u_blocks: &[i16],
    v_blocks: &[i16],
) -> Vec<u8> {
    let mb_width = (width as usize).div_ceil(16);
    let mb_height = (height as usize).div_ceil(16);
    let slice_mb_width = 1usize << log2_slice_mb_w;

    let mut slices = Vec::new();
    for mb_y in 0..mb_height {
        let mut mb_x = 0usize;
        let mut rem = mb_width;
        let mut step = slice_mb_width;
        while rem > 0 {
            while step > rem {
                step >>= 1;
            }
            let raw_qscale = slice_raw_qscales[slices.len() % slice_raw_qscales.len()];
            let mb_idx_start = mb_y * mb_width + mb_x;
            let y_bytes = encode_plane(&y_blocks[mb_idx_start * 4 * 64..], 4 * step);
            let u_bytes = encode_plane(&u_blocks[mb_idx_start * 2 * 64..], 2 * step);
            let v_bytes = encode_plane(&v_blocks[mb_idx_start * 2 * 64..], 2 * step);

            let mut sl = Vec::new();
            sl.push(8u8 << 3);
            sl.push(raw_qscale);
            sl.extend_from_slice(&(y_bytes.len() as u16).to_be_bytes());
            sl.extend_from_slice(&(u_bytes.len() as u16).to_be_bytes());
            sl.extend_from_slice(&(v_bytes.len() as u16).to_be_bytes());
            sl.extend_from_slice(&y_bytes);
            sl.extend_from_slice(&u_bytes);
            sl.extend_from_slice(&v_bytes);
            slices.push(sl);

            mb_x += step;
            rem -= step;
        }
    }

    let hdr_size: u16 = 20 + 64 + 64;
    let pic_hdr_size = 8u32;
    let slice_table_size = (slices.len() * 2) as u32;
    let total_slice_bytes: u32 = slices.iter().map(|s| s.len() as u32).sum();
    let pic_data_size = pic_hdr_size + slice_table_size + total_slice_bytes;
    let frame_size = 8 + hdr_size as u32 + pic_data_size;

    let mut pkt = Vec::with_capacity(frame_size as usize);
    pkt.extend_from_slice(&frame_size.to_be_bytes());
    pkt.extend_from_slice(b"icpf");
    pkt.extend_from_slice(&hdr_size.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(b"nle0");
    pkt.extend_from_slice(&width.to_be_bytes());
    pkt.extend_from_slice(&height.to_be_bytes());
    pkt.push((chroma_format & 0x03) << 6);
    pkt.push(0);
    pkt.push(1);
    pkt.push(1);
    pkt.push(matrix_coeff);
    pkt.push(0x30);
    pkt.push(0);
    pkt.push(0x03);
    pkt.extend_from_slice(luma_qmat);
    pkt.extend_from_slice(chroma_qmat);

    pkt.push((pic_hdr_size as u8) << 3);
    pkt.extend_from_slice(&pic_data_size.to_be_bytes());
    pkt.extend_from_slice(&(slices.len() as u16).to_be_bytes());
    pkt.push((log2_slice_mb_w & 0x0F) << 4);
    for sl in &slices {
        pkt.extend_from_slice(&(sl.len() as u16).to_be_bytes());
    }
    for sl in &slices {
        pkt.extend_from_slice(sl);
    }
    pkt
}

fn make_box(fourcc: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
    out.extend_from_slice(fourcc);
    out.extend_from_slice(payload);
    out
}

fn make_fullbox(fourcc: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(4 + body.len());
    payload.push(version);
    payload.push(((flags >> 16) & 0xFF) as u8);
    payload.push(((flags >> 8) & 0xFF) as u8);
    payload.push((flags & 0xFF) as u8);
    payload.extend_from_slice(body);
    make_box(fourcc, &payload)
}

fn build_synthetic_prores_mov(width: u16, height: u16, packets: &[Vec<u8>]) -> Vec<u8> {
    let mut ftyp_payload = Vec::new();
    ftyp_payload.extend_from_slice(b"qt  ");
    ftyp_payload.extend_from_slice(&0x20050300u32.to_be_bytes());
    ftyp_payload.extend_from_slice(b"qt  ");
    let ftyp = make_box(b"ftyp", &ftyp_payload);

    let mdat_data_start = ftyp.len() + 8;
    let mut mdat_body = Vec::new();
    let mut chunk_offsets = Vec::with_capacity(packets.len());
    let mut sample_sizes = Vec::with_capacity(packets.len());
    for pkt in packets {
        chunk_offsets.push((mdat_data_start + mdat_body.len()) as u32);
        sample_sizes.push(pkt.len() as u32);
        mdat_body.extend_from_slice(pkt);
    }
    let mdat = make_box(b"mdat", &mdat_body);

    // colr nclx BT.709 Limited
    let mut colr_payload = Vec::new();
    colr_payload.extend_from_slice(b"nclx");
    colr_payload.extend_from_slice(&1u16.to_be_bytes());
    colr_payload.extend_from_slice(&1u16.to_be_bytes());
    colr_payload.extend_from_slice(&1u16.to_be_bytes());
    colr_payload.push(0x00);
    let colr = make_box(b"colr", &colr_payload);

    // stsd (apch)
    let mut entry_payload = vec![0u8; 78];
    entry_payload[7] = 1;
    entry_payload[24..26].copy_from_slice(&width.to_be_bytes());
    entry_payload[26..28].copy_from_slice(&height.to_be_bytes());
    entry_payload[67] = 0x18;
    entry_payload.extend_from_slice(&colr);
    let mut stsd_body = Vec::new();
    stsd_body.extend_from_slice(&1u32.to_be_bytes());
    stsd_body.extend_from_slice(&make_box(b"apch", &entry_payload));
    let stsd = make_fullbox(b"stsd", 0, 0, &stsd_body);

    // stts (24 fps: timescale 24000, delta 1000)
    let mut stts_body = Vec::new();
    stts_body.extend_from_slice(&1u32.to_be_bytes());
    stts_body.extend_from_slice(&(packets.len() as u32).to_be_bytes());
    stts_body.extend_from_slice(&1000u32.to_be_bytes());
    let stts = make_fullbox(b"stts", 0, 0, &stts_body);

    // stsc (1 sample per chunk)
    let mut stsc_body = Vec::new();
    stsc_body.extend_from_slice(&1u32.to_be_bytes());
    stsc_body.extend_from_slice(&1u32.to_be_bytes());
    stsc_body.extend_from_slice(&1u32.to_be_bytes());
    stsc_body.extend_from_slice(&1u32.to_be_bytes());
    let stsc = make_fullbox(b"stsc", 0, 0, &stsc_body);

    // stsz
    let mut stsz_body = Vec::new();
    stsz_body.extend_from_slice(&0u32.to_be_bytes());
    stsz_body.extend_from_slice(&(sample_sizes.len() as u32).to_be_bytes());
    for sz in &sample_sizes {
        stsz_body.extend_from_slice(&sz.to_be_bytes());
    }
    let stsz = make_fullbox(b"stsz", 0, 0, &stsz_body);

    // stco
    let mut stco_body = Vec::new();
    stco_body.extend_from_slice(&(chunk_offsets.len() as u32).to_be_bytes());
    for off in &chunk_offsets {
        stco_body.extend_from_slice(&off.to_be_bytes());
    }
    let stco = make_fullbox(b"stco", 0, 0, &stco_body);

    let mut stbl_payload = Vec::new();
    stbl_payload.extend_from_slice(&stsd);
    stbl_payload.extend_from_slice(&stts);
    stbl_payload.extend_from_slice(&stsc);
    stbl_payload.extend_from_slice(&stsz);
    stbl_payload.extend_from_slice(&stco);
    let minf = make_box(b"minf", &make_box(b"stbl", &stbl_payload));

    let duration = (packets.len() as u32) * 1000;
    let mut mdhd_body = Vec::new();
    mdhd_body.extend_from_slice(&0u32.to_be_bytes());
    mdhd_body.extend_from_slice(&0u32.to_be_bytes());
    mdhd_body.extend_from_slice(&24000u32.to_be_bytes());
    mdhd_body.extend_from_slice(&duration.to_be_bytes());
    mdhd_body.extend_from_slice(&0u32.to_be_bytes());
    let mdhd = make_fullbox(b"mdhd", 0, 0, &mdhd_body);

    let mut hdlr_body = Vec::new();
    hdlr_body.extend_from_slice(&0u32.to_be_bytes());
    hdlr_body.extend_from_slice(b"vide");
    hdlr_body.resize(20, 0);
    let hdlr = make_fullbox(b"hdlr", 0, 0, &hdlr_body);

    let mut mdia_payload = Vec::new();
    mdia_payload.extend_from_slice(&mdhd);
    mdia_payload.extend_from_slice(&hdlr);
    mdia_payload.extend_from_slice(&minf);
    let mdia = make_box(b"mdia", &mdia_payload);

    let mut tkhd_body = vec![0u8; 80];
    tkhd_body[8..12].copy_from_slice(&1u32.to_be_bytes());
    tkhd_body[72..76].copy_from_slice(&((width as u32) << 16).to_be_bytes());
    tkhd_body[76..80].copy_from_slice(&((height as u32) << 16).to_be_bytes());
    let tkhd = make_fullbox(b"tkhd", 0, 7, &tkhd_body);

    let mut trak_payload = Vec::new();
    trak_payload.extend_from_slice(&tkhd);
    trak_payload.extend_from_slice(&mdia);
    let trak = make_box(b"trak", &trak_payload);

    let mut mvhd_body = vec![0u8; 96];
    mvhd_body[8..12].copy_from_slice(&24000u32.to_be_bytes());
    mvhd_body[12..16].copy_from_slice(&duration.to_be_bytes());
    let mvhd = make_fullbox(b"mvhd", 0, 0, &mvhd_body);

    let mut moov_payload = Vec::new();
    moov_payload.extend_from_slice(&mvhd);
    moov_payload.extend_from_slice(&trak);
    let moov = make_box(b"moov", &moov_payload);

    let mut file = Vec::new();
    file.extend_from_slice(&ftyp);
    file.extend_from_slice(&mdat);
    file.extend_from_slice(&moov);
    file
}

fn temp_mov_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("nle_ffi_m3_{}_{}.mov", std::process::id(), name))
}

#[test]
fn c_abi_and_rust_ffi_error_boundaries() {
    // Raw C ABI null/bounds checks
    unsafe {
        assert_eq!(
            sys::nle_mov_open(ptr::null(), ptr::null_mut()),
            sys::NleStatus::ErrInvalidArg
        );
        let mut mov: *mut sys::NleNativeMovHandle = ptr::null_mut();
        assert_eq!(
            sys::nle_mov_open(ptr::null(), &mut mov),
            sys::NleStatus::ErrInvalidArg
        );
        assert!(mov.is_null());

        let empty = CString::new("").unwrap();
        assert_eq!(
            sys::nle_mov_open(empty.as_ptr(), &mut mov),
            sys::NleStatus::ErrInvalidArg
        );

        let missing = CString::new("Z:\\definitely_missing_nle_fixture_12345.mov").unwrap();
        assert_eq!(
            sys::nle_mov_open(missing.as_ptr(), &mut mov),
            sys::NleStatus::ErrIo
        );
        assert!(mov.is_null());

        sys::nle_mov_close(ptr::null_mut());
        sys::nle_prores_decoder_destroy(ptr::null_mut());
        sys::nle_prores_dct_release(ptr::null_mut());

        let mut info = sys::NleNativeMovInfo::default();
        assert_eq!(
            sys::nle_mov_probe(ptr::null(), &mut info),
            sys::NleStatus::ErrInvalidArg
        );
        let mut sample = sys::NleMovSampleInfo::default();
        assert_eq!(
            sys::nle_mov_seek_pts(ptr::null(), 0, &mut sample),
            sys::NleStatus::ErrInvalidArg
        );
        assert_eq!(
            sys::nle_mov_get_sample_info(ptr::null(), 0, &mut sample),
            sys::NleStatus::ErrInvalidArg
        );
        let mut out_bytes = 999usize;
        assert_eq!(
            sys::nle_mov_read_sample(ptr::null_mut(), 0, ptr::null_mut(), 0, &mut out_bytes),
            sys::NleStatus::ErrInvalidArg
        );
        assert_eq!(out_bytes, 0);

        assert_eq!(
            sys::nle_prores_decoder_create(0, ptr::null_mut()),
            sys::NleStatus::ErrInvalidArg
        );
        let mut dec: *mut sys::NleProResDecoderHandle = ptr::null_mut();
        assert_eq!(
            sys::nle_prores_decoder_create(2, &mut dec),
            sys::NleStatus::Ok
        );
        assert!(!dec.is_null());

        let mut dct: *mut sys::NleProResDctBuffer = ptr::null_mut();
        let dummy = [0u8; 4];
        assert_eq!(
            sys::nle_prores_decode_packet_dct(
                dec,
                ptr::null(),
                10,
                0,
                sys::NleColorMatrix::Bt709,
                sys::NleColorRange::Limited,
                &mut dct
            ),
            sys::NleStatus::ErrInvalidArg
        );
        assert_eq!(
            sys::nle_prores_decode_packet_dct(
                dec,
                dummy.as_ptr(),
                0,
                0,
                sys::NleColorMatrix::Bt709,
                sys::NleColorRange::Limited,
                &mut dct
            ),
            sys::NleStatus::ErrInvalidArg
        );
        assert_eq!(
            sys::nle_prores_decode_packet_dct(
                dec,
                dummy.as_ptr(),
                dummy.len(),
                0,
                sys::NleColorMatrix::Bt709,
                sys::NleColorRange::Limited,
                &mut dct
            ),
            sys::NleStatus::ErrDecode
        );
        assert!(dct.is_null());

        let mut dct_info = sys::NleProResDctInfo::default();
        assert_eq!(
            sys::nle_prores_dct_info(ptr::null(), &mut dct_info),
            sys::NleStatus::ErrInvalidArg
        );
        assert!(sys::nle_prores_dct_y_blocks(ptr::null()).is_null());
        assert!(sys::nle_prores_dct_u_blocks(ptr::null()).is_null());
        assert!(sys::nle_prores_dct_v_blocks(ptr::null()).is_null());
        let mut cnt = 77usize;
        assert!(sys::nle_prores_dct_slice_qscales(ptr::null(), &mut cnt).is_null());
        assert_eq!(cnt, 0);
        cnt = 88usize;
        assert!(sys::nle_prores_dct_mb_qscales(ptr::null(), &mut cnt).is_null());
        assert_eq!(cnt, 0);

        sys::nle_prores_decoder_destroy(dec);
    }

    // Rust RAII error boundaries
    assert_eq!(
        NativeMovDemuxer::open("Z:\\missing_file_nle_m3.mov").err(),
        Some(EngineError::Io)
    );
    assert_eq!(
        NativeMovDemuxer::open("bad\0path.mov").err(),
        Some(EngineError::InteriorNul)
    );

    let dec = ProResDecoder::new(2).expect("decoder");
    assert_eq!(
        dec.decode_packet_dct(&[], 0, ColorMatrix::Bt709, ColorRange::Limited)
            .err(),
        Some(EngineError::InvalidArg)
    );
    assert_eq!(
        dec.decode_packet_dct(&[1, 2, 3, 4], 0, ColorMatrix::Bt709, ColorRange::Limited)
            .err(),
        Some(EngineError::Decode)
    );

    // Unsupported chroma_format != 2 (4:4:4 -> chroma_format = 3)
    let luma_qmat = [4u8; 64];
    let chroma_qmat = [4u8; 64];
    let y = vec![0i16; 4 * 64];
    let u = vec![0i16; 2 * 64];
    let v = vec![0i16; 2 * 64];
    let pkt_444 = build_synthetic_prores_packet(
        16,
        16,
        0,
        3,
        1,
        &luma_qmat,
        &chroma_qmat,
        &[4],
        &y,
        &u,
        &v,
    );
    assert_eq!(
        dec.decode_packet_dct(&pkt_444, 0, ColorMatrix::Bt709, ColorRange::Limited)
            .err(),
        Some(EngineError::Unsupported)
    );
}

#[test]
fn synthetic_mov_prores422_roundtrip_and_buffer_bounds() {
    let width = 176u16;
    let height = 32u16;
    let mb_width = 11usize;
    let mb_height = 2usize;
    let total_mbs = mb_width * mb_height;

    let mut luma_qmat = [4u8; 64];
    let mut chroma_qmat = [8u8; 64];
    for i in 0..64 {
        luma_qmat[i] = (4 + (i % 13)) as u8;
        chroma_qmat[i] = (8 + (i % 19)) as u8;
    }

    let mut y0 = vec![0i16; total_mbs * 4 * 64];
    let mut u0 = vec![0i16; total_mbs * 2 * 64];
    let mut v0 = vec![0i16; total_mbs * 2 * 64];
    for mb in 0..total_mbs {
        for b in 0..4 {
            let blk = &mut y0[(mb * 4 + b) * 64..];
            blk[0] = ((mb as i16) * 11 + (b as i16) * 3) * if (mb + b) % 2 == 0 { 1 } else { -1 };
            blk[PROGRESSIVE_SCAN[2 + (mb % 7)]] = (mb + b + 1) as i16;
            blk[PROGRESSIVE_SCAN[63]] = -5;
        }
        for b in 0..2 {
            let ublk = &mut u0[(mb * 2 + b) * 64..];
            let vblk = &mut v0[(mb * 2 + b) * 64..];
            ublk[0] = 20 + mb as i16;
            vblk[0] = -(15 + mb as i16);
            ublk[PROGRESSIVE_SCAN[5]] = 3;
            vblk[PROGRESSIVE_SCAN[9]] = -4;
        }
    }

    let mut y1 = y0.clone();
    y1[0] = 321;
    let pkt0 = build_synthetic_prores_packet(
        width,
        height,
        3,
        2,
        1,
        &luma_qmat,
        &chroma_qmat,
        &[4, 64, 128, 129, 160, 224],
        &y0,
        &u0,
        &v0,
    );
    let pkt1 = build_synthetic_prores_packet(
        width,
        height,
        3,
        2,
        1,
        &luma_qmat,
        &chroma_qmat,
        &[8, 16, 32, 64, 128, 130],
        &y1,
        &u0,
        &v0,
    );

    let mov_bytes = build_synthetic_prores_mov(width, height, &[pkt0.clone(), pkt1.clone()]);
    let path = temp_mov_path("roundtrip");
    fs::write(&path, &mov_bytes).expect("write temp mov");

    let mov = NativeMovDemuxer::open(&path).expect("open synthetic mov");
    let info = mov.probe().expect("probe");
    assert_eq!(info.width, 176);
    assert_eq!(info.height, 32);
    assert_eq!(info.video_frame_count, 2);
    assert_eq!(info.video_codec, CodecKind::ProRes422Hq);
    assert_eq!(info.color_matrix, ColorMatrix::Bt709);
    assert_eq!(info.color_range, ColorRange::Limited);
    assert_eq!(info.fps_num, 24);
    assert_eq!(info.fps_den, 1);
    assert_eq!(info.has_video, 1);
    assert_eq!(info.has_audio, 0);

    let s0 = mov.get_sample_info(0).expect("sample 0");
    let s1 = mov.get_sample_info(1).expect("sample 1");
    assert_eq!(s0.pts_ticks, 0);
    assert_eq!(s1.pts_ticks, 25_000);
    assert_eq!(mov.seek_pts(24_999).expect("seek").sample_index, 0);
    assert_eq!(mov.seek_pts(25_000).expect("seek").sample_index, 1);

    // Out-of-range sample index and undersized buffer checks
    assert_eq!(mov.get_sample_info(99).err(), Some(EngineError::InvalidArg));
    assert_eq!(mov.read_sample(99).err(), Some(EngineError::InvalidArg));
    let mut tiny = [0u8; 4];
    assert_eq!(
        mov.read_sample_into(0, &mut tiny).err(),
        Some(EngineError::InvalidArg)
    );
    // Verify C ABI sets *out_bytes to required sample size on undersized / NULL buffer
    unsafe {
        let c_path = CString::new(path.to_str().unwrap()).unwrap();
        let mut raw_mov: *mut sys::NleNativeMovHandle = ptr::null_mut();
        assert_eq!(
            sys::nle_mov_open(c_path.as_ptr(), &mut raw_mov),
            sys::NleStatus::Ok
        );
        let mut req_bytes = 0usize;
        assert_eq!(
            sys::nle_mov_read_sample(raw_mov, 0, ptr::null_mut(), 0, &mut req_bytes),
            sys::NleStatus::ErrInvalidArg
        );
        assert_eq!(req_bytes, pkt0.len());
        req_bytes = 0;
        assert_eq!(
            sys::nle_mov_read_sample(raw_mov, 0, tiny.as_mut_ptr(), tiny.len(), &mut req_bytes),
            sys::NleStatus::ErrInvalidArg
        );
        assert_eq!(req_bytes, pkt0.len());
        sys::nle_mov_close(raw_mov);
    }

    assert_eq!(mov.read_sample(0).expect("read 0"), pkt0);
    assert_eq!(mov.read_sample(1).expect("read 1"), pkt1);

    let dec = ProResDecoder::new(4).expect("decoder");

    // Extract frame 0 via index
    let f0 = mov.extract_prores_dct_frame(&dec, 0).expect("extract f0");
    assert_eq!(f0.info().width, 176);
    assert_eq!(f0.info().height, 32);
    assert_eq!(f0.info().mb_width, 11);
    assert_eq!(f0.info().mb_height, 2);
    assert_eq!(f0.info().slice_mb_width, 8);
    assert_eq!(f0.info().slice_count, 6);
    assert_eq!(f0.info().pts_ticks, 0);
    assert_eq!(f0.y_blocks(), y0.as_slice());
    assert_eq!(f0.u_blocks(), u0.as_slice());
    assert_eq!(f0.v_blocks(), v0.as_slice());
    assert_eq!(f0.y_blocks_bytes().len(), f0.y_blocks().len() * 2);
    assert_eq!(f0.u_blocks_bytes().len(), f0.u_blocks().len() * 2);
    assert_eq!(f0.v_blocks_bytes().len(), f0.v_blocks().len() * 2);
    assert_eq!(f0.slice_qscales(), &[4, 64, 128, 132, 256, 512]);
    assert_eq!(f0.mb_qscales().len(), total_mbs);
    assert_eq!(f0.luma_qmat(), &luma_qmat);
    assert_eq!(f0.chroma_qmat(), &chroma_qmat);

    // Extract frame 1 via PTS
    let f1 = mov
        .extract_prores_dct_at_pts(&dec, 25_000)
        .expect("extract f1 at pts");
    assert_eq!(f1.info().pts_ticks, 25_000);
    assert_eq!(f1.y_blocks(), y1.as_slice());
    assert_eq!(f1.slice_qscales(), &[8, 16, 32, 64, 128, 136]);

    // Direct packet decode roundtrip
    let f0_direct = dec
        .decode_packet_dct(&pkt0, 777, ColorMatrix::Bt601, ColorRange::Full)
        .expect("decode packet direct");
    assert_eq!(f0_direct.info().pts_ticks, 777);
    assert_eq!(f0_direct.info().color_matrix, ColorMatrix::Bt709);
    assert_eq!(f0_direct.info().color_range, ColorRange::Full);
    assert_eq!(f0_direct.y_blocks(), y0.as_slice());

    let _ = fs::remove_file(&path);
}

#[test]
fn real_4k_prores_mov_fixture_if_present() {
    let fixture = Path::new(r"D:\ysjfvpa\4k59.94fps.mov");
    if !fixture.exists() {
        return;
    }

    let mov = NativeMovDemuxer::open(fixture).expect("open 4k fixture");
    let info = mov.probe().expect("probe 4k fixture");
    assert_eq!(info.width, 3840);
    assert_eq!(info.height, 2160);
    assert_eq!(info.color_matrix, ColorMatrix::Bt709);
    assert_eq!(info.color_range, ColorRange::Limited);
    assert!(info.video_frame_count > 100);

    let dec = ProResDecoder::new(0).expect("auto decoder");
    let frame = mov
        .extract_prores_dct_frame(&dec, 0)
        .expect("extract frame 0");
    assert_eq!(frame.info().width, 3840);
    assert_eq!(frame.info().height, 2160);
    assert_eq!(frame.info().mb_width, 240);
    assert_eq!(frame.info().mb_height, 135);
    assert_eq!(frame.y_blocks().len(), 240 * 135 * 4 * 64);
    assert_eq!(frame.u_blocks().len(), 240 * 135 * 2 * 64);
    assert_eq!(frame.v_blocks().len(), 240 * 135 * 2 * 64);
    assert_eq!(frame.y_blocks_bytes().len(), frame.y_blocks().len() * 2);
    assert_eq!(frame.u_blocks_bytes().len(), frame.u_blocks().len() * 2);
    assert_eq!(frame.v_blocks_bytes().len(), frame.v_blocks().len() * 2);
    assert_eq!(frame.mb_qscales().len(), 240 * 135);
    assert!(!frame.slice_qscales().is_empty());
    assert!(frame.y_blocks().iter().any(|&c| c != 0));
    assert!(frame.slice_qscales().iter().all(|&q| (1..=512).contains(&q)));
}
