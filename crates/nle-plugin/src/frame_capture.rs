//! Pure-Rust RGBA8 -> PNG & Base64 frame capture encoder (RFC 1951 stored DEFLATE + RFC 4648 Base64).
//!
//! Uses only `std` + `thiserror` with zero external image/compression crates so the release
//! bundle remains strictly within the `< 400MB` footprint budget.

use thiserror::Error;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const DEFLATE_MAX_STORED_BLOCK: usize = 65_535;
const ADLER32_MOD: u32 = 65_521;
const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FrameEncodeError {
    #[error("image dimensions must be non-zero (got {width}x{height})")]
    InvalidDimensions { width: u32, height: u32 },
    #[error("image byte size overflow for {width}x{height} RGBA8")]
    DimensionOverflow { width: u32, height: u32 },
    #[error("RGBA8 buffer length mismatch: expected {expected} bytes, got {actual}")]
    BufferLengthMismatch { expected: usize, actual: usize },
}

/// Encodes raw tightly-packed RGBA8 pixels into a valid PNG byte stream using uncompressed
/// zlib/stored-DEFLATE blocks (RFC 1951 `BTYPE=00`) split into chunks of at most 65,535 bytes.
pub fn encode_rgba8_to_png_bytes(
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<Vec<u8>, FrameEncodeError> {
    if width == 0 || height == 0 {
        return Err(FrameEncodeError::InvalidDimensions { width, height });
    }

    let w = usize::try_from(width)
        .map_err(|_| FrameEncodeError::DimensionOverflow { width, height })?;
    let h = usize::try_from(height)
        .map_err(|_| FrameEncodeError::DimensionOverflow { width, height })?;

    let row_bytes = w
        .checked_mul(4)
        .ok_or(FrameEncodeError::DimensionOverflow { width, height })?;
    let expected_rgba_len = row_bytes
        .checked_mul(h)
        .ok_or(FrameEncodeError::DimensionOverflow { width, height })?;

    if rgba.len() != expected_rgba_len {
        return Err(FrameEncodeError::BufferLengthMismatch {
            expected: expected_rgba_len,
            actual: rgba.len(),
        });
    }

    let scanline_bytes = row_bytes
        .checked_add(1)
        .ok_or(FrameEncodeError::DimensionOverflow { width, height })?;
    let filtered_len = scanline_bytes
        .checked_mul(h)
        .ok_or(FrameEncodeError::DimensionOverflow { width, height })?;

    let mut filtered = Vec::with_capacity(filtered_len);
    for row in rgba.chunks_exact(row_bytes) {
        filtered.push(0u8); // PNG filter type 0 (None)
        filtered.extend_from_slice(row);
    }

    let num_blocks = filtered_len.div_ceil(DEFLATE_MAX_STORED_BLOCK);
    let block_overhead = num_blocks
        .checked_mul(5)
        .ok_or(FrameEncodeError::DimensionOverflow { width, height })?;
    // zlib header (2) + stored DEFLATE blocks (5 * num_blocks + filtered_len) + Adler32 (4)
    let idat_len = 2usize
        .checked_add(block_overhead)
        .and_then(|n| n.checked_add(filtered_len))
        .and_then(|n| n.checked_add(4))
        .ok_or(FrameEncodeError::DimensionOverflow { width, height })?;

    if idat_len > i32::MAX as usize {
        return Err(FrameEncodeError::DimensionOverflow { width, height });
    }

    let mut idat_payload = Vec::with_capacity(idat_len);
    // Zlib header: CM=8 (DEFLATE), CINFO=7 (32K window), FCHECK=1 -> (0x78 * 256 + 0x01) % 31 == 0
    idat_payload.push(0x78);
    idat_payload.push(0x01);

    let mut offset = 0usize;
    while offset < filtered.len() {
        let remaining = filtered.len() - offset;
        let block_len = remaining.min(DEFLATE_MAX_STORED_BLOCK);
        let is_final = (offset + block_len) == filtered.len();

        // BFINAL (bit 0) + BTYPE=00 (bits 1..2)
        idat_payload.push(if is_final { 0x01 } else { 0x00 });
        let len_u16 = block_len as u16;
        let nlen_u16 = !len_u16;
        idat_payload.extend_from_slice(&len_u16.to_le_bytes());
        idat_payload.extend_from_slice(&nlen_u16.to_le_bytes());
        idat_payload.extend_from_slice(&filtered[offset..offset + block_len]);

        offset += block_len;
    }

    let adler = adler32(&filtered);
    idat_payload.extend_from_slice(&adler.to_be_bytes());

    // Signature (8) + IHDR chunk (25) + IDAT chunk (12 + idat_len) + IEND chunk (12)
    let total_png_len = 8 + 25 + 12 + idat_payload.len() + 12;
    let mut png = Vec::with_capacity(total_png_len);
    png.extend_from_slice(&PNG_SIGNATURE);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // color type: RGBA
    ihdr[10] = 0; // compression method
    ihdr[11] = 0; // filter method
    ihdr[12] = 0; // interlace method: None
    write_png_chunk(&mut png, *b"IHDR", &ihdr);
    write_png_chunk(&mut png, *b"IDAT", &idat_payload);
    write_png_chunk(&mut png, *b"IEND", &[]);

    Ok(png)
}

/// Encodes arbitrary bytes into standard RFC 4648 Base64 with `=` padding.
pub fn encode_base64(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }

    let out_len = bytes.len().div_ceil(3) * 4;
    let mut out = String::with_capacity(out_len);

    let mut chunks = bytes.chunks_exact(3);
    for chunk in &mut chunks {
        let n = ((chunk[0] as usize) << 16) | ((chunk[1] as usize) << 8) | (chunk[2] as usize);
        out.push(BASE64_ALPHABET[(n >> 18) & 0x3F] as char);
        out.push(BASE64_ALPHABET[(n >> 12) & 0x3F] as char);
        out.push(BASE64_ALPHABET[(n >> 6) & 0x3F] as char);
        out.push(BASE64_ALPHABET[n & 0x3F] as char);
    }

    match chunks.remainder() {
        [b0] => {
            let n = (*b0 as usize) << 16;
            out.push(BASE64_ALPHABET[(n >> 18) & 0x3F] as char);
            out.push(BASE64_ALPHABET[(n >> 12) & 0x3F] as char);
            out.push('=');
            out.push('=');
        }
        [b0, b1] => {
            let n = ((*b0 as usize) << 16) | ((*b1 as usize) << 8);
            out.push(BASE64_ALPHABET[(n >> 18) & 0x3F] as char);
            out.push(BASE64_ALPHABET[(n >> 12) & 0x3F] as char);
            out.push(BASE64_ALPHABET[(n >> 6) & 0x3F] as char);
            out.push('=');
        }
        _ => {}
    }

    out
}

