#pragma once

#include "nle_engine_c_api.h"

#include <cstddef>
#include <cstdint>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

namespace nle::media {

struct NativeMediaInfoCpp {
    uint32_t width = 0;
    uint32_t height = 0;
    int64_t duration_ticks = 0;
    uint32_t fps_num = 30;
    uint32_t fps_den = 1;
    NleCodecKind video_codec = NLE_CODEC_UNKNOWN;
    NleCodecKind audio_codec = NLE_CODEC_UNKNOWN;
    uint32_t audio_sample_rate = 0;
    uint32_t audio_channels = 0;
    uint32_t has_video = 0;
    uint32_t has_audio = 0;
    uint32_t is_hardware = 0;
};

class NativeMfDecoder {
public:
    NativeMfDecoder() = default;
    ~NativeMfDecoder();

    NativeMfDecoder(const NativeMfDecoder&) = delete;
    NativeMfDecoder& operator=(const NativeMfDecoder&) = delete;
    NativeMfDecoder(NativeMfDecoder&&) = delete;
    NativeMfDecoder& operator=(NativeMfDecoder&&) = delete;

    [[nodiscard]] static bool is_available() noexcept;

    static NleStatus open(
        const std::string& path_utf8,
        std::unique_ptr<NativeMfDecoder>& out_decoder
    );

    void close() noexcept;

    [[nodiscard]] const NativeMediaInfoCpp& info() const noexcept { return info_; }

    NleStatus decode_nv12(
        int64_t pts_ticks,
        uint8_t* out_y,
        size_t y_cap,
        uint8_t* out_uv,
        size_t uv_cap,
        NleNativeNv12Frame& out_frame
    );

    NleStatus decode_rgba8(
        int64_t pts_ticks,
        std::vector<uint8_t>& out_rgba,
        uint32_t& out_w,
        uint32_t& out_h
    );

    NleStatus decode_audio_f32(
        int64_t start_pts_ticks,
        float* out_pcm,
        size_t max_frames,
        size_t& out_frames,
        uint32_t& out_sample_rate,
        uint32_t& out_channels
    );

private:
    struct Impl;
    std::unique_ptr<Impl> impl_;
    NativeMediaInfoCpp info_{};
    mutable std::mutex mutex_;
};

} // namespace nle::media
