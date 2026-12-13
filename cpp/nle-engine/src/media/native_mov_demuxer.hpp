#pragma once

#include "nle_engine_c_api.h"

#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

namespace nle::media {

inline constexpr int64_t kMovTicksPerSecond = 600'000;

enum class MovCodecKind : uint32_t {
    Unknown = 0,
    ProRes422Hq = 1,
    ProRes422 = 2,
    ProRes422Lt = 3,
    ProRes422Proxy = 4,
    ProRes4444 = 5,
    ProRes4444Xq = 6,
    H264 = 7,
    Hevc = 8,
    Aac = 9,
    Pcm = 10,
};

enum class MovColorMatrix : uint32_t {
    Bt601 = 0,
    Bt709 = 1,
    Bt2020 = 2,
};

enum class MovColorRange : uint32_t {
    Full = 0,
    Limited = 1,
};

struct MovSampleEntry {
    uint64_t file_offset = 0;
    uint32_t size_bytes = 0;
    uint32_t is_keyframe = 0;
    int64_t pts_ticks = 0;
    int64_t dts_ticks = 0;
    int64_t duration_ticks = 0;
    uint64_t sample_index = 0;
};

struct MovInfo {
    uint32_t width = 0;
    uint32_t height = 0;
    int64_t duration_ticks = 0;
    uint32_t fps_num = 0;
    uint32_t fps_den = 1;
    uint64_t video_frame_count = 0;
    MovCodecKind video_codec = MovCodecKind::Unknown;
    uint32_t video_fourcc = 0;
    MovColorMatrix color_matrix = MovColorMatrix::Bt709;
    MovColorRange color_range = MovColorRange::Limited;
    uint32_t audio_sample_rate = 0;
    uint32_t audio_channels = 0;
    MovCodecKind audio_codec = MovCodecKind::Unknown;
    uint32_t audio_fourcc = 0;
    uint32_t has_video = 0;
    uint32_t has_audio = 0;
};

class NativeMovDemuxer {
public:
    NativeMovDemuxer() = default;
    ~NativeMovDemuxer();

    NativeMovDemuxer(const NativeMovDemuxer&) = delete;
    NativeMovDemuxer& operator=(const NativeMovDemuxer&) = delete;
    NativeMovDemuxer(NativeMovDemuxer&&) = delete;
    NativeMovDemuxer& operator=(NativeMovDemuxer&&) = delete;

    static NleStatus open(
        const std::string& path_utf8,
        std::unique_ptr<NativeMovDemuxer>& out_demuxer
    );

    void close() noexcept;

    [[nodiscard]] bool is_open() const noexcept { return file_ != nullptr; }
    [[nodiscard]] const MovInfo& info() const noexcept { return info_; }
    [[nodiscard]] uint64_t file_size() const noexcept { return file_size_; }

    [[nodiscard]] uint64_t video_sample_count() const noexcept {
        return static_cast<uint64_t>(samples_.size());
    }
    [[nodiscard]] uint64_t audio_sample_count() const noexcept {
        return static_cast<uint64_t>(audio_samples_.size());
    }

    NleStatus get_sample_info(uint64_t sample_index, MovSampleEntry& out_sample) const noexcept;
    NleStatus seek_pts(int64_t pts_ticks, MovSampleEntry& out_sample) const noexcept;

    NleStatus read_sample(uint64_t sample_index, std::vector<uint8_t>& out_bytes);
    NleStatus read_sample_into(
        uint64_t sample_index,
        uint8_t* dst,
        size_t cap,
        size_t& out_len
    );

    NleStatus get_audio_sample_info(uint64_t sample_index, MovSampleEntry& out_sample) const noexcept;
    NleStatus seek_audio_pts(int64_t pts_ticks, MovSampleEntry& out_sample) const noexcept;
    NleStatus read_audio_sample(uint64_t sample_index, std::vector<uint8_t>& out_bytes);
    NleStatus read_audio_sample_into(
        uint64_t sample_index,
        uint8_t* dst,
        size_t cap,
        size_t& out_len
    );

    static constexpr uint32_t make_fourcc(char a, char b, char c, char d) noexcept {
        return (static_cast<uint32_t>(static_cast<uint8_t>(a)) << 24) |
               (static_cast<uint32_t>(static_cast<uint8_t>(b)) << 16) |
               (static_cast<uint32_t>(static_cast<uint8_t>(c)) << 8) |
               static_cast<uint32_t>(static_cast<uint8_t>(d));
    }

private:
    NleStatus open_internal(const std::string& path_utf8);
    NleStatus read_sample_entry_into(
        const MovSampleEntry& entry,
        uint8_t* dst,
        size_t cap,
        size_t& out_len
    );

    std::FILE* file_ = nullptr;
    uint64_t file_size_ = 0;
    mutable std::mutex io_mutex_;

    MovInfo info_{};
    std::vector<MovSampleEntry> samples_;
    std::vector<MovSampleEntry> audio_samples_;
};

} // namespace nle::media