/// Encodes RGBA8 pixels to a Base64-encoded PNG string for AI I2V / First-Last-Frame requests.
pub fn encode_rgba8_to_base64_png(
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<String, FrameEncodeError> {
    let png_bytes = encode_rgba8_to_png_bytes(rgba, width, height)?;
    Ok(encode_base64(&png_bytes))
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: [u8; 4], data: &[u8]) {
    let len = data.len() as u32;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&chunk_type);
    out.extend_from_slice(data);

    let crc = crc32_two_parts(&chunk_type, data);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32_two_parts(head: &[u8], body: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in head.iter().chain(body.iter()) {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    // 5552 is the largest n such that 255*n*(n+1)/2 + (n+1)*(65521-1) <= 2^32 - 1
    for chunk in data.chunks(5552) {
        for &b in chunk {
            s1 += b as u32;
            s2 += s1;
        }
        s1 %= ADLER32_MOD;
        s2 %= ADLER32_MOD;
    }
    (s2 << 16) | s1
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ParsedChunk<'a> {
        chunk_type: [u8; 4],
        data: &'a [u8],
        crc: u32,
    }

    fn parse_png_chunks(png: &[u8]) -> Vec<ParsedChunk<'_>> {
        assert!(png.len() >= 8, "PNG shorter than 8-byte signature");
        assert_eq!(&png[..8], &PNG_SIGNATURE, "invalid PNG magic signature");

        let mut chunks = Vec::new();
        let mut pos = 8usize;
        while pos < png.len() {
            assert!(pos + 12 <= png.len(), "truncated PNG chunk header");
            let len = u32::from_be_bytes(png[pos..pos + 4].try_into().unwrap()) as usize;
            let chunk_type: [u8; 4] = png[pos + 4..pos + 8].try_into().unwrap();
            let data_start = pos + 8;
            let data_end = data_start + len;
            assert!(data_end + 4 <= png.len(), "truncated PNG chunk data/CRC");
            let data = &png[data_start..data_end];
            let crc = u32::from_be_bytes(png[data_end..data_end + 4].try_into().unwrap());
            let computed_crc = crc32_two_parts(&chunk_type, data);
            assert_eq!(
                crc, computed_crc,
                "CRC32 mismatch on chunk {:?}",
                std::str::from_utf8(&chunk_type)
            );
            chunks.push(ParsedChunk {
                chunk_type,
                data,
                crc,
            });
            pos = data_end + 4;
        }
        chunks
    }

    #[test]
    fn base64_rfc4648_test_vectors() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foob"), "Zm9vYg==");
        assert_eq!(encode_base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(encode_base64(&[0xFF, 0x00, 0xAB]), "/wCr");
    }

    #[test]
    fn validates_dimensions_overflow_and_buffer_length() {
        assert_eq!(
            encode_rgba8_to_png_bytes(&[], 0, 10),
            Err(FrameEncodeError::InvalidDimensions {
                width: 0,
                height: 10
            })
        );
        assert_eq!(
            encode_rgba8_to_png_bytes(&[], 10, 0),
            Err(FrameEncodeError::InvalidDimensions {
                width: 10,
                height: 0
            })
        );
        assert_eq!(
            encode_rgba8_to_png_bytes(&[1, 2, 3], 1, 1),
            Err(FrameEncodeError::BufferLengthMismatch {
                expected: 4,
                actual: 3
            })
        );
        assert_eq!(
            encode_rgba8_to_png_bytes(&[], u32::MAX, u32::MAX),
            Err(FrameEncodeError::DimensionOverflow {
                width: u32::MAX,
                height: u32::MAX
            })
        );
    }

    #[test]
    fn encodes_small_rgba8_png_with_valid_chunks_and_crc() {
        // 2x2 RGBA8 test pattern
        let rgba = [
            255, 0, 0, 255, // (0,0) red
            0, 255, 0, 255, // (1,0) green
            0, 0, 255, 255, // (0,1) blue
            255, 255, 255, 128, // (1,1) semi-transparent white
        ];

        let png = encode_rgba8_to_png_bytes(&rgba, 2, 2).expect("encode 2x2 PNG");
        let chunks = parse_png_chunks(&png);
        assert_eq!(chunks.len(), 3);
        assert_eq!(&chunks[0].chunk_type, b"IHDR");
        assert_eq!(&chunks[1].chunk_type, b"IDAT");
        assert_eq!(&chunks[2].chunk_type, b"IEND");
        assert!(chunks[2].data.is_empty());

        // Verify IHDR fields
        let ihdr = chunks[0].data;
        assert_eq!(ihdr.len(), 13);
        assert_eq!(u32::from_be_bytes(ihdr[0..4].try_into().unwrap()), 2);
        assert_eq!(u32::from_be_bytes(ihdr[4..8].try_into().unwrap()), 2);
        assert_eq!(&ihdr[8..13], &[8, 6, 0, 0, 0]);

        // Verify zlib header, single stored DEFLATE block, and Adler32
        let idat = chunks[1].data;
        assert_eq!(&idat[0..2], &[0x78, 0x01]);
        assert_eq!(((idat[0] as u16) * 256 + (idat[1] as u16)) % 31, 0);
        // 2 scanlines * (1 filter + 8 pixel bytes) = 18 filtered bytes
        assert_eq!(idat[2], 0x01); // BFINAL=1, BTYPE=00
        assert_eq!(u16::from_le_bytes(idat[3..5].try_into().unwrap()), 18);
        assert_eq!(u16::from_le_bytes(idat[5..7].try_into().unwrap()), !18u16);

        let expected_filtered = [
            0, 255, 0, 0, 255, 0, 255, 0, 255, // row 0
            0, 0, 0, 255, 255, 255, 255, 255, 128, // row 1
        ];
        assert_eq!(&idat[7..25], &expected_filtered);
        let stored_adler = u32::from_be_bytes(idat[25..29].try_into().unwrap());
        assert_eq!(stored_adler, adler32(&expected_filtered));
        assert_eq!(idat.len(), 29);

        // Verify Base64 wrapper starts with PNG signature in base64 ("iVBORw0KGgo")
        let b64 = encode_rgba8_to_base64_png(&rgba, 2, 2).expect("encode base64 PNG");
        assert!(b64.starts_with("iVBORw0KGgo"));
        assert_eq!(b64, encode_base64(&png));
    }

    #[test]
    fn encodes_multiblock_frame_exceeding_65535_bytes() {
        // 256x128 RGBA8 -> (256 * 4 + 1) * 128 = 1025 * 128 = 131,200 filtered bytes
        // Expected stored DEFLATE blocks: 65,535 + 65,535 + 130 = 131,200 (3 blocks)
        let width = 256u32;
        let height = 128u32;
        let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
        for (i, byte) in rgba.iter_mut().enumerate() {
            *byte = ((i * 37) & 0xFF) as u8;
        }

        let png = encode_rgba8_to_png_bytes(&rgba, width, height).expect("encode 256x128 PNG");
        let chunks = parse_png_chunks(&png);
        assert_eq!(chunks.len(), 3);
        assert_eq!(&chunks[0].chunk_type, b"IHDR");
        assert_eq!(&chunks[1].chunk_type, b"IDAT");
        assert_eq!(&chunks[2].chunk_type, b"IEND");

        let idat = chunks[1].data;
        assert_eq!(&idat[0..2], &[0x78, 0x01]);

        let mut pos = 2usize;
        let mut block_lengths = Vec::new();
        let mut bfinal_flags = Vec::new();
        let mut reconstructed_filtered = Vec::new();

        while pos < idat.len() - 4 {
            let header = idat[pos];
            let bfinal = header & 0x01;
            let btype = (header >> 1) & 0x03;
            assert_eq!(btype, 0, "expected stored DEFLATE block (BTYPE=00)");

            let len = u16::from_le_bytes(idat[pos + 1..pos + 3].try_into().unwrap());
            let nlen = u16::from_le_bytes(idat[pos + 3..pos + 5].try_into().unwrap());
            assert_eq!(nlen, !len, "NLEN must be bitwise complement of LEN");

            let payload_start = pos + 5;
            let payload_end = payload_start + len as usize;
            assert!(
                payload_end <= idat.len() - 4,
                "DEFLATE block extends past Adler32 trailer"
            );

            reconstructed_filtered.extend_from_slice(&idat[payload_start..payload_end]);
            bfinal_flags.push(bfinal);
            block_lengths.push(len);

            pos = payload_end;
            if bfinal == 1 {
                break;
            }
        }

        assert_eq!(pos, idat.len() - 4, "blocks must end right at Adler32");
        assert_eq!(block_lengths, vec![65_535, 65_535, 130]);
        assert_eq!(bfinal_flags, vec![0, 0, 1]);
        assert_eq!(reconstructed_filtered.len(), 131_200);

        let stored_adler = u32::from_be_bytes(idat[pos..pos + 4].try_into().unwrap());
        assert_eq!(stored_adler, adler32(&reconstructed_filtered));

        // Verify reconstructed scanline filter bytes and pixel payload match input RGBA
        for (y, scanline) in reconstructed_filtered
            .chunks_exact(width as usize * 4 + 1)
            .enumerate()
        {
            assert_eq!(scanline[0], 0);
            let row_start = y * (width as usize * 4);
            let row_end = row_start + (width as usize * 4);
            assert_eq!(&scanline[1..], &rgba[row_start..row_end]);
        }

        let _ = chunks[0].crc;
    }
}
