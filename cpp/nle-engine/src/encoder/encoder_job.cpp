#include "encoder/encoder_job.hpp"

#include <chrono>
#include <filesystem>
#include <utility>

namespace nle::media {

EncoderJob::EncoderJob(MediaEngine* engine) : engine_(engine) {}

EncoderJob::~EncoderJob() {
    cancel_requested_.store(true, std::memory_order_release);
    join_worker();
}

void EncoderJob::join_worker() {
    if (worker_.joinable()) {
        worker_.join();
    }
    worker_joined_ = true;
}

NleStatus EncoderJob::set_progress_callback(NleEncoderProgressCallback callback, void* user_data) {
    std::lock_guard<std::mutex> lock(mutex_);
    if (state_.load(std::memory_order_acquire) == static_cast<uint32_t>(NLE_ENCODER_RUNNING)) {
        return NLE_ERR_INVALID_ARG;
    }
    callback_ = callback;
    callback_user_ = user_data;
    return NLE_OK;
}

NleEncoderProgress EncoderJob::progress() const noexcept {
    NleEncoderProgress p{};
    const uint32_t total = frames_total_.load(std::memory_order_acquire);
    const uint32_t done = frames_encoded_.load(std::memory_order_acquire);
    p.state = static_cast<NleEncoderState>(state_.load(std::memory_order_acquire));
    p.frames_encoded = done;
    p.frames_total = total;
    p.progress_01 = (total == 0) ? 0.0f : static_cast<float>(done) / static_cast<float>(total);
    if (p.progress_01 > 1.0f) {
        p.progress_01 = 1.0f;
    }
    p.last_status = last_status_.load(std::memory_order_acquire);
    return p;
}

void EncoderJob::publish_progress(NleEncoderState state, NleStatus status, bool invoke_callback) {
    state_.store(static_cast<uint32_t>(state), std::memory_order_release);
    last_status_.store(status, std::memory_order_release);

    NleEncoderProgressCallback cb = nullptr;
    void* user = nullptr;
    {
        std::lock_guard<std::mutex> lock(mutex_);
        cb = callback_;
        user = callback_user_;
    }

    // Invoke outside the mutex so callbacks may cancel/get_progress safely.
    // Callbacks must not call wait()/destroy()/start().
    if (invoke_callback && cb) {
        const NleEncoderProgress snap = progress();
        cb(user, &snap);
    }
    cv_.notify_all();
}

NleStatus EncoderJob::start(
    const std::string& output_path,
    const NleMediaExportConfig& config,
    const uint8_t* const* video_frames_rgba8,
    size_t video_frame_count,
    const float* interleaved_audio_pcm,
    size_t audio_frame_count
) {
    if (!engine_ || output_path.empty()) {
        return NLE_ERR_INVALID_ARG;
    }
    const bool has_video = video_frames_rgba8 != nullptr && video_frame_count > 0;
    const bool has_audio = interleaved_audio_pcm != nullptr && audio_frame_count > 0;
    if (!has_video && !has_audio) {
        return NLE_ERR_INVALID_ARG;
    }

    {
        std::lock_guard<std::mutex> lock(mutex_);
        if (state_.load(std::memory_order_acquire) == static_cast<uint32_t>(NLE_ENCODER_RUNNING)) {
            return NLE_ERR_INVALID_ARG;
        }
    }
    // Join any previous worker without holding mutex_ (worker may need the lock to finish).
    join_worker();

    {
        std::lock_guard<std::mutex> lock(mutex_);
        if (state_.load(std::memory_order_acquire) == static_cast<uint32_t>(NLE_ENCODER_RUNNING)) {
            return NLE_ERR_INVALID_ARG;
        }

        output_path_ = output_path;
        config_ = config;
        frame_ptrs_.clear();
        if (has_video) {
            frame_ptrs_.assign(video_frames_rgba8, video_frames_rgba8 + video_frame_count);
        }
        pcm_ = interleaved_audio_pcm;
        pcm_frames_ = audio_frame_count;

        cancel_requested_.store(false, std::memory_order_release);
        frames_encoded_.store(0, std::memory_order_release);
        frames_total_.store(
            has_video ? static_cast<uint32_t>(video_frame_count) : 1u,
            std::memory_order_release
        );
        last_status_.store(NLE_OK, std::memory_order_release);
        state_.store(static_cast<uint32_t>(NLE_ENCODER_RUNNING), std::memory_order_release);
        worker_joined_ = false;
    }

    try {
        worker_ = std::thread([this]() { worker_main(); });
    } catch (...) {
        state_.store(static_cast<uint32_t>(NLE_ENCODER_FAILED), std::memory_order_release);
        last_status_.store(NLE_ERR_INTERNAL, std::memory_order_release);
        worker_joined_ = true;
        cv_.notify_all();
        return NLE_ERR_INTERNAL;
    }
    return NLE_OK;
}

void EncoderJob::worker_main() {
    publish_progress(NLE_ENCODER_RUNNING, NLE_OK, true);

    const auto on_progress = [this](uint32_t done, uint32_t /*total*/) {
        frames_encoded_.store(done, std::memory_order_release);
        publish_progress(NLE_ENCODER_RUNNING, NLE_OK, true);
    };

    NleStatus st = NLE_ERR_INTERNAL;
    try {
        st = engine_->export_video_audio(
            output_path_,
            config_,
            frame_ptrs_.empty() ? nullptr : frame_ptrs_.data(),
            frame_ptrs_.size(),
            pcm_,
            pcm_frames_,
            &cancel_requested_,
            on_progress
        );
    } catch (...) {
        st = NLE_ERR_INTERNAL;
    }

    if (st == NLE_ERR_CANCELLED || cancel_requested_.load(std::memory_order_acquire)) {
        std::error_code ec;
        std::filesystem::remove(output_path_, ec);
        publish_progress(NLE_ENCODER_CANCELLED, NLE_ERR_CANCELLED, true);
        return;
    }
    if (st != NLE_OK) {
        publish_progress(NLE_ENCODER_FAILED, st, true);
        return;
    }
    frames_encoded_.store(frames_total_.load(std::memory_order_acquire), std::memory_order_release);
    publish_progress(NLE_ENCODER_COMPLETED, NLE_OK, true);
}

NleStatus EncoderJob::cancel() {
    cancel_requested_.store(true, std::memory_order_release);
    return NLE_OK;
}

NleStatus EncoderJob::wait(uint32_t timeout_ms) {
    {
        std::unique_lock<std::mutex> lock(mutex_);
        const auto done = [this]() {
            const auto s = state_.load(std::memory_order_acquire);
            return s != static_cast<uint32_t>(NLE_ENCODER_RUNNING);
        };
        if (timeout_ms == 0) {
            cv_.wait(lock, done);
        } else if (!cv_.wait_for(lock, std::chrono::milliseconds(timeout_ms), done)) {
            return NLE_ERR_IO;
        }
    }
    join_worker();
    const auto st = state_.load(std::memory_order_acquire);
    if (st == static_cast<uint32_t>(NLE_ENCODER_COMPLETED) ||
        st == static_cast<uint32_t>(NLE_ENCODER_CANCELLED) ||
        st == static_cast<uint32_t>(NLE_ENCODER_IDLE)) {
        return NLE_OK;
    }
    return last_status_.load(std::memory_order_acquire);
}

} // namespace nle::media
