#pragma once

#include "audio/loudness_meter.hpp"

#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

namespace nle::audio {

struct StftConfig {
    uint32_t sample_rate = 48000;
    uint32_t fft_size = 1024; // power of 2 in [256, 8192]
    uint32_t hop_size = 256;  // 75% overlap Hann COLA by default
    uint32_t channels = 2;
};

struct NoisePrintProfile {
    uint32_t fft_size = 1024;
    uint32_t sample_rate = 48000;
    std::vector<float> mean_power; // size = fft_size / 2 + 1
    std::vector<float> std_power;  // size = fft_size / 2 + 1
};

struct SpectralPatch {
    double start_sec = 0.0;
    double end_sec = 0.0;
    float low_hz = 0.0f;
    float high_hz = 0.0f;
    float attenuation_db = -24.0f; // <= 0.0 dB
    float feather_ratio = 0.15f;   // cosine taper at edges [0.0, 0.45]
};

/**
 * Studio STFT spectral repair + EBU R128 loudness facade.
 * PocketFFT when NLE_HAS_POCKETFFT, else radix-2 Cooley–Tukey.
 */
class SpectralProcessor {
public:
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

    /** Renders a log-magnitude spectrogram heatmap (magma) into RGBA8. */
    static NleStatus render_heatmap_rgba8(
        const float* interleaved_pcm,
        size_t frame_count,
        const StftConfig& cfg,
        uint32_t out_width,
        uint32_t out_height,
        uint8_t* out_rgba
    ) noexcept;
};

bool spectral_processor_has_pocketfft() noexcept;

} // namespace nle::audio
