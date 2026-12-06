#pragma once

#include "nle_engine_c_api.h"

#include "media/media_engine.hpp" // MediaEngine::export_video_audio

#include <atomic>
#include <condition_variable>
#include <cstdint>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

namespace nle::media {

/**
 * Background AV encode job with cooperative cancellation and progress snapshots.
 * Pixel/PCM buffers are borrowed for the lifetime of the running job.
 */
class EncoderJob {
public:
    explicit EncoderJob(MediaEngine* engine);
    ~EncoderJob();

    EncoderJob(const EncoderJob&) = delete;
    EncoderJob& operator=(const EncoderJob&) = delete;

    NleStatus set_progress_callback(NleEncoderProgressCallback callback, void* user_data);
    NleStatus start(
        const std::string& output_path,
        const NleMediaExportConfig& config,
        const uint8_t* const* video_frames_rgba8,
        size_t video_frame_count,
        const float* interleaved_audio_pcm,
        size_t audio_frame_count
    );
    NleStatus cancel();
    NleEncoderProgress progress() const noexcept;
    NleStatus wait(uint32_t timeout_ms);

private:
    void worker_main();
    void publish_progress(NleEncoderState state, NleStatus status, bool invoke_callback);
    void join_worker();

    MediaEngine* engine_ = nullptr;

    mutable std::mutex mutex_;
    std::condition_variable cv_;
    std::thread worker_;
    bool worker_joined_ = true;

    std::atomic<bool> cancel_requested_{false};
    std::atomic<uint32_t> state_{static_cast<uint32_t>(NLE_ENCODER_IDLE)};
    std::atomic<uint32_t> frames_encoded_{0};
    std::atomic<uint32_t> frames_total_{0};
    std::atomic<NleStatus> last_status_{NLE_OK};

    NleEncoderProgressCallback callback_ = nullptr;
    void* callback_user_ = nullptr;

    std::string output_path_;
    NleMediaExportConfig config_{};
    std::vector<const uint8_t*> frame_ptrs_;
    const float* pcm_ = nullptr;
    size_t pcm_frames_ = 0;
};

} // namespace nle::media
