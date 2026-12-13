#include "media/prores_entropy_decoder.hpp"

#include <algorithm>
#include <bit>
#include <cstring>
#include <limits>
#include <new>

namespace nle::media {
namespace {

constexpr uint32_t kIcpfMagic = 0x69637066u; // "icpf"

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

inline uint16_t read_be16(const uint8_t* p) noexcept {
    return static_cast<uint16_t>((static_cast<uint16_t>(p[0]) << 8) |
                                 static_cast<uint16_t>(p[1]));
}

inline uint32_t read_be32(const uint8_t* p) noexcept {
    return (static_cast<uint32_t>(p[0]) << 24) |
           (static_cast<uint32_t>(p[1]) << 16) |
           (static_cast<uint32_t>(p[2]) << 8) |
           static_cast<uint32_t>(p[3]);
}

inline int16_t clamp_i16(int32_t v) noexcept {
    if (v < -32768) {
        return -32768;
    }
    if (v > 32767) {
        return 32767;
    }
    return static_cast<int16_t>(v);
}

inline MovColorMatrix map_matrix(uint8_t matrix_coeff, MovColorMatrix fallback) noexcept {
    switch (matrix_coeff) {
        case 1u:
            return MovColorMatrix::Bt709;
        case 5u:
        case 6u:
            return MovColorMatrix::Bt601;
        case 9u:
        case 10u:
            return MovColorMatrix::Bt2020;
        default:
            return fallback;
    }
}

enum class CodewordStatus : uint8_t {
    Ok = 0,
    EofZeros = 1,
    Error = 2,
};

class BitReader {
public:
    BitReader(const uint8_t* data, size_t size) noexcept
        : data_(data), size_(size) {}

    [[nodiscard]] size_t bits_remaining() const noexcept {
        return static_cast<size_t>(bit_cnt_) + (size_ - byte_pos_) * 8u;
    }

    void refill() noexcept {
        while (bit_cnt_ <= 56 && byte_pos_ < size_) {
            bit_buf_ |= static_cast<uint64_t>(data_[byte_pos_++]) << (56 - bit_cnt_);
            bit_cnt_ += 8;
        }
    }

    [[nodiscard]] bool read_bits(uint32_t n, uint32_t& out) noexcept {
        if (n == 0u) {
            out = 0u;
            return true;
        }
        if (n > 32u || bits_remaining() < n) {
            return false;
        }
        if (bit_cnt_ < static_cast<int>(n)) {
            refill();
        }
        out = static_cast<uint32_t>(bit_buf_ >> (64u - n));
        if (n == 32u) {
            bit_buf_ <<= 32u;
        } else {
            bit_buf_ <<= n;
        }
        bit_cnt_ -= static_cast<int>(n);
        return true;
    }

