#pragma once

#include "nle_engine_c_api.h"

#include <complex>
#include <cstddef>
#include <cstdint>
#include <vector>

namespace nle::audio {

/** True when compiled with PocketFFT (`NLE_HAS_POCKETFFT`); otherwise radix-2 fallback. */
bool processor_has_pocketfft() noexcept;

bool is_power_of_two_fft_size(uint32_t n) noexcept;

/** Periodic Hann window of length `n` (COLA at hop = n/4 when used with matching OLA). */
std::vector<float> make_hann_window(uint32_t n);

/** Real forward FFT → Hermitian spectrum of length `n/2+1`. */
void forward_rfft(const std::vector<double>& time_in, std::vector<std::complex<double>>& freq_out);

/** Inverse real FFT from Hermitian spectrum; `n` is the time-domain length. */
void inverse_irfft(const std::vector<std::complex<double>>& freq_in, std::vector<double>& time_out, size_t n);

/**
 * STFT log-magnitude spectrogram in dB (clamped to [-96, 0]).
 * Uses a Hann analysis window with hop_size (default fft_size/4 for 75% overlap / COLA).
 * Layout: `out_num_frames * out_num_bins` (row = time frame, col = frequency bin).
 */
NleStatus compute_stft_spectrogram_db(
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
 * Renders an STFT Hann-windowed spectrogram heatmap into an RGBA8 buffer
 * (width = time, height = frequency with low at bottom / high at top). Magma palette.
 */
NleStatus render_stft_spectrogram_rgba8(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    uint32_t hop_size,
    uint32_t out_width,
    uint32_t out_height,
    uint8_t* out_rgba
);

} // namespace nle::audio
