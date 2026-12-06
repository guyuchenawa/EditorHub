#pragma once

#include "nle_engine_c_api.h"

#include <atomic>
#include <condition_variable>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

namespace nle::encoder {

/**
 * Probes runtime availability of LGPL-safe hardware-first video & audio encoders.
 */
NleStatus probe_capabilities(NleEncoderCapabilities& out_caps) noexcept;

struct OwnedJobConfig {
    std::string input_path;
    std::string output_path;
    std::string container_format;
    NleEncoderVideoCodec video_codec = NLE_ENC_VIDEO_H264;
    NleEncoderAudioCodec audio_codec = NLE_ENC_AUDIO_AAC;
    uint32_t width = 1280;
    uint32_t height = 720;
    uint32_t fps_num = 30;
    uint32_t fps_den = 1;
    NleEncoderScaleMode scale_mode = NLE_ENC_SCALE_FIT_LETTERBOX;
    NleEncoderRateControl rate_control = NLE_ENC_RC_VBR;
    uint32_t video_bitrate_kbps = 8000;
    uint32_t crf = 22;
    uint32_t audio_sample_rate = 48000;
    uint32_t audio_channels = 2;
    uint32_t audio_bitrate_kbps = 192;
    std::string lut_cube_path;
    std::string watermark_text;
    bool burn_timecode = false;
    uint32_t synthetic_frame_count = 0;
};

struct EncoderJob {
    uint64_t id = 0;
    OwnedJobConfig config;

    // Optional pre-captured RGBA8 frames + stereo PCM for direct timeline/studio snapshots
    std::vector<std::vector<uint8_t>> direct_frames;
    uint32_t direct_src_width = 0;
    uint32_t direct_src_height = 0;
    std::vector<float> direct_audio_pcm;

    // Atomic/lock-free telemetry updated continuously by worker thread
    std::atomic<uint32_t> state{static_cast<uint32_t>(NLE_ENC_JOB_QUEUED)};
    std::atomic<float> progress_pct{0.0f};
    std::atomic<float> fps{0.0f};
    std::atomic<float> speed_x{0.0f};
    std::atomic<double> elapsed_sec{0.0};
    std::atomic<double> eta_sec{0.0};
    std::atomic<uint64_t> output_bytes{0};
    std::atomic<uint32_t> is_hardware{0};

    std::atomic<bool> cancel_requested{false};
    std::atomic<bool> pause_requested{false};

    mutable std::mutex meta_mutex;
    std::string selected_encoder;
    std::string error_message;

    NleEncoderJobTelemetry snapshot_telemetry() const;
};

/**
 * Non-blocking Adobe Media Encoder-class C++20 background render & batch transcoding queue.
 * Uses std::jthread workers, LGPL-safe HW->SW runtime fallback, and atomic per-job telemetry.
 */
class EncoderQueue {
public:
    explicit EncoderQueue(uint32_t max_concurrency = 1);
    ~EncoderQueue();

    EncoderQueue(const EncoderQueue&) = delete;
    EncoderQueue& operator=(const EncoderQueue&) = delete;

    NleStatus set_concurrency(uint32_t max_concurrency);
    NleStatus submit(const NleEncoderJobConfig& config, uint64_t& out_job_id);
    NleStatus submit_frames(
        const NleEncoderJobConfig& config,
        const uint8_t* const* rgba_frames,
        uint32_t frame_count,
        uint32_t src_width,
        uint32_t src_height,
        const float* interleaved_stereo_pcm,
        size_t audio_frames,
        uint64_t& out_job_id
    );

    NleStatus start();
    NleStatus pause_all();
    NleStatus resume_all();
    NleStatus pause_job(uint64_t job_id);
    NleStatus resume_job(uint64_t job_id);
    NleStatus cancel_job(uint64_t job_id);
    NleStatus retry_job(uint64_t job_id);
    NleStatus move_job(uint64_t job_id, uint32_t target_index);
    NleStatus clear_finished();

    NleStatus get_job_telemetry(uint64_t job_id, NleEncoderJobTelemetry& out_tel) const;
    NleStatus snapshot(NleEncoderJobTelemetry* out_items, size_t max_items, size_t& out_count) const;

private:
    void worker_loop(std::stop_token stoken, uint32_t worker_index);
    void execute_job(const std::shared_ptr<EncoderJob>& job, std::stop_token stoken);
    bool wait_if_paused(const std::shared_ptr<EncoderJob>& job, std::stop_token stoken);

    mutable std::mutex queue_mutex_;
    std::condition_variable cv_;
    std::vector<std::shared_ptr<EncoderJob>> jobs_;
    std::vector<std::jthread> workers_;
    uint64_t next_job_id_ = 1;
    uint32_t max_concurrency_ = 1;
    std::atomic<bool> queue_running_{false};
    std::atomic<bool> global_paused_{false};
    std::atomic<bool> shutting_down_{false};
};

} // namespace nle::encoder
