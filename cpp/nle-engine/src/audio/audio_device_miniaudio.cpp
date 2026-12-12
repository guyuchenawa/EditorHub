#include "audio/audio_engine.hpp"

#include <new>

#ifdef NLE_HAS_MINIAUDIO

#define MA_NO_DECODING
#define MA_NO_ENCODING
#define MA_NO_RESOURCE_MANAGER
#define MA_NO_NODE_GRAPH
#define MA_NO_ENGINE
#define MA_NO_GENERATION

#if defined(__clang__)
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wall"
#pragma clang diagnostic ignored "-Wextra"
#pragma clang diagnostic ignored "-Wpedantic"
#elif defined(__GNUC__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wall"
#pragma GCC diagnostic ignored "-Wextra"
#pragma GCC diagnostic ignored "-Wpedantic"
#pragma GCC diagnostic ignored "-Wunused-function"
#pragma GCC diagnostic ignored "-Wunused-parameter"
#pragma GCC diagnostic ignored "-Wmissing-field-initializers"
#pragma GCC diagnostic ignored "-Wtype-limits"
#pragma GCC diagnostic ignored "-Wcast-function-type"
#pragma GCC diagnostic ignored "-Wmaybe-uninitialized"
#pragma GCC diagnostic ignored "-Wstringop-overflow"
#endif

#define MINIAUDIO_IMPLEMENTATION
#include "miniaudio.h"

#if defined(__clang__)
#pragma clang diagnostic pop
#elif defined(__GNUC__)
#pragma GCC diagnostic pop
#endif

#endif // NLE_HAS_MINIAUDIO

namespace nle::audio {

struct AudioDeviceBackend {
#ifdef NLE_HAS_MINIAUDIO
    ma_device device{};
    bool initialized = false;
#endif
};

#ifdef NLE_HAS_MINIAUDIO
namespace {

void miniaudio_data_callback(
    ma_device* device,
    void* output,
    const void* input,
    ma_uint32 frame_count
) {
    (void)input;
    if (!device || !output || frame_count == 0) {
        return;
    }
    auto* engine = static_cast<AudioEngine*>(device->pUserData);
    if (!engine) {
        return;
    }
    engine->render_mix_device(static_cast<float*>(output), static_cast<size_t>(frame_count));
}

void miniaudio_capture_callback(
    ma_device* device,
    void* output,
    const void* input,
    ma_uint32 frame_count
) {
    (void)output;
    if (!device || !input || frame_count == 0) {
        return;
    }
    auto* engine = static_cast<AudioEngine*>(device->pUserData);
    if (!engine) {
        return;
    }
    engine->on_capture_frames(static_cast<const float*>(input), static_cast<size_t>(frame_count));
}

} // namespace
#endif

void AudioDeviceDeleter::operator()(AudioDeviceBackend* backend) const noexcept {
    if (!backend) {
        return;
    }
#ifdef NLE_HAS_MINIAUDIO
    if (backend->initialized) {
        ma_device_uninit(&backend->device);
        backend->initialized = false;
    }
#endif
    delete backend;
}

bool AudioEngine::has_miniaudio() noexcept {
#ifdef NLE_HAS_MINIAUDIO
    return true;
#else
    return false;
#endif
}

NleStatus AudioEngine::start_device() noexcept {
#ifdef NLE_HAS_MINIAUDIO
    std::lock_guard<std::mutex> lock(device_mutex_);
    if (device_running_.load(std::memory_order_acquire) && device_backend_) {
        return NLE_OK;
    }

    std::unique_ptr<AudioDeviceBackend, AudioDeviceDeleter> backend(new (std::nothrow) AudioDeviceBackend());
    if (!backend) {
        return NLE_ERR_OUT_OF_MEMORY;
    }

    ma_device_config config = ma_device_config_init(ma_device_type_playback);
    config.playback.format = ma_format_f32;
    config.playback.channels = channels_;
    config.sampleRate = sample_rate_;
    config.dataCallback = &miniaudio_data_callback;
    config.pUserData = this;

    if (ma_device_init(nullptr, &config, &backend->device) != MA_SUCCESS) {
        return NLE_ERR_IO;
    }
    backend->initialized = true;

    // Mark running before ma_device_start so external nle_audio_render_mix cannot race the callback.
    device_running_.store(true, std::memory_order_release);
    if (ma_device_start(&backend->device) != MA_SUCCESS) {
        device_running_.store(false, std::memory_order_release);
        return NLE_ERR_IO;
    }

    device_backend_ = std::move(backend);
    return NLE_OK;
#else
    return NLE_ERR_UNSUPPORTED;
#endif
}

void AudioEngine::stop_device() noexcept {
    std::lock_guard<std::mutex> lock(device_mutex_);
    device_backend_.reset();
    device_running_.store(false, std::memory_order_release);
}

void AudioEngine::on_capture_frames(const float* in_interleaved, size_t frame_count) noexcept {
    if (!in_interleaved || frame_count == 0) {
        return;
    }
    capture_ring_.push_frames(in_interleaved, frame_count);
    float peak = 0.0f;
    const size_t n = frame_count * static_cast<size_t>(channels_);
    for (size_t i = 0; i < n; ++i) {
        const float a = in_interleaved[i] < 0.0f ? -in_interleaved[i] : in_interleaved[i];
        if (a > peak) peak = a;
    }
    const float db = (peak > 1e-6f) ? (20.0f * __builtin_log10f(peak)) : -96.0f;
    capture_level_db_.store(db, std::memory_order_relaxed);
}

NleStatus AudioEngine::start_capture() noexcept {
#ifdef NLE_HAS_MINIAUDIO
    std::lock_guard<std::mutex> lock(device_mutex_);
    if (capture_running_.load(std::memory_order_acquire) && capture_backend_) {
        return NLE_OK;
    }
    std::unique_ptr<AudioDeviceBackend, AudioDeviceDeleter> backend(new (std::nothrow) AudioDeviceBackend());
    if (!backend) {
        return NLE_ERR_OUT_OF_MEMORY;
    }
    ma_device_config config = ma_device_config_init(ma_device_type_capture);
    config.capture.format = ma_format_f32;
    config.capture.channels = channels_;
    config.sampleRate = sample_rate_;
    config.dataCallback = &miniaudio_capture_callback;
    config.pUserData = this;

    if (ma_device_init(nullptr, &config, &backend->device) != MA_SUCCESS) {
        return NLE_ERR_IO;
    }
    backend->initialized = true;
    capture_running_.store(true, std::memory_order_release);
    if (ma_device_start(&backend->device) != MA_SUCCESS) {
        capture_running_.store(false, std::memory_order_release);
        return NLE_ERR_IO;
    }
    capture_backend_ = std::move(backend);
    return NLE_OK;
#else
    return NLE_ERR_UNSUPPORTED;
#endif
}

void AudioEngine::stop_capture() noexcept {
    std::lock_guard<std::mutex> lock(device_mutex_);
    capture_backend_.reset();
    capture_running_.store(false, std::memory_order_release);
}

void miniaudio_capture_callback(
    ma_device* device,
    void* output,
    const void* input,
    ma_uint32 frame_count
) {
    (void)output;
    if (!device || !input || frame_count == 0) {
        return;
    }
    auto* engine = static_cast<AudioEngine*>(device->pUserData);
    if (!engine) {
        return;
    }
    engine->on_capture_frames(static_cast<const float*>(input), static_cast<size_t>(frame_count));
}

} // namespace nle::audio
