#pragma once

#include "nle_engine_c_api.h"

#include <cstddef>
#include <cstdint>
#include <vector>

namespace nle::audio {

bool has_pocketfft() noexcept;

/**
 * Computes STFT log-magnitude spectrogram (in dB, [-96, 0]) from mono or interleaved stereo PCM.
 * Output layout: `out_num_frames * out_num_bins` floats (row = time frame, col = freq bin).
 */
NleStatus compute_spectrogram_db(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    uint32_t hop_size,
    std::vector<float>& out_db,
    size_t& out_num_frames,
    size_t& out_num_bins
);

/**
 * Renders a time-frequency spectrogram heatmap directly into an RGBA8 image buffer
 * (width = time axis, height = frequency axis with low freq at bottom, high freq at top).
 */
NleStatus render_spectrogram_rgba8(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    uint32_t hop_size,
    uint32_t out_width,
    uint32_t out_height,
    uint8_t* out_rgba
);

/** Captures an average linear magnitude noise print profile of length `(fft_size / 2 + 1)`. */
NleStatus capture_noise_print(
    const float* noise_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    float* out_profile,
    size_t profile_len
);

/**
 * Applies overlap-add STFT spectral subtraction / Wiener denoising using a captured noise print.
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
 * Attenuates a specific time-frequency rectangular region on the STFT plane (Audition-style spectral repair).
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

/**
 * Measures EBU R128 / ITU-R BS.1770-4 K-weighted Loudness (Momentary, Short-Term, Integrated LUFS)
 * and 4x oversampled True Peak (dBTP).
 */
NleStatus measure_ebu_r128_loudness(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    NleLoudnessMetrics& out_metrics
) noexcept;

/**
 * Decodes a standard RIFF WAVE (.wav) file (PCM16, PCM24, or IEEE float32) into
 * interleaved stereo float32 PCM (capped at `max_frames`). Pure C++20, zero external deps.
 */
NleStatus decode_wav_file_stereo_f32(
    const char* input_wav_path_utf8,
    float* out_interleaved_stereo,
    size_t max_frames,
    size_t& out_frames_read,
    uint32_t& out_sample_rate
);

/**
 * Exports interleaved float32 PCM (1 or 2 channels) to a standard RIFF WAVE (.wav)
 * 16-bit signed PCM file. Pure C++20, zero external dependencies.
 */
NleStatus export_wav_file_f32(
    const char* output_wav_path_utf8,
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels
);

} // namespace nle::audio