    [[nodiscard]] CodewordStatus decode_codeword(const Codebook& cb, uint32_t& out_val) noexcept {
        uint32_t q = 0u;
        for (;;) {
            refill();
            if (bit_cnt_ == 0) {
                return CodewordStatus::EofZeros;
            }
            if (bit_buf_ != 0ULL) {
                const int lz = std::countl_zero(bit_buf_);
                if (lz < bit_cnt_) {
                    if (q > 30u || static_cast<uint32_t>(lz) > 30u - q) {
                        return CodewordStatus::Error;
                    }
                    q += static_cast<uint32_t>(lz);
                    const int consume = lz + 1;
                    if (consume >= 64) {
                        bit_buf_ = 0ULL;
                    } else {
                        bit_buf_ <<= consume;
                    }
                    bit_cnt_ -= consume;
                    break;
                }
            }
            if (q <= 30u) {
                const uint32_t add = static_cast<uint32_t>(bit_cnt_);
                q = (add > 31u - q) ? 31u : (q + add);
            }
            bit_buf_ = 0ULL;
            bit_cnt_ = 0;
        }

        if (q <= cb.switch_bits) {
            uint32_t rem = 0u;
            if (!read_bits(cb.k_rice, rem)) {
                return CodewordStatus::Error;
            }
            out_val = (q << cb.k_rice) | rem;
            return CodewordStatus::Ok;
        }

        const uint32_t m = q - cb.switch_bits - 1u;
        const uint32_t exp_bits = m + cb.k_exp;
        if (m > 24u || exp_bits > 28u) {
            return CodewordStatus::Error;
        }
        uint32_t rem = 0u;
        if (!read_bits(exp_bits, rem)) {
            return CodewordStatus::Error;
        }
        out_val = ((static_cast<uint32_t>(cb.switch_bits) + 1u) << cb.k_rice) +
                  (((1u << m) - 1u) << cb.k_exp) + rem;
        return CodewordStatus::Ok;
    }

private:
    const uint8_t* data_ = nullptr;
    size_t size_ = 0;
    size_t byte_pos_ = 0;
    uint64_t bit_buf_ = 0ULL;
    int bit_cnt_ = 0;
};

[[nodiscard]] bool decode_plane_coefficients(
    const uint8_t* data,
    size_t size,
    uint32_t n_blocks,
    int16_t* dst_blocks
) noexcept {
    if (n_blocks == 0u) {
        return false;
    }

    std::fill_n(dst_blocks, static_cast<size_t>(n_blocks) * 64u, int16_t{0});

    BitReader bs(data, size);

    // Block 0 DC
    uint32_t u0 = 0u;
    if (bs.decode_codeword(kFirstDcCodebook, u0) != CodewordStatus::Ok) {
        return false;
    }
    const uint32_t neg_mask = (~(u0 & 1u)) + 1u;
    int32_t dc = static_cast<int32_t>((u0 >> 1) ^ neg_mask);
    dst_blocks[0] = clamp_i16(dc);

    uint32_t sign = 0u;
    uint32_t prev_u = 5u;

    // Blocks 1 .. n_blocks - 1 DC
    for (uint32_t b = 1u; b < n_blocks; ++b) {
        uint32_t u = 0u;
        if (bs.decode_codeword(kDcCodebooks[std::min(prev_u, 6u)], u) != CodewordStatus::Ok) {
            return false;
        }
        prev_u = u;
        if (u != 0u) {
            const int32_t mag = static_cast<int32_t>((u + 1u) >> 1);
            if ((u & 1u) == 0u) {
                sign ^= 1u;
            }
            dc += (sign != 0u) ? -mag : mag;
        }
        dst_blocks[static_cast<size_t>(b) * 64u] = clamp_i16(dc);
    }

    // AC coefficients across all n_blocks in block-interleaved scan order
    uint32_t pos = n_blocks - 1u;
    uint32_t prev_run = 4u;
    uint32_t prev_level = 2u;
    const uint32_t max_pos = 64u * n_blocks;

    while (bs.bits_remaining() > 0u) {
        uint32_t run = 0u;
        const CodewordStatus run_st =
            bs.decode_codeword(kAcRunCodebooks[std::min(prev_run, 15u)], run);
        if (run_st == CodewordStatus::EofZeros) {
            break;
        }
        if (run_st == CodewordStatus::Error) {
            return false;
        }

        if (run >= max_pos - pos - 1u) {
            break;
        }
        pos += run + 1u;

        uint32_t lev_m1 = 0u;
        if (bs.decode_codeword(kAcLevelCodebooks[std::min(prev_level, 9u)], lev_m1) != CodewordStatus::Ok) {
            return false;
        }

        uint32_t sign_bit = 0u;
        if (!bs.read_bits(1u, sign_bit)) {
            return false;
        }

        int32_t level = static_cast<int32_t>(lev_m1 + 1u);
        if (sign_bit != 0u) {
            level = -level;
        }

        const uint32_t block_idx = pos % n_blocks;
        const uint32_t scan_idx = pos / n_blocks;
        const uint32_t raster_idx = kProResProgressiveScan[scan_idx];
        dst_blocks[static_cast<size_t>(block_idx) * 64u + raster_idx] = clamp_i16(level);

        prev_run = run;
        prev_level = lev_m1 + 1u;
    }

    return true;
}

[[nodiscard]] NleStatus decode_single_slice(
    const uint8_t* packet_bytes,
    size_t offset,
    uint16_t slice_size,
    uint32_t slice_index,
    uint32_t mb_idx_start,
    uint32_t slice_mbs,
    ProResDctFrame& out_frame
) noexcept {
    if (slice_size < 6u || slice_mbs == 0u) {
        return NLE_ERR_DECODE;
    }

    const uint8_t* slice = packet_bytes + offset;
    const uint32_t slice_hdr_size = static_cast<uint32_t>(slice[0] >> 3);
    if (slice_hdr_size < 6u || slice_hdr_size > slice_size) {
        return NLE_ERR_DECODE;
    }

    const uint8_t raw_qscale = slice[1];
    if (raw_qscale == 0u || raw_qscale > 224u) {
        return NLE_ERR_DECODE;
    }
    const uint16_t qscale = (raw_qscale <= 128u)
        ? static_cast<uint16_t>(raw_qscale)
        : static_cast<uint16_t>((static_cast<uint32_t>(raw_qscale) - 96u) << 2);

    out_frame.slice_qscales[slice_index] = qscale;
    for (uint32_t i = 0u; i < slice_mbs; ++i) {
        out_frame.mb_qscales[static_cast<size_t>(mb_idx_start) + i] = qscale;
    }

    const uint32_t y_data_size = read_be16(slice + 2);
    const uint32_t u_data_size = read_be16(slice + 4);
    uint32_t v_data_size = 0u;
    if (slice_hdr_size >= 8u) {
        v_data_size = read_be16(slice + 6);
        const uint64_t total = static_cast<uint64_t>(slice_hdr_size) +
                               y_data_size + u_data_size + v_data_size;
        if (total > slice_size) {
            return NLE_ERR_DECODE;
        }
    } else {
        const uint64_t yu_total = static_cast<uint64_t>(slice_hdr_size) +
                                  y_data_size + u_data_size;
        if (yu_total > slice_size) {
            return NLE_ERR_DECODE;
        }
        v_data_size = static_cast<uint32_t>(slice_size - yu_total);
    }

    const uint8_t* y_ptr = slice + slice_hdr_size;
    const uint8_t* u_ptr = y_ptr + y_data_size;
    const uint8_t* v_ptr = u_ptr + u_data_size;

    int16_t* y_dst = out_frame.y_blocks.data() + static_cast<size_t>(mb_idx_start) * 4u * 64u;
    int16_t* u_dst = out_frame.u_blocks.data() + static_cast<size_t>(mb_idx_start) * 2u * 64u;
    int16_t* v_dst = out_frame.v_blocks.data() + static_cast<size_t>(mb_idx_start) * 2u * 64u;

    if (!decode_plane_coefficients(y_ptr, y_data_size, 4u * slice_mbs, y_dst)) {
        return NLE_ERR_DECODE;
    }
    if (!decode_plane_coefficients(u_ptr, u_data_size, 2u * slice_mbs, u_dst)) {
        return NLE_ERR_DECODE;
    }
    if (!decode_plane_coefficients(v_ptr, v_data_size, 2u * slice_mbs, v_dst)) {
        return NLE_ERR_DECODE;
    }

    return NLE_OK;
}

} // namespace

ProResEntropyDecoder::ProResEntropyDecoder(uint32_t worker_threads) {
    uint32_t threads = worker_threads;
    if (threads == 0u) {
        threads = std::thread::hardware_concurrency();
    }
    if (threads == 0u) {
        threads = 1u;
    }
    effective_threads_ = threads;

    if (effective_threads_ > 1u) {
        const size_t num_workers = static_cast<size_t>(effective_threads_ - 1u);
        workers_.reserve(num_workers);
        for (size_t i = 0; i < num_workers; ++i) {
            workers_.emplace_back(&ProResEntropyDecoder::worker_loop, this, i);
        }
    }
}

ProResEntropyDecoder::~ProResEntropyDecoder() {
    {
        std::lock_guard<std::mutex> lock(pool_mutex_);
        stop_ = true;
    }
    work_cv_.notify_all();
    for (std::thread& t : workers_) {
        if (t.joinable()) {
            t.join();
        }
    }
}

void ProResEntropyDecoder::worker_loop(size_t worker_idx) {
    uint64_t local_gen = 0u;
    for (;;) {
        const DecodeJob* job = nullptr;
        {
            std::unique_lock<std::mutex> lock(pool_mutex_);
            work_cv_.wait(lock, [&]() {
                return stop_ || generation_ != local_gen;
            });
            if (stop_) {
                return;
            }
            local_gen = generation_;
            job = current_job_;
        }

        if (job != nullptr && worker_idx < job->workers_to_run) {
            execute_chunk(*job, worker_idx + 1u);
            std::lock_guard<std::mutex> lock(pool_mutex_);
            if (active_workers_ > 0u) {
                --active_workers_;
                if (active_workers_ == 0u) {
                    done_cv_.notify_one();
                }
            }
        }
    }
}

void ProResEntropyDecoder::execute_chunk(const DecodeJob& job, size_t chunk_idx) noexcept {
    const std::vector<SliceDesc>& slices = *job.slices;
    const size_t total_slices = slices.size();
    const size_t num_chunks = job.num_chunks;
    const size_t begin = (total_slices * chunk_idx) / num_chunks;
    const size_t end = (total_slices * (chunk_idx + 1u)) / num_chunks;

    NleStatus chunk_status = NLE_OK;
    for (size_t i = begin; i < end; ++i) {
        const SliceDesc& s = slices[i];
        const NleStatus st = decode_single_slice(
            job.packet_bytes,
            s.offset,
            s.size,
            s.slice_index,
            s.mb_idx_start,
            s.slice_mbs,
            *job.out_frame
        );
        if (st != NLE_OK && chunk_status == NLE_OK) {
            chunk_status = st;
        }
    }
    (*job.chunk_statuses)[chunk_idx] = chunk_status;
}

NleStatus ProResEntropyDecoder::decode_packet(
    const uint8_t* packet_bytes,
    size_t packet_len,
    int64_t pts_ticks,
    MovColorMatrix fallback_matrix,
    MovColorRange fallback_range,
    ProResDctFrame& out_frame
) {
    if (packet_bytes == nullptr || packet_len == 0u) {
        return NLE_ERR_INVALID_ARG;
    }
    if (packet_len < 28u) {
        return NLE_ERR_DECODE;
    }

    const uint32_t frame_size = read_be32(packet_bytes);
    const uint32_t magic = read_be32(packet_bytes + 4);
    if (magic != kIcpfMagic) {
        return NLE_ERR_DECODE;
    }
    if (frame_size < 28u || static_cast<size_t>(frame_size) > packet_len) {
        return NLE_ERR_DECODE;
    }

    const size_t effective_len = static_cast<size_t>(frame_size);
    const uint8_t* hdr = packet_bytes + 8;
    const uint16_t header_size = read_be16(hdr);
    if (header_size < 20u || 8u + static_cast<size_t>(header_size) > effective_len) {
        return NLE_ERR_DECODE;
    }

    const uint16_t width = read_be16(hdr + 8);
    const uint16_t height = read_be16(hdr + 10);
    if (width == 0u || height == 0u) {
        return NLE_ERR_DECODE;
    }

    const uint8_t flags = hdr[12];
    const uint8_t chroma_format = static_cast<uint8_t>((flags >> 6) & 0x03u);
    const uint8_t interlace_mode = static_cast<uint8_t>((flags >> 2) & 0x03u);
    const uint8_t reserved_interlace = static_cast<uint8_t>((flags >> 4) & 0x03u);
    if (chroma_format != 2u || interlace_mode != 0u || reserved_interlace != 0u) {
        return NLE_ERR_UNSUPPORTED;
    }

    const MovColorMatrix color_matrix = map_matrix(hdr[16], fallback_matrix);
    const uint8_t quant_matrix_flags = hdr[19];

    std::array<uint8_t, 64> luma_qmat{};
    std::array<uint8_t, 64> chroma_qmat{};
    size_t qmat_off = 20u;

    if ((quant_matrix_flags & 0x02u) != 0u) {
        if (qmat_off + 64u > header_size) {
            return NLE_ERR_DECODE;
        }
        std::memcpy(luma_qmat.data(), hdr + qmat_off, 64u);
        qmat_off += 64u;
    } else {
        luma_qmat.fill(4u);
    }

    if ((quant_matrix_flags & 0x01u) != 0u) {
        if (qmat_off + 64u > header_size) {
            return NLE_ERR_DECODE;
        }
        std::memcpy(chroma_qmat.data(), hdr + qmat_off, 64u);
        qmat_off += 64u;
    } else {
        chroma_qmat.fill(4u);
    }

    for (size_t i = 0u; i < 64u; ++i) {
        if (luma_qmat[i] == 0u || chroma_qmat[i] == 0u) {
            return NLE_ERR_DECODE;
        }
    }

    // Picture header
    const size_t pic_offset = 8u + static_cast<size_t>(header_size);
    const size_t pic_avail = effective_len - pic_offset;
    if (pic_avail < 8u) {
        return NLE_ERR_DECODE;
    }

    const uint8_t* pic = packet_bytes + pic_offset;
    const uint32_t pic_hdr_size = static_cast<uint32_t>(pic[0] >> 3);
    if (pic_hdr_size < 8u || static_cast<size_t>(pic_hdr_size) > pic_avail) {
        return NLE_ERR_DECODE;
    }

    const uint16_t slice_count = read_be16(pic + 5);
    const uint8_t log2_slice_mb_wh = pic[7];
    const uint32_t log2_slice_mb_w = static_cast<uint32_t>((log2_slice_mb_wh >> 4) & 0x0Fu);
    const uint32_t log2_slice_mb_h = static_cast<uint32_t>(log2_slice_mb_wh & 0x0Fu);
    if (log2_slice_mb_w > 3u || log2_slice_mb_h != 0u) {
        return NLE_ERR_DECODE;
    }

    const uint32_t slice_mb_width = 1u << log2_slice_mb_w;
    const uint32_t mb_width = (static_cast<uint32_t>(width) + 15u) / 16u;
    const uint32_t mb_height = (static_cast<uint32_t>(height) + 15u) / 16u;

    const uint64_t total_mbs_64 = static_cast<uint64_t>(mb_width) * mb_height;
    if (total_mbs_64 == 0u ||
        total_mbs_64 > (std::numeric_limits<size_t>::max() / (4u * 64u))) {
        return NLE_ERR_DECODE;
    }
    const size_t total_mbs = static_cast<size_t>(total_mbs_64);

    const uint64_t slice_table_bytes = static_cast<uint64_t>(slice_count) * 2u;
    if (slice_count == 0u ||
        static_cast<uint64_t>(pic_hdr_size) + slice_table_bytes > pic_avail) {
        return NLE_ERR_DECODE;
    }

    std::lock_guard<std::mutex> submit_lock(submit_mutex_);

    try {
        scratch_slices_.clear();
        scratch_slices_.reserve(slice_count);

        const uint8_t* slice_table = pic + pic_hdr_size;
        size_t slice_cursor = pic_offset + static_cast<size_t>(pic_hdr_size) +
                              static_cast<size_t>(slice_count) * 2u;
        uint32_t expected_slice_count = 0u;

        for (uint32_t mb_y = 0u; mb_y < mb_height; ++mb_y) {
            uint32_t mb_x = 0u;
            uint32_t rem = mb_width;
            uint32_t step = slice_mb_width;

            while (rem > 0u) {
                while (step > rem) {
                    step >>= 1u;
                }
                if (expected_slice_count >= slice_count) {
                    return NLE_ERR_DECODE;
                }

                const uint16_t slice_size = read_be16(
                    slice_table + static_cast<size_t>(expected_slice_count) * 2u
                );
                if (slice_size < 6u || static_cast<size_t>(slice_size) > (effective_len - slice_cursor)) {
                    return NLE_ERR_DECODE;
                }

                SliceDesc desc;
                desc.offset = slice_cursor;
                desc.size = slice_size;
                desc.slice_index = expected_slice_count;
                desc.mb_idx_start = mb_y * mb_width + mb_x;
                desc.slice_mbs = step;
                scratch_slices_.push_back(desc);

                slice_cursor += static_cast<size_t>(slice_size);
                mb_x += step;
                rem -= step;
                ++expected_slice_count;
            }
        }

        if (expected_slice_count != slice_count) {
            return NLE_ERR_DECODE;
        }

        // Pre-validate all slice headers & plane bounds before resizing output buffers
        for (const SliceDesc& desc : scratch_slices_) {
            const uint8_t* slice = packet_bytes + desc.offset;
            const uint32_t slice_hdr_size = static_cast<uint32_t>(slice[0] >> 3);
            if (slice_hdr_size < 6u || slice_hdr_size > desc.size) {
                return NLE_ERR_DECODE;
            }
            const uint8_t raw_qscale = slice[1];
            if (raw_qscale == 0u || raw_qscale > 224u) {
                return NLE_ERR_DECODE;
            }
            const uint32_t y_sz = read_be16(slice + 2);
            const uint32_t u_sz = read_be16(slice + 4);
            uint64_t total_planes = static_cast<uint64_t>(slice_hdr_size) + y_sz + u_sz;
            if (slice_hdr_size >= 8u) {
                total_planes += read_be16(slice + 6);
            }
            if (total_planes > desc.size) {
                return NLE_ERR_DECODE;
            }
        }

        out_frame.width = width;
        out_frame.height = height;
        out_frame.mb_width = mb_width;
        out_frame.mb_height = mb_height;
        out_frame.slice_mb_width = slice_mb_width;
        out_frame.slice_count = slice_count;
        out_frame.color_matrix = color_matrix;
        out_frame.color_range = fallback_range;
        out_frame.pts_ticks = pts_ticks;
        out_frame.chroma_format = chroma_format;
        out_frame.interlace_mode = interlace_mode;
        out_frame.luma_qmat = luma_qmat;
        out_frame.chroma_qmat = chroma_qmat;

        out_frame.slice_qscales.resize(slice_count);
        out_frame.mb_qscales.resize(total_mbs);
        out_frame.y_blocks.resize(total_mbs * 4u * 64u);
        out_frame.u_blocks.resize(total_mbs * 2u * 64u);
        out_frame.v_blocks.resize(total_mbs * 2u * 64u);

        const size_t num_chunks = std::min<size_t>(
            static_cast<size_t>(effective_threads_),
            scratch_slices_.size()
        );
        scratch_statuses_.assign(num_chunks, NLE_OK);

        DecodeJob job;
        job.packet_bytes = packet_bytes;
        job.slices = &scratch_slices_;
        job.out_frame = &out_frame;
        job.chunk_statuses = &scratch_statuses_;
        job.num_chunks = num_chunks;
        job.workers_to_run = (num_chunks > 1u) ? (num_chunks - 1u) : 0u;

        if (job.workers_to_run > 0u) {
            {
                std::lock_guard<std::mutex> lock(pool_mutex_);
                current_job_ = &job;
                active_workers_ = job.workers_to_run;
                ++generation_;
            }
            work_cv_.notify_all();

            // Caller executes chunk 0
            execute_chunk(job, 0u);

            std::unique_lock<std::mutex> lock(pool_mutex_);
            done_cv_.wait(lock, [&]() {
                return active_workers_ == 0u;
            });
            current_job_ = nullptr;
        } else {
            execute_chunk(job, 0u);
        }

        for (const NleStatus st : scratch_statuses_) {
            if (st != NLE_OK) {
                return st;
            }
        }
    } catch (const std::bad_alloc&) {
        return NLE_ERR_OUT_OF_MEMORY;
    }

    return NLE_OK;
}

} // namespace nle::media
