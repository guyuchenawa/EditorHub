#include "encoder/fanout_batch.hpp"

#include <unordered_set>
#include <utility>

namespace nle::encoder {

namespace {

NleStatus validate_outputs(const std::vector<FanOutOutputSpec>& outputs) {
    if (outputs.empty()) {
        return NLE_ERR_INVALID_ARG;
    }
    std::unordered_set<std::string> seen;
    seen.reserve(outputs.size());
    for (const auto& out : outputs) {
        if (out.output_path.empty()) {
            return NLE_ERR_INVALID_ARG;
        }
        if (!seen.insert(out.output_path).second) {
            return NLE_ERR_INVALID_ARG;
        }
    }
    return NLE_OK;
}

NleEncoderJobConfig to_job_config(const FanOutOutputSpec& out, const char* input_path) noexcept {
    NleEncoderJobConfig cfg{};
    cfg.input_path_utf8 = input_path;
    cfg.output_path_utf8 = out.output_path.c_str();
    cfg.container_format = out.container_format.c_str();
    cfg.video_codec = out.video_codec;
    cfg.audio_codec = out.audio_codec;
    cfg.width = out.width;
    cfg.height = out.height;
    cfg.fps_num = out.fps_num;
    cfg.fps_den = out.fps_den;
    cfg.scale_mode = out.scale_mode;
    cfg.rate_control = out.rate_control;
    cfg.video_bitrate_kbps = out.video_bitrate_kbps;
    cfg.crf = out.crf;
    cfg.audio_sample_rate = out.audio_sample_rate;
    cfg.audio_channels = out.audio_channels;
    cfg.audio_bitrate_kbps = out.audio_bitrate_kbps;
    cfg.lut_cube_path_utf8 = out.lut_cube_path.c_str();
    cfg.watermark_text_utf8 = out.watermark_text.c_str();
    cfg.burn_timecode = out.burn_timecode ? 1u : 0u;
    cfg.synthetic_frame_count = out.synthetic_frame_count;
    return cfg;
}

void cancel_submitted(EncoderQueue& queue, const std::vector<uint64_t>& ids) noexcept {
    for (uint64_t id : ids) {
        (void)queue.cancel_job(id);
    }
}

} // namespace

FanOutBatchResult submit_fanout_file(
    EncoderQueue& queue,
    const std::string& source_path,
    const std::vector<FanOutOutputSpec>& outputs
) noexcept {
    FanOutBatchResult result;
    try {
        result.status = validate_outputs(outputs);
        if (result.status != NLE_OK) {
            return result;
        }
        if (source_path.empty()) {
            bool any_synthetic = false;
            for (const auto& out : outputs) {
                if (out.synthetic_frame_count > 0) {
                    any_synthetic = true;
                    break;
                }
            }
            if (!any_synthetic) {
                result.status = NLE_ERR_INVALID_ARG;
                return result;
            }
        }

        for (const auto& out : outputs) {
            const NleEncoderJobConfig cfg = to_job_config(out, source_path.c_str());
            uint64_t id = 0;
            const NleStatus st = queue.submit(cfg, id);
            if (st != NLE_OK) {
                cancel_submitted(queue, result.job_ids);
                result.job_ids.clear();
                result.status = st;
                return result;
            }
            result.job_ids.push_back(id);
        }
        result.status = NLE_OK;
    } catch (...) {
        result.job_ids.clear();
        result.status = NLE_ERR_INTERNAL;
    }
    return result;
}

FanOutBatchResult submit_fanout_frames(
    EncoderQueue& queue,
    const std::vector<FanOutOutputSpec>& outputs,
    const uint8_t* const* rgba_frames,
    uint32_t frame_count,
    uint32_t src_width,
    uint32_t src_height,
    const float* interleaved_stereo_pcm,
    size_t audio_frames
) noexcept {
    FanOutBatchResult result;
    try {
        result.status = validate_outputs(outputs);
        if (result.status != NLE_OK) {
            return result;
        }
        if (frame_count > 0 && (!rgba_frames || src_width == 0 || src_height == 0)) {
            result.status = NLE_ERR_INVALID_ARG;
            return result;
        }
        if (audio_frames > 0 && !interleaved_stereo_pcm) {
            result.status = NLE_ERR_INVALID_ARG;
            return result;
        }

        for (const auto& out : outputs) {
            const NleEncoderJobConfig cfg = to_job_config(out, "");
            uint64_t id = 0;
            const NleStatus st = queue.submit_frames(
                cfg,
                rgba_frames,
                frame_count,
                src_width,
                src_height,
                interleaved_stereo_pcm,
                audio_frames,
                id
            );
            if (st != NLE_OK) {
                cancel_submitted(queue, result.job_ids);
                result.job_ids.clear();
                result.status = st;
                return result;
            }
            result.job_ids.push_back(id);
        }
        result.status = NLE_OK;
    } catch (...) {
        result.job_ids.clear();
        result.status = NLE_ERR_INTERNAL;
    }
    return result;
}

} // namespace nle::encoder
