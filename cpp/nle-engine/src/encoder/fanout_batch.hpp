#pragma once

#include "encoder/encoder_engine.hpp"

#include <cstdint>
#include <string>
#include <vector>

namespace nle::encoder {

struct FanOutOutputSpec {
    std::string output_path;
    std::string container_format;
    NleEncoderVideoCodec video_codec = NLE_ENC_VIDEO_H264;
    NleEncoderAudioCodec audio_codec = NLE_ENC_AUDIO_AAC;
    uint32_t width = 0;
    uint32_t height = 0;
    uint32_t fps_num = 30;
    uint32_t fps_den = 1;
    NleEncoderScaleMode scale_mode = NLE_ENC_SCALE_FIT_LETTERBOX;
    NleEncoderRateControl rate_control = NLE_ENC_RC_VBR;
    uint32_t video_bitrate_kbps = 8000;
    uint32_t crf = 20;
    uint32_t audio_sample_rate = 48000;
    uint32_t audio_channels = 2;
    uint32_t audio_bitrate_kbps = 192;
    std::string lut_cube_path;
    std::string watermark_text;
    bool burn_timecode = false;
    uint32_t synthetic_frame_count = 0;
};

struct FanOutBatchResult {
    std::vector<uint64_t> job_ids;
    NleStatus status = NLE_OK;
};

/**
 * Submit one source file to every output. Validates the whole batch first:
 * empty batches, empty paths, and duplicate output paths submit zero jobs.
 */
FanOutBatchResult submit_fanout_file(
    EncoderQueue& queue,
    const std::string& source_path,
    const std::vector<FanOutOutputSpec>& outputs
) noexcept;

/**
 * Submit the same in-memory RGBA8 frames and stereo PCM to every output.
 * A validation failure submits zero jobs.
 */
FanOutBatchResult submit_fanout_frames(
    EncoderQueue& queue,
    const std::vector<FanOutOutputSpec>& outputs,
    const uint8_t* const* rgba_frames,
    uint32_t frame_count,
    uint32_t src_width,
    uint32_t src_height,
    const float* interleaved_stereo_pcm,
    size_t audio_frames
) noexcept;

} // namespace nle::encoder
