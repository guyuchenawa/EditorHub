#pragma once

#include "media/native_mov_demuxer.hpp"
#include "nle_engine_c_api.h"

#include <array>
#include <condition_variable>
#include <cstddef>
#include <cstdint>
#include <mutex>
#include <thread>
#include <vector>

namespace nle::media {

inline constexpr std::array<uint8_t, 64> kProResProgressiveScan = {
     0,  1,  8,  9,  2,  3, 10, 11,
    16, 17, 24, 25, 18, 19, 26, 27,
     4,  5, 12, 13, 20, 21, 28, 29,
    32, 33, 40, 41, 34, 35, 42, 43,
     6,  7, 14, 15, 22, 23, 30, 31,
    36, 37, 44, 45, 48, 49, 56, 57,
    38, 39, 46, 47, 50, 51, 58, 59,
    52, 53, 60, 61, 54, 55, 62, 63
};

struct ProResDctFrame {
    uint32_t width = 0;
    uint32_t height = 0;
    uint32_t mb_width = 0;
    uint32_t mb_height = 0;
    uint32_t slice_mb_width = 0;
    uint32_t slice_count = 0;
    MovColorMatrix color_matrix = MovColorMatrix::Bt709;
    MovColorRange color_range = MovColorRange::Limited;
    int64_t pts_ticks = 0;
    uint8_t chroma_format = 0;
    uint8_t interlace_mode = 0;
    std::array<uint8_t, 64> luma_qmat{};
    std::array<uint8_t, 64> chroma_qmat{};
    std::vector<uint16_t> slice_qscales;
    std::vector<uint16_t> mb_qscales;
    std::vector<int16_t> y_blocks;
    std::vector<int16_t> u_blocks;
    std::vector<int16_t> v_blocks;
};

class ProResEntropyDecoder {
public:
    explicit ProResEntropyDecoder(uint32_t worker_threads = 0);
    ~ProResEntropyDecoder();

    ProResEntropyDecoder(const ProResEntropyDecoder&) = delete;
    ProResEntropyDecoder& operator=(const ProResEntropyDecoder&) = delete;
    ProResEntropyDecoder(ProResEntropyDecoder&&) = delete;
    ProResEntropyDecoder& operator=(ProResEntropyDecoder&&) = delete;

    [[nodiscard]] uint32_t worker_threads() const noexcept { return effective_threads_; }

    NleStatus decode_packet(
        const uint8_t* packet_bytes,
        size_t packet_len,
        int64_t pts_ticks,
        MovColorMatrix fallback_matrix,
        MovColorRange fallback_range,
        ProResDctFrame& out_frame
    );

private:
    struct SliceDesc {
        size_t offset = 0;
        uint16_t size = 0;
        uint32_t slice_index = 0;
        uint32_t mb_idx_start = 0;
        uint32_t slice_mbs = 0;
    };

    struct DecodeJob {
        const uint8_t* packet_bytes = nullptr;
        const std::vector<SliceDesc>* slices = nullptr;
        ProResDctFrame* out_frame = nullptr;
        std::vector<NleStatus>* chunk_statuses = nullptr;
        size_t num_chunks = 0;
        size_t workers_to_run = 0;
    };

    void worker_loop(size_t worker_idx);
    static void execute_chunk(const DecodeJob& job, size_t chunk_idx) noexcept;

    uint32_t effective_threads_ = 1;
    std::mutex submit_mutex_;
    std::mutex pool_mutex_;
    std::condition_variable work_cv_;
    std::condition_variable done_cv_;
    bool stop_ = false;
    uint64_t generation_ = 0;
    size_t active_workers_ = 0;
    const DecodeJob* current_job_ = nullptr;
    std::vector<std::thread> workers_;

    // Reusable scratch vectors protected by submit_mutex_
    std::vector<SliceDesc> scratch_slices_;
    std::vector<NleStatus> scratch_statuses_;
};

} // namespace nle::media
