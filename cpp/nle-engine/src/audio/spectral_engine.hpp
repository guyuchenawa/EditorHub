#pragma once

#include "nle_engine_c_api.h"
#include "audio/spectral_processor.hpp"

#include <cstddef>
#include <cstdint>
#include <vector>

namespace nle::audio {

inline bool has_pocketfft() noexcept {
    return processor_has_pocketfft();
}

inline NleStatus compute_spectrogram_db(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    uint32_t hop_size,
    std::vector<float>& out_db,
    size_t& out_num_frames,
    size_t& out_num_bins
) {
    return compute_stft_spectrogram_db(
        interleaved_pcm, frame_count, channels, fft_size, hop_size, out_db, out_num_frames, out_num_bins
    );
}

inline NleStatus render_spectrogram_rgba8(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    uint32_t hop_size,
    uint32_t out_width,
    uint32_t out_height,
    uint8_t* out_rgba
) {
    return render_stft_spectrogram_rgba8(
        interleaved_pcm, frame_count, channels, fft_size, hop_size, out_width, out_height, out_rgba
    );
}

/**
 * Captures an RMS-magnitude noise print profile of length `(fft_size / 2 + 1)`
 * (sqrt of mean STFT power per bin — stable for Wiener / spectral subtraction).
 */
NleStatus capture_noise_print(
    const float* noise_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    float* out_profile,
    size_t profile_len
);

/**
 * Applies overlap-add STFT adaptive oversubtraction + Wiener denoising using a captured noise print.
 * Temporal gain smoothing reduces musical noise; `reduction_strength` in [0, 1].
 */
NleStatus spectral_denoise_with_print(
    const float* in_pcm,
    float* out_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    const float* noise_profile,
    size_t profile_len,
    float reduction_strength
);

/**
 * Soft-edged time-frequency region attenuation on the STFT plane (Audition-style spectral repair).
 * Raised-cosine tapers on time and frequency edges limit ringing while removing interferers.
 */
NleStatus spectral_attenuate_region(
    const float* in_pcm,
    float* out_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    uint32_t fft_size,
    const NleSpectralRegion& region
);

} // namespace nle::audio
