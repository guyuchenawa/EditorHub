#include "media/native_mov_demuxer.hpp"
#include "media/prores_entropy_decoder.hpp"

#include <algorithm>
#include <array>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <memory>
#include <thread>
#include <vector>

#define CHECK(expr)                                                                 \
    do {                                                                            \
        if (!(expr)) {                                                              \
            std::fprintf(stderr, "CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, #expr); \
            std::abort();                                                           \
        }                                                                           \
    } while (false)

namespace {

using namespace nle::media;

struct Codebook {
    uint8_t k_rice;
    uint8_t k_exp;
    uint8_t switch_bits;
};

constexpr Codebook kFirstDcCodebook{5u, 6u, 0u};

constexpr std::array<Codebook, 7> kDcCodebooks = {{
    {0u, 1u, 0u},
    {1u, 2u, 0u},
    {1u, 2u, 0u},
    {2u, 3u, 1u},
    {2u, 3u, 1u},
    {3u, 4u, 0u},
    {3u, 4u, 0u},
}};

constexpr std::array<Codebook, 16> kAcRunCodebooks = {{
    {0u, 1u, 2u}, {0u, 1u, 2u},
    {0u, 1u, 1u}, {0u, 1u, 1u},
    {0u, 1u, 0u},
    {1u, 2u, 1u}, {1u, 2u, 1u}, {1u, 2u, 1u}, {1u, 2u, 1u},
    {1u, 2u, 0u}, {1u, 2u, 0u}, {1u, 2u, 0u}, {1u, 2u, 0u}, {1u, 2u, 0u}, {1u, 2u, 0u},
    {2u, 3u, 0u},
}};

constexpr std::array<Codebook, 10> kAcLevelCodebooks = {{
    {0u, 1u, 0u},
    {0u, 2u, 2u},
    {0u, 1u, 1u},
    {0u, 1u, 2u},
    {0u, 1u, 0u},
    {1u, 2u, 0u}, {1u, 2u, 0u}, {1u, 2u, 0u}, {1u, 2u, 0u},
    {2u, 3u, 0u},
}};

void push_be16(std::vector<uint8_t>& out, uint16_t v) {
    out.push_back(static_cast<uint8_t>((v >> 8) & 0xFFu));
    out.push_back(static_cast<uint8_t>(v & 0xFFu));
}

void push_be32(std::vector<uint8_t>& out, uint32_t v) {
    out.push_back(static_cast<uint8_t>((v >> 24) & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 16) & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 8) & 0xFFu));
    out.push_back(static_cast<uint8_t>(v & 0xFFu));
}

class BitWriter {
public:
    void write_bits(uint32_t val, uint32_t n) {
        for (uint32_t i = n; i > 0u; --i) {
            const uint32_t bit = (val >> (i - 1u)) & 1u;
            cur_byte_ = static_cast<uint8_t>((cur_byte_ << 1) | bit);
            ++bit_count_;
            if (bit_count_ == 8) {
                bytes_.push_back(cur_byte_);
                cur_byte_ = 0;
                bit_count_ = 0;
            }
        }
    }

    void write_codeword(const Codebook& cb, uint32_t val) {
        const uint32_t switch_limit =
            (static_cast<uint32_t>(cb.switch_bits) + 1u) << cb.k_rice;
        if (val < switch_limit) {
            const uint32_t q = val >> cb.k_rice;
            const uint32_t rem = val & ((1u << cb.k_rice) - 1u);
            write_bits(0u, q);
            write_bits(1u, 1u);
            write_bits(rem, cb.k_rice);
            return;
        }

        uint32_t adjusted = val - switch_limit;
        uint32_t m = 0u;
        for (;;) {
            const uint32_t bucket = 1u << (m + cb.k_exp);
            if (adjusted < bucket) {
                break;
            }
            adjusted -= bucket;
            ++m;
        }
        const uint32_t q = static_cast<uint32_t>(cb.switch_bits) + 1u + m;
        write_bits(0u, q);
        write_bits(1u, 1u);
        write_bits(adjusted, m + cb.k_exp);
    }

    std::vector<uint8_t> finish() {
        if (bit_count_ > 0) {
            cur_byte_ <<= (8 - bit_count_);
            bytes_.push_back(cur_byte_);
            cur_byte_ = 0;
            bit_count_ = 0;
        }
        return bytes_;
    }

private:
    std::vector<uint8_t> bytes_;
    uint8_t cur_byte_ = 0;
    int bit_count_ = 0;
};

std::vector<uint8_t> encode_plane_coefficients(
    const int16_t* blocks,
    uint32_t n_blocks
) {
    BitWriter bw;

    // Block 0 DC: map signed int32_t -> u0 via zig-zag (0->0, -1->1, +1->2, -2->3, +2->4)
    const int32_t dc0 = blocks[0];
    const uint32_t u0 = (dc0 >= 0)
        ? static_cast<uint32_t>(dc0 * 2)
        : static_cast<uint32_t>((-dc0) * 2 - 1);
    bw.write_codeword(kFirstDcCodebook, u0);

    int32_t prev_dc = dc0;
    uint32_t sign = 0u;
    uint32_t prev_u = 5u;

    for (uint32_t b = 1u; b < n_blocks; ++b) {
        const int32_t dc = blocks[static_cast<size_t>(b) * 64u];
        const int32_t diff = dc - prev_dc;
        prev_dc = dc;

        uint32_t u = 0u;
        if (diff != 0) {
            const uint32_t abs_diff = static_cast<uint32_t>(diff < 0 ? -diff : diff);
            const uint32_t diff_sign = (diff < 0) ? 1u : 0u;
            if (diff_sign == sign) {
                // Same sign -> odd u: 1, 3, 5, ...
                u = abs_diff * 2u - 1u;
            } else {
                // Opposite sign -> even u: 2, 4, 6, ... and flip sign
                u = abs_diff * 2u;
                sign ^= 1u;
            }
        }
        bw.write_codeword(kDcCodebooks[std::min(prev_u, 6u)], u);
        prev_u = u;
    }

    // AC coefficients in block-interleaved scan order
    uint32_t prev_pos = n_blocks - 1u;
    uint32_t prev_run = 4u;
    uint32_t prev_level = 2u;
    const uint32_t max_pos = 64u * n_blocks;

    for (uint32_t pos = n_blocks; pos < max_pos; ++pos) {
        const uint32_t block_idx = pos % n_blocks;
        const uint32_t scan_idx = pos / n_blocks;
        const uint32_t raster_idx = kProResProgressiveScan[scan_idx];
        const int16_t coeff = blocks[static_cast<size_t>(block_idx) * 64u + raster_idx];
        if (coeff == 0) {
            continue;
        }

        const uint32_t run = pos - prev_pos - 1u;
        prev_pos = pos;
        const uint32_t abs_coeff = static_cast<uint32_t>(coeff < 0 ? -coeff : coeff);
        const uint32_t lev_m1 = abs_coeff - 1u;
        const uint32_t sign_bit = (coeff < 0) ? 1u : 0u;

        bw.write_codeword(kAcRunCodebooks[std::min(prev_run, 15u)], run);
        bw.write_codeword(kAcLevelCodebooks[std::min(prev_level, 9u)], lev_m1);
        bw.write_bits(sign_bit, 1u);

        prev_run = run;
        prev_level = abs_coeff;
    }

    return bw.finish();
}

struct SyntheticSliceSpec {
    uint8_t raw_qscale = 4;
    bool use_8byte_hdr = false;
    uint32_t mb_idx_start = 0;
    uint32_t slice_mbs = 1;
};

std::vector<uint8_t> build_synthetic_prores_frame(
    uint16_t width,
    uint16_t height,
    uint8_t log2_slice_mb_w,
    uint8_t chroma_format,
    uint8_t flags_byte_extra,
    uint8_t matrix_coeff,
    uint8_t qmat_flags,
    const std::array<uint8_t, 64>& luma_qmat,
    const std::array<uint8_t, 64>& chroma_qmat,
    const std::vector<uint8_t>& slice_raw_qscales,
    const std::vector<int16_t>& y_blocks,
    const std::vector<int16_t>& u_blocks,
    const std::vector<int16_t>& v_blocks,
    bool use_8byte_slice_hdr = false
) {
    const uint32_t mb_width = (static_cast<uint32_t>(width) + 15u) / 16u;
    const uint32_t mb_height = (static_cast<uint32_t>(height) + 15u) / 16u;
    const uint32_t slice_mb_width = 1u << log2_slice_mb_w;

    std::vector<SyntheticSliceSpec> specs;
    for (uint32_t mb_y = 0u; mb_y < mb_height; ++mb_y) {
        uint32_t mb_x = 0u;
        uint32_t rem = mb_width;
        uint32_t step = slice_mb_width;
        while (rem > 0u) {
            while (step > rem) {
                step >>= 1u;
            }
            SyntheticSliceSpec sp;
            sp.raw_qscale = slice_raw_qscales[specs.size() % slice_raw_qscales.size()];
            sp.use_8byte_hdr = use_8byte_slice_hdr;
            sp.mb_idx_start = mb_y * mb_width + mb_x;
            sp.slice_mbs = step;
            specs.push_back(sp);
            mb_x += step;
            rem -= step;
        }
    }

    std::vector<std::vector<uint8_t>> encoded_slices;
    encoded_slices.reserve(specs.size());
    uint32_t total_slice_bytes = 0u;

    for (const auto& sp : specs) {
        const auto y_bytes = encode_plane_coefficients(
            y_blocks.data() + static_cast<size_t>(sp.mb_idx_start) * 4u * 64u,
            4u * sp.slice_mbs
        );
        const auto u_bytes = encode_plane_coefficients(
            u_blocks.data() + static_cast<size_t>(sp.mb_idx_start) * 2u * 64u,
            2u * sp.slice_mbs
        );
        const auto v_bytes = encode_plane_coefficients(
            v_blocks.data() + static_cast<size_t>(sp.mb_idx_start) * 2u * 64u,
            2u * sp.slice_mbs
        );

        std::vector<uint8_t> sl;
        const uint8_t hdr_size = sp.use_8byte_hdr ? 8u : 6u;
        sl.push_back(static_cast<uint8_t>(hdr_size << 3));
        sl.push_back(sp.raw_qscale);
        push_be16(sl, static_cast<uint16_t>(y_bytes.size()));
        push_be16(sl, static_cast<uint16_t>(u_bytes.size()));
        if (sp.use_8byte_hdr) {
            push_be16(sl, static_cast<uint16_t>(v_bytes.size()));
        }
        sl.insert(sl.end(), y_bytes.begin(), y_bytes.end());
        sl.insert(sl.end(), u_bytes.begin(), u_bytes.end());
        sl.insert(sl.end(), v_bytes.begin(), v_bytes.end());

        total_slice_bytes += static_cast<uint32_t>(sl.size());
        encoded_slices.push_back(std::move(sl));
    }

    uint16_t hdr_size = 20u;
    if ((qmat_flags & 0x02u) != 0u) {
        hdr_size += 64u;
    }
    if ((qmat_flags & 0x01u) != 0u) {
        hdr_size += 64u;
    }

    const uint32_t pic_hdr_size = 8u;
    const uint32_t slice_table_size = static_cast<uint32_t>(specs.size()) * 2u;
    const uint32_t pic_data_size = pic_hdr_size + slice_table_size + total_slice_bytes;
    const uint32_t frame_size = 8u + hdr_size + pic_data_size;

    std::vector<uint8_t> frame;
    frame.reserve(frame_size);

    // Container
    push_be32(frame, frame_size);
    frame.push_back('i');
    frame.push_back('c');
    frame.push_back('p');
    frame.push_back('f');

    // Frame header
    push_be16(frame, hdr_size);
    push_be16(frame, 0u); // version
    frame.push_back('n');
    frame.push_back('l');
    frame.push_back('e');
    frame.push_back('0');
    push_be16(frame, width);
    push_be16(frame, height);
    frame.push_back(static_cast<uint8_t>(((chroma_format & 0x03u) << 6) | flags_byte_extra));
    frame.push_back(0u); // reserved
    frame.push_back(1u); // primaries
    frame.push_back(1u); // transfer
    frame.push_back(matrix_coeff);
    frame.push_back(0x30u); // source format
    frame.push_back(0u);    // reserved
    frame.push_back(qmat_flags);
    if ((qmat_flags & 0x02u) != 0u) {
        frame.insert(frame.end(), luma_qmat.begin(), luma_qmat.end());
    }
    if ((qmat_flags & 0x01u) != 0u) {
        frame.insert(frame.end(), chroma_qmat.begin(), chroma_qmat.end());
    }

    // Picture header
    frame.push_back(static_cast<uint8_t>(pic_hdr_size << 3));
    push_be32(frame, pic_data_size);
    push_be16(frame, static_cast<uint16_t>(specs.size()));
    frame.push_back(static_cast<uint8_t>((log2_slice_mb_w & 0x0Fu) << 4));

    // Slice size table
    for (const auto& sl : encoded_slices) {
        push_be16(frame, static_cast<uint16_t>(sl.size()));
    }
    // Slice payloads
    for (const auto& sl : encoded_slices) {
        frame.insert(frame.end(), sl.begin(), sl.end());
    }

    return frame;
}

void test_synthetic_rice_expgolomb_zigzag_and_qscale() {
    // 176x32 -> mb_width = 11, mb_height = 2, total_mbs = 22
    // With slice_mb_width = 8 (log2 = 3), greedy row decomposition = [8, 2, 1] -> 3 * 2 = 6 slices!
    constexpr uint16_t kWidth = 176u;
    constexpr uint16_t kHeight = 32u;
    constexpr uint32_t kMbW = 11u;
    constexpr uint32_t kMbH = 2u;
    constexpr uint32_t kTotalMbs = kMbW * kMbH;

    std::vector<int16_t> expected_y(kTotalMbs * 4u * 64u, 0);
    std::vector<int16_t> expected_u(kTotalMbs * 2u * 64u, 0);
    std::vector<int16_t> expected_v(kTotalMbs * 2u * 64u, 0);

    // Populate diverse DC (large Exp-Golomb & small Rice, pos/neg sign flips) and AC (zig-zag scan)
    for (uint32_t mb = 0u; mb < kTotalMbs; ++mb) {
        for (uint32_t b = 0u; b < 4u; ++b) {
            int16_t* blk = expected_y.data() + (mb * 4u + b) * 64u;
            // Alternate signs and large/small jumps to hit both Rice and Exp-Golomb DC codewords
            const int32_t sign = ((mb + b) % 2u == 0u) ? 1 : -1;
            blk[0] = static_cast<int16_t>(sign * (15 + static_cast<int32_t>(mb * 19u + b * 7u)));
            // Place AC coefficients at various scan indices (1..63) to verify kProResProgressiveScan
            const uint32_t scan1 = 1u + ((mb + b) % 12u);
            const uint32_t scan2 = 25u + ((mb * 3u + b) % 30u);
            const uint32_t scan3 = 63u;
            blk[kProResProgressiveScan[scan1]] = static_cast<int16_t>(sign * static_cast<int32_t>(1 + b + mb));
            blk[kProResProgressiveScan[scan2]] = static_cast<int16_t>(-sign * static_cast<int32_t>(40 + mb * 3u));
            blk[kProResProgressiveScan[scan3]] = static_cast<int16_t>(sign * 3);
        }
        for (uint32_t b = 0u; b < 2u; ++b) {
            int16_t* ublk = expected_u.data() + (mb * 2u + b) * 64u;
            int16_t* vblk = expected_v.data() + (mb * 2u + b) * 64u;
            ublk[0] = static_cast<int16_t>((mb % 2u == 0u ? 1 : -1) * static_cast<int32_t>(30 + mb * 5u + b));
            vblk[0] = static_cast<int16_t>((b == 0u ? -1 : 1) * static_cast<int32_t>(120 + mb * 11u));
            ublk[kProResProgressiveScan[4 + (mb % 8u)]] = static_cast<int16_t>(mb + 2);
            vblk[kProResProgressiveScan[17 + (mb % 15u)]] = static_cast<int16_t>(-static_cast<int32_t>(mb + 5));
        }
    }

    std::array<uint8_t, 64> custom_luma_qmat{};
    std::array<uint8_t, 64> custom_chroma_qmat{};
    for (size_t i = 0u; i < 64u; ++i) {
        custom_luma_qmat[i] = static_cast<uint8_t>(4u + (i % 17u));
        custom_chroma_qmat[i] = static_cast<uint8_t>(8u + (i % 23u));
    }

    // Mix raw_qscale <= 128 and > 128 across the 6 slices:
    // 1->1, 64->64, 128->128, 129->(129-96)<<2=132, 160->(160-96)<<2=256, 224->(224-96)<<2=512
    const std::vector<uint8_t> raw_qscales = {1u, 64u, 128u, 129u, 160u, 224u};
    const std::array<uint16_t, 6> expected_qscales = {1u, 64u, 128u, 132u, 256u, 512u};

    const auto pkt = build_synthetic_prores_frame(
        kWidth,
        kHeight,
        3u, // slice_mb_width = 8
        2u, // 4:2:2
        0u, // progressive
        6u, // BT.601
        0x03u, // both custom qmats
        custom_luma_qmat,
        custom_chroma_qmat,
        raw_qscales,
        expected_y,
        expected_u,
        expected_v,
        true // 8-byte slice header
    );

    ProResEntropyDecoder dec1(1);
    ProResEntropyDecoder dec4(4);
    CHECK(dec1.worker_threads() == 1u);
    CHECK(dec4.worker_threads() == 4u);

    ProResDctFrame f1;
    ProResDctFrame f4;
    CHECK(dec1.decode_packet(pkt.data(), pkt.size(), 12345, MovColorMatrix::Bt709, MovColorRange::Limited, f1) == NLE_OK);
    CHECK(dec4.decode_packet(pkt.data(), pkt.size(), 12345, MovColorMatrix::Bt709, MovColorRange::Limited, f4) == NLE_OK);

    CHECK(f1.width == kWidth);
    CHECK(f1.height == kHeight);
    CHECK(f1.mb_width == kMbW);
    CHECK(f1.mb_height == kMbH);
    CHECK(f1.slice_mb_width == 8u);
    CHECK(f1.slice_count == 6u);
    CHECK(f1.color_matrix == MovColorMatrix::Bt601);
    CHECK(f1.color_range == MovColorRange::Limited);
    CHECK(f1.pts_ticks == 12345);
    CHECK(f1.luma_qmat == custom_luma_qmat);
    CHECK(f1.chroma_qmat == custom_chroma_qmat);
    CHECK(f1.slice_qscales.size() == 6u);
    for (size_t s = 0u; s < 6u; ++s) {
        CHECK(f1.slice_qscales[s] == expected_qscales[s]);
    }
    // Check mb_qscales for row 0 ([8, 2, 1] -> slices 0, 1, 2) and row 1 (slices 3, 4, 5)
    CHECK(f1.mb_qscales.size() == kTotalMbs);
    for (size_t i = 0u; i < 8u; ++i) CHECK(f1.mb_qscales[i] == 1u);
    for (size_t i = 8u; i < 10u; ++i) CHECK(f1.mb_qscales[i] == 64u);
    CHECK(f1.mb_qscales[10] == 128u);
    for (size_t i = 11u; i < 19u; ++i) CHECK(f1.mb_qscales[i] == 132u);
    for (size_t i = 19u; i < 21u; ++i) CHECK(f1.mb_qscales[i] == 256u);
    CHECK(f1.mb_qscales[21] == 512u);

    CHECK(f1.y_blocks == expected_y);
    CHECK(f1.u_blocks == expected_u);
    CHECK(f1.v_blocks == expected_v);

    // Bit-identical multi-threaded output
    CHECK(f4.y_blocks == f1.y_blocks);
    CHECK(f4.u_blocks == f1.u_blocks);
    CHECK(f4.v_blocks == f1.v_blocks);
    CHECK(f4.slice_qscales == f1.slice_qscales);
    CHECK(f4.mb_qscales == f1.mb_qscales);

    // Test default qmats (qmat_flags = 0x00) + 6-byte slice header + BT.2020 + Full range fallback
    std::array<uint8_t, 64> all_fours{};
    all_fours.fill(4u);
    const auto pkt_default_qmat = build_synthetic_prores_frame(
        kWidth,
        kHeight,
        2u, // slice_mb_width = 4 -> [4, 4, 2, 1] per row -> 8 slices
        2u,
        0u,
        9u, // BT.2020
        0x00u,
        all_fours,
        all_fours,
        raw_qscales,
        expected_y,
        expected_u,
        expected_v,
        false
    );
    ProResDctFrame f_def;
    CHECK(dec4.decode_packet(pkt_default_qmat.data(), pkt_default_qmat.size(), 99, MovColorMatrix::Bt601, MovColorRange::Full, f_def) == NLE_OK);
    CHECK(f_def.slice_count == 8u);
    CHECK(f_def.slice_mb_width == 4u);
    CHECK(f_def.color_matrix == MovColorMatrix::Bt2020);
    CHECK(f_def.color_range == MovColorRange::Full);
    CHECK(f_def.luma_qmat == all_fours);
    CHECK(f_def.chroma_qmat == all_fours);
    CHECK(f_def.y_blocks == expected_y);
    CHECK(f_def.u_blocks == expected_u);
    CHECK(f_def.v_blocks == expected_v);
}

void test_malformed_and_unsupported_inputs() {
    ProResEntropyDecoder dec(2);
    ProResDctFrame frame;

    // 1. Null / zero-length args
    CHECK(dec.decode_packet(nullptr, 100, 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_INVALID_ARG);
    const uint8_t dummy = 0;
    CHECK(dec.decode_packet(&dummy, 0, 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_INVALID_ARG);
    CHECK(dec.decode_packet(&dummy, 1, 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_DECODE);

    // Base valid 32x16 (2x1 MBs, 1 slice) frame for targeted corruption tests
    std::vector<int16_t> y(2u * 4u * 64u, 0);
    std::vector<int16_t> u(2u * 2u * 64u, 0);
    std::vector<int16_t> v(2u * 2u * 64u, 0);
    y[0] = 42;
    y[kProResProgressiveScan[3]] = -7;
    std::array<uint8_t, 64> qmat{};
    qmat.fill(4u);

    const auto valid = build_synthetic_prores_frame(
        32u, 16u, 3u, 2u, 0u, 1u, 0x03u, qmat, qmat, {4u}, y, u, v
    );
    CHECK(dec.decode_packet(valid.data(), valid.size(), 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_OK);

    // 2. Bad 'icpf' magic
    {
        auto bad = valid;
        bad[4] = 'x';
        CHECK(dec.decode_packet(bad.data(), bad.size(), 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_DECODE);
    }

    // 3. chroma_format != 2 (4:4:4 -> chroma_format = 3) -> UNSUPPORTED
    {
        auto bad = build_synthetic_prores_frame(
            32u, 16u, 3u, 3u, 0u, 1u, 0x00u, qmat, qmat, {4u}, y, u, v
        );
        CHECK(dec.decode_packet(bad.data(), bad.size(), 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_UNSUPPORTED);
    }

    // 4. interlace_mode != 0 (both RDD36 bits 3..2 and SPEC bits 5..4) -> UNSUPPORTED
    {
        auto bad1 = build_synthetic_prores_frame(
            32u, 16u, 3u, 2u, 0x04u, 1u, 0x00u, qmat, qmat, {4u}, y, u, v
        );
        CHECK(dec.decode_packet(bad1.data(), bad1.size(), 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_UNSUPPORTED);

        auto bad2 = build_synthetic_prores_frame(
            32u, 16u, 3u, 2u, 0x10u, 1u, 0x00u, qmat, qmat, {4u}, y, u, v
        );
        CHECK(dec.decode_packet(bad2.data(), bad2.size(), 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_UNSUPPORTED);
    }

    // 5. qmat[i] == 0 in luma and in chroma -> DECODE error
    {
        auto bad_luma_qmat = qmat;
        bad_luma_qmat[17] = 0u;
        auto bad = build_synthetic_prores_frame(
            32u, 16u, 3u, 2u, 0u, 1u, 0x03u, bad_luma_qmat, qmat, {4u}, y, u, v
        );
        CHECK(dec.decode_packet(bad.data(), bad.size(), 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_DECODE);

        auto bad_chroma_qmat = qmat;
        bad_chroma_qmat[63] = 0u;
        auto bad_c = build_synthetic_prores_frame(
            32u, 16u, 3u, 2u, 0u, 1u, 0x03u, qmat, bad_chroma_qmat, {4u}, y, u, v
        );
        CHECK(dec.decode_packet(bad_c.data(), bad_c.size(), 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_DECODE);
    }

    // 6. raw_qscale == 0 and raw_qscale == 225 -> DECODE error
    {
        auto bad_q0 = build_synthetic_prores_frame(
            32u, 16u, 3u, 2u, 0u, 1u, 0x00u, qmat, qmat, {0u}, y, u, v
        );
        CHECK(dec.decode_packet(bad_q0.data(), bad_q0.size(), 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_DECODE);

        auto bad_q225 = build_synthetic_prores_frame(
            32u, 16u, 3u, 2u, 0u, 1u, 0x00u, qmat, qmat, {225u}, y, u, v
        );
        CHECK(dec.decode_packet(bad_q225.data(), bad_q225.size(), 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_DECODE);
    }

    // 7. Mismatched slice_count
    {
        auto bad = valid;
        const size_t pic_off = 8u + 148u;
        bad[pic_off + 5] = 0u;
        bad[pic_off + 6] = 2u; // expects 1, claims 2
        CHECK(dec.decode_packet(bad.data(), bad.size(), 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_DECODE);
    }

    // 8. Truncated packet / truncated slice offset
    {
        CHECK(dec.decode_packet(valid.data(), valid.size() - 1u, 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_DECODE);
        auto bad = valid;
        const size_t slice_tbl_off = 8u + 148u + 8u;
        bad[slice_tbl_off] = 0x7Fu;
        bad[slice_tbl_off + 1] = 0xFFu; // way past end
        CHECK(dec.decode_packet(bad.data(), bad.size(), 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_DECODE);
    }

    // 9. Invalid log2_slice_mb_wh (width log2 > 3 or height log2 != 0)
    {
        auto bad = valid;
        const size_t pic_off = 8u + 148u;
        bad[pic_off + 7] = 0x40u; // log2_w = 4 > 3
        CHECK(dec.decode_packet(bad.data(), bad.size(), 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_DECODE);

        bad[pic_off + 7] = 0x31u; // log2_h = 1 != 0
        CHECK(dec.decode_packet(bad.data(), bad.size(), 0, MovColorMatrix::Bt709, MovColorRange::Limited, frame) == NLE_ERR_DECODE);
    }
}

void test_slice_trailing_zero_padding() {
    // Regression: SMPTE RDD 44 / CBR-padded ProRes slices may end with >= 4 trailing zero bytes
    // (>= 31 zero bits). BitReader::decode_codeword must treat all-zero tail as EofZeros, not Error.
    std::vector<int16_t> y(2u * 4u * 64u, 0);
    std::vector<int16_t> u(2u * 2u * 64u, 0);
    std::vector<int16_t> v(2u * 2u * 64u, 0);
    y[0] = 24;
    y[kProResProgressiveScan[1]] = -5;
    u[0] = 11;
    v[0] = -9;

    std::array<uint8_t, 64> qmat{};
    qmat.fill(4u);

    auto pkt_6 = build_synthetic_prores_frame(
        32u, 16u, 3u, 2u, 0u, 1u, 0x00u, qmat, qmat, {16u}, y, u, v, false
    );
    // Append 8 trailing zero padding bytes to the single 6-byte-header slice
    const size_t pic_off = 8u + 20u;
    const size_t slice_tbl_off = pic_off + 8u;
    const uint16_t orig_sl_sz = static_cast<uint16_t>(
        (static_cast<uint16_t>(pkt_6[slice_tbl_off]) << 8) | pkt_6[slice_tbl_off + 1]
    );
    const uint16_t padded_sl_sz = static_cast<uint16_t>(orig_sl_sz + 8u);
    pkt_6[slice_tbl_off] = static_cast<uint8_t>((padded_sl_sz >> 8) & 0xFFu);
    pkt_6[slice_tbl_off + 1] = static_cast<uint8_t>(padded_sl_sz & 0xFFu);
    pkt_6.resize(pkt_6.size() + 8u, 0u);
    const uint32_t new_frame_sz = static_cast<uint32_t>(pkt_6.size());
    pkt_6[0] = static_cast<uint8_t>((new_frame_sz >> 24) & 0xFFu);
    pkt_6[1] = static_cast<uint8_t>((new_frame_sz >> 16) & 0xFFu);
    pkt_6[2] = static_cast<uint8_t>((new_frame_sz >> 8) & 0xFFu);
    pkt_6[3] = static_cast<uint8_t>(new_frame_sz & 0xFFu);

    ProResEntropyDecoder dec(1);
    ProResDctFrame out;
    CHECK(dec.decode_packet(pkt_6.data(), pkt_6.size(), 0, MovColorMatrix::Bt709, MovColorRange::Limited, out) == NLE_OK);
    CHECK(out.y_blocks == y);
    CHECK(out.u_blocks == u);
    CHECK(out.v_blocks == v);
}

void test_concurrent_decoder_calls() {
    std::vector<int16_t> y(16u * 4u * 64u, 0);
    std::vector<int16_t> u(16u * 2u * 64u, 0);
    std::vector<int16_t> v(16u * 2u * 64u, 0);
    for (size_t i = 0u; i < 16u; ++i) {
        y[i * 4u * 64u] = static_cast<int16_t>(10 + i * 3);
        u[i * 2u * 64u] = static_cast<int16_t>(-5 - static_cast<int32_t>(i));
        v[i * 2u * 64u] = static_cast<int16_t>(7 + static_cast<int32_t>(i));
    }
    std::array<uint8_t, 64> qmat{};
    qmat.fill(4u);

    const auto pkt = build_synthetic_prores_frame(
        128u, 32u, 2u, 2u, 0u, 1u, 0x00u, qmat, qmat, {4u, 8u, 16u, 32u}, y, u, v
    );

    ProResEntropyDecoder shared_dec(4);
    std::vector<std::thread> callers;
    for (int t = 0; t < 4; ++t) {
        callers.emplace_back([&, t]() {
            ProResDctFrame f;
            for (int iter = 0; iter < 5; ++iter) {
                CHECK(shared_dec.decode_packet(
                    pkt.data(), pkt.size(), t * 100 + iter,
                    MovColorMatrix::Bt709, MovColorRange::Limited, f
                ) == NLE_OK);
                CHECK(f.y_blocks == y);
                CHECK(f.u_blocks == u);
                CHECK(f.v_blocks == v);
            }
        });
    }
    for (auto& th : callers) {
        th.join();
    }
}

void test_real_4k_prores_fixture_if_present() {
    const std::filesystem::path fixture(R"(D:\ysjfvpa\4k59.94fps.mov)");
    if (!std::filesystem::exists(fixture)) {
        return;
    }

    std::unique_ptr<NativeMovDemuxer> demuxer;
    CHECK(NativeMovDemuxer::open(fixture.string(), demuxer) == NLE_OK);
    const MovInfo& info = demuxer->info();
    CHECK(info.width == 3840u);
    CHECK(info.height == 2160u);

    ProResEntropyDecoder dec1(1);
    ProResEntropyDecoder dec4(4);
    ProResEntropyDecoder dec_auto(0);
    CHECK(dec_auto.worker_threads() >= 1u);

    std::vector<uint8_t> pkt;
    const uint64_t test_frames[] = {0u, 59u, 120u, 190u};

    for (const uint64_t idx : test_frames) {
        MovSampleEntry sample{};
        CHECK(demuxer->get_sample_info(idx, sample) == NLE_OK);
        CHECK(demuxer->read_sample(idx, pkt) == NLE_OK);

        ProResDctFrame f1;
        ProResDctFrame f4;
        CHECK(dec1.decode_packet(
            pkt.data(), pkt.size(), sample.pts_ticks,
            info.color_matrix, info.color_range, f1
        ) == NLE_OK);
        CHECK(dec4.decode_packet(
            pkt.data(), pkt.size(), sample.pts_ticks,
            info.color_matrix, info.color_range, f4
        ) == NLE_OK);

        CHECK(f1.width == 3840u);
        CHECK(f1.height == 2160u);
        CHECK(f1.mb_width == 240u);
        CHECK(f1.mb_height == 135u);
        CHECK(f1.slice_mb_width == 8u);
        CHECK(f1.slice_count == 4050u);
        CHECK(f1.color_matrix == MovColorMatrix::Bt709);
        CHECK(f1.color_range == MovColorRange::Limited);
        CHECK(f1.y_blocks.size() == 240u * 135u * 4u * 64u);
        CHECK(f1.u_blocks.size() == 240u * 135u * 2u * 64u);
        CHECK(f1.v_blocks.size() == 240u * 135u * 2u * 64u);
        CHECK(f1.slice_qscales.size() == 4050u);
        CHECK(f1.mb_qscales.size() == 240u * 135u);

        // Threads=1 vs Threads=4 bit-exact match
        CHECK(f4.y_blocks == f1.y_blocks);
        CHECK(f4.u_blocks == f1.u_blocks);
        CHECK(f4.v_blocks == f1.v_blocks);
        CHECK(f4.slice_qscales == f1.slice_qscales);
        CHECK(f4.mb_qscales == f1.mb_qscales);
        CHECK(f4.luma_qmat == f1.luma_qmat);
        CHECK(f4.chroma_qmat == f1.chroma_qmat);

        // Verify non-zero and reasonable DCT coefficients & qscales
        size_t nonzero_y = 0u;
        size_t nonzero_uv = 0u;
        for (const int16_t c : f1.y_blocks) {
            if (c != 0) {
                ++nonzero_y;
            }
        }
        for (const int16_t c : f1.u_blocks) {
            if (c != 0) {
                ++nonzero_uv;
            }
        }
        CHECK(nonzero_y > 10000u);
        CHECK(nonzero_uv > 1000u);

        for (const uint16_t qs : f1.slice_qscales) {
            CHECK(qs >= 1u && qs <= 512u);
        }
        for (size_t i = 0u; i < 64u; ++i) {
            CHECK(f1.luma_qmat[i] >= 1u);
            CHECK(f1.chroma_qmat[i] >= 1u);
        }
    }
}

} // namespace

int main() {
    test_synthetic_rice_expgolomb_zigzag_and_qscale();
    test_malformed_and_unsupported_inputs();
    test_slice_trailing_zero_padding();
    test_concurrent_decoder_calls();
    test_real_4k_prores_fixture_if_present();
    return 0;
}
