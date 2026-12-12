#pragma once

#include "nle_engine_c_api.h"

#include <array>
#include <atomic>
#include <cstddef>
#include <cstdint>

namespace nle::audio {

struct ProBiquadCoeffs {
    float b0 = 1.0f;
    float b1 = 0.0f;
    float b2 = 0.0f;
    float a1 = 0.0f;
    float a2 = 0.0f;
};

struct ProBiquadState {
    float z1 = 0.0f;
    float z2 = 0.0f;
};

struct ProRackCoeffBank {
    std::array<ProBiquadCoeffs, 8> eq{};
    std::array<bool, 8> eq_enabled{};
    ProBiquadCoeffs deess_bp{};
    NleAudioProRackParams params{};
};

class AudioProRack {
public:
    AudioProRack(uint32_t sample_rate_hz, uint32_t channels) noexcept;

    NleStatus set_params(const NleAudioProRackParams& params) noexcept;

    /**
     * Real-time safe: zero heap allocations, zero mutexes, zero blocking.
     */
    NleStatus process(float* interleaved_pcm, size_t frame_count) noexcept;

    float gain_reduction_db() const noexcept {
        return gr_db_.load(std::memory_order_relaxed);
    }

private:
    static constexpr size_t kMaxCh = 2;
    static constexpr size_t kCombLen = 4096;
    static constexpr size_t kDelayLen = 96000; // up to 2.0s @ 48kHz

    uint32_t sample_rate_ = 48000;
    uint32_t channels_ = 2;

    std::array<ProRackCoeffBank, 2> banks_{};
    std::atomic<uint32_t> active_bank_{0};
    std::atomic<float> gr_db_{0.0f};

    // Audio-thread-only fixed DSP state (zero heap alloc)
    std::array<std::array<ProBiquadState, kMaxCh>, 8> eq_state_{};
    std::array<ProBiquadState, kMaxCh> deess_state_{};
    float comp_env_ = 0.0f;
    float deess_env_ = 0.0f;

    std::array<std::array<float, kCombLen>, kMaxCh> reverb_buf_{};
    size_t reverb_pos_ = 0;
    std::array<float, kMaxCh> reverb_lp_{};

    std::array<std::array<float, kDelayLen>, kMaxCh> delay_buf_{};
    size_t delay_pos_ = 0;
};

NleStatus compute_eq_frequency_response(
    const NleParamEqBand* bands,
    size_t band_count,
    uint32_t sample_rate_hz,
    const float* freqs_hz,
    float* out_mag_db,
    size_t point_count
) noexcept;

NleStatus apply_automation_gain_pan(
    float* interleaved_stereo_pcm,
    size_t frame_count,
    uint32_t sample_rate_hz,
    double start_time_sec,
    const NleAutomationPoint* vol_db_points,
    size_t vol_count,
    const NleAutomationPoint* pan_points,
    size_t pan_count
) noexcept;

NleStatus vocal_polish_and_normalize(
    float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t sample_rate_hz,
    float target_lufs,
    float& out_measured_lufs
) noexcept;

NleStatus time_stretch_wsola(
    const float* in_interleaved,
    size_t in_frames,
    uint32_t channels,
    uint32_t sample_rate_hz,
    float speed_ratio,
    float* out_interleaved,
    size_t max_out_frames,
    size_t& out_frames
) noexcept;

} // namespace nle::audio
