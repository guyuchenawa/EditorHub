#pragma once

#include "nle_engine_c_api.h"

#include <cstddef>
#include <cstdint>
#include <vector>

namespace nle::audio {

struct StftConfig {
    uint32_t sample_rate = 48000;
    uint32_t fft_size = 1024;
    uint32_t hop_size = 256;
    uint32_t channels = 2;
};

struct NoisePrintProfile {
    uint32_t fft_size = 1024;
    uint32_t sample_rate = 48000;
    std::vector<float> mean_power;
    std::vector<float> std_power;
};

struct SpectralPatch {
    double start_sec = 0.0;
    double end_sec = 0.0;
    float low_hz = 0.0f;
    float high_hz = 0.0f;
    float attenuation_db = -24.0f;
    float feather_ratio = 0.15f;
};

struct EbuR128Report {
    float momentary_lufs = -70.0f;
    float short_term_lufs = -70.0f;
    float integrated_lufs = -70.0f;
    float loudness_range_lu = 0.0f;
    float true_peak_dbtp = -120.0f;
};

struct SpectralProcessor {
    static NleStatus capture_noise_print(
        const float* interleaved_pcm,
        size_t frame_count,
        const StftConfig& cfg,
        NoisePrintProfile& out_profile
    ) noexcept;

    static NleStatus denoise_wiener(
        const float* in_pcm,
        float* out_pcm,
        size_t frame_count,
        const StftConfig& cfg,
        const NoisePrintProfile& profile,
        float reduction_strength,
        float spectral_floor_db = -30.0f
    ) noexcept;

    static NleStatus attenuate_patches(
        const float* in_pcm,
        float* out_pcm,
        size_t frame_count,
        const StftConfig& cfg,
        const std::vector<SpectralPatch>& patches
    ) noexcept;

    static NleStatus measure_ebu_r128(
        const float* interleaved_pcm,
        size_t frame_count,
        uint32_t sample_rate,
        uint32_t channels,
        EbuR128Report& out_report
    ) noexcept;
};

} // namespace nle::audio
