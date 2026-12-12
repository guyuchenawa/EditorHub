#pragma once

#include "nle_engine_c_api.h"

#include <array>
#include <atomic>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <mutex>
#include <vector>

namespace nle::midi {
class MidiEngine;
}

namespace nle::audio {

struct AudioDeviceBackend;

struct AudioDeviceDeleter {
    void operator()(AudioDeviceBackend* backend) const noexcept;
};

struct BiquadCoeffs {
    float b0 = 1.0f;
    float b1 = 0.0f;
    float b2 = 0.0f;
    float a1 = 0.0f;
    float a2 = 0.0f;
};

struct BiquadState {
    float z1 = 0.0f;
    float z2 = 0.0f;
};

struct EqCoeffBank {
    BiquadCoeffs low;
    BiquadCoeffs mid;
    BiquadCoeffs high;
    bool active = false;
};

/**
 * Lock-free Single-Producer Single-Consumer (SPSC) ring buffer for interleaved f32 audio frames.
 * Real-time safe: zero heap allocations, zero mutexes during push/pop.
 */
class LockFreeAudioRingBuffer {
public:
    LockFreeAudioRingBuffer(size_t capacity_frames, uint32_t channels);

    /** Producer-only: writes up to `frame_count` frames without blocking. */
    size_t push_frames(const float* interleaved_src, size_t frame_count) noexcept;

    /** Consumer-only (real-time audio callback): reads up to `frame_count` frames without blocking. */
    size_t pop_frames(float* interleaved_dst, size_t frame_count) noexcept;

    size_t capacity_frames() const noexcept { return capacity_frames_; }
    uint32_t channels() const noexcept { return channels_; }

private:
    size_t capacity_frames_ = 0;
    size_t mask_ = 0; // power-of-two capacity - 1
    uint32_t channels_ = 2;
    std::vector<float> buffer_;

    alignas(64) std::atomic<size_t> write_pos_{0};
    alignas(64) std::atomic<size_t> read_pos_{0};
};

class AudioEngine {
public:
    AudioEngine(uint32_t sample_rate, uint32_t channels, size_t ring_capacity_frames);
    ~AudioEngine() noexcept;

    AudioEngine(const AudioEngine&) = delete;
    AudioEngine& operator=(const AudioEngine&) = delete;

    uint32_t sample_rate() const noexcept { return sample_rate_; }
    uint32_t channels() const noexcept { return channels_; }
    nle::midi::MidiEngine* midi_engine() noexcept { return midi_engine_.get(); }
    const nle::midi::MidiEngine* midi_engine() const noexcept { return midi_engine_.get(); }

    uint64_t clock_samples() const noexcept;
    double clock_seconds() const noexcept;
    void reset_clock(uint64_t sample_pos) noexcept;

    NleStatus set_dsp(const NleDspParams& params) noexcept;
    NleStatus set_dsp_chain(const NleDspChainParams& params) noexcept;
    void get_meter_levels(NleAudioMeterLevels& out_levels) const noexcept;

    size_t push_pcm(const float* interleaved, size_t frame_count) noexcept;

    /**
     * External consumer path (`nle_audio_render_mix`):
     * Rejects calls with NLE_ERR_INTERNAL while the live audio device is running
     * to preserve the SPSC single-consumer invariant.
     */
    NleStatus render_mix_external(float* out_interleaved, size_t frame_count) noexcept;

    /**
     * Real-time audio device callback core: strictly lock-free and allocation-free.
     * Drains ring buffer, applies 3-band EQ, denoiser gate, compressor, gain, soft limiter,
     * updates atomic VU meters, zeroes underruns, and advances Master Audio Clock.
     */
    void render_mix_device(float* out_interleaved, size_t frame_count) noexcept;

    static bool has_miniaudio() noexcept;
    NleStatus start_device() noexcept;
    void stop_device() noexcept;
    bool is_device_running() const noexcept;

    // Lock-free Mic Capture (S_audio_pro_enrich)
    NleStatus start_capture() noexcept;
    void stop_capture() noexcept;
    bool is_capture_running() const noexcept {
        return capture_running_.load(std::memory_order_acquire);
    }
    size_t read_captured_pcm(float* out_interleaved, size_t max_frames) noexcept {
        return capture_ring_.pop_frames(out_interleaved, max_frames);
    }
    float capture_level_db() const noexcept {
        return capture_level_db_.load(std::memory_order_relaxed);
    }
    void on_capture_frames(const float* in_interleaved, size_t frame_count) noexcept;

    static NleStatus mix_tracks(
        const NleAudioMixTrack* tracks,
        size_t track_count,
        float* out_interleaved_stereo,
        size_t frame_count
    ) noexcept;

    static NleStatus compute_peaks(
        const float* interleaved_pcm,
        size_t frame_count,
        uint32_t channels,
        size_t frames_per_bin,
        NlePeakBin* out_bins,
        size_t max_bins,
        size_t& out_bin_count
    ) noexcept;

private:
    static constexpr size_t kMaxChannels = 8;

    void render_mix_core(float* out_interleaved, size_t frame_count) noexcept;

    uint32_t sample_rate_ = 48000;
    uint32_t channels_ = 2;
    LockFreeAudioRingBuffer ring_;

    alignas(64) std::atomic<uint64_t> master_clock_samples_{0};
    std::atomic<float> linear_gain_{1.0f};
    std::atomic<float> limiter_ceiling_{0.98f};
    std::atomic<bool> muted_{false};

    // Lock-free double-buffered 3-band biquad EQ coefficients
    std::array<EqCoeffBank, 2> eq_banks_{};
    std::atomic<uint32_t> active_eq_bank_{0};

    // Compressor & denoiser parameters (lock-free atomics)
    std::atomic<float> comp_threshold_lin_{1.0f};
    std::atomic<float> comp_ratio_{1.0f};
    std::atomic<float> denoise_floor_lin_{0.001f};
    std::atomic<float> denoise_strength_{0.0f};

    // Consumer-thread-only DSP filter state (zero heap allocations)
    std::array<BiquadState, kMaxChannels> low_state_{};
    std::array<BiquadState, kMaxChannels> mid_state_{};
    std::array<BiquadState, kMaxChannels> high_state_{};
    float comp_env_ = 0.0f;
    float gate_env_ = 1.0f;

    // Lock-free VU meter levels
    std::atomic<float> meter_peak_l_{0.0f};
    std::atomic<float> meter_peak_r_{0.0f};
    std::atomic<float> meter_rms_l_{0.0f};
    std::atomic<float> meter_rms_r_{0.0f};

    std::atomic<bool> device_running_{false};
    LockFreeAudioRingBuffer capture_ring_{65536, 2};
    std::atomic<bool> capture_running_{false};
    std::atomic<float> capture_level_db_{-96.0f};

    // Embedded lock-free MIDI engine (destroyed AFTER device_backend_ stops)
    std::unique_ptr<nle::midi::MidiEngine> midi_engine_;

    mutable std::mutex device_mutex_;
    // Declared AFTER ring_ and master_clock_samples_ so even fallback member destruction
    // stops and joins the audio callback thread before ring_ / clock are destroyed.
    std::unique_ptr<AudioDeviceBackend, AudioDeviceDeleter> device_backend_;
    std::unique_ptr<AudioDeviceBackend, AudioDeviceDeleter> capture_backend_;
};

} // namespace nle::audio
