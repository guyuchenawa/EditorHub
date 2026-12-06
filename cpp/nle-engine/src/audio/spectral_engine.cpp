#include "audio/spectral_engine.hpp"

#include <algorithm>
#include <cmath>
#include <complex>
#include <cstring>
#include <numbers>
#include <vector>

namespace nle::audio {

NleStatus capture_noise_print(
    const float* noise_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    float* out_profile,
    size_t profile_len
) {
    if (!noise_pcm || !out_profile || frame_count == 0 || channels == 0 || !is_power_of_two_fft_size(fft_size)) {
        return NLE_ERR_INVALID_ARG;
    }
    const size_t bins = fft_size / 2 + 1;
    if (profile_len < bins) {
        return NLE_ERR_INVALID_ARG;
    }

    const uint32_t hop = fft_size / 4;
    const size_t num_frames = (frame_count <= fft_size) ? 1 : (1 + (frame_count - fft_size) / hop);
    const std::vector<float> win = make_hann_window(fft_size);
    std::vector<double> time_buf(fft_size, 0.0);
    std::vector<std::complex<double>> freq_buf;
    // Accumulate power (mag^2) then take RMS — more stable noise-print estimate than mean |X|.
    std::vector<double> power_accum(bins, 0.0);

    for (size_t f = 0; f < num_frames; ++f) {
        const size_t start = f * hop;
        for (uint32_t i = 0; i < fft_size; ++i) {
            const size_t idx = start + i;
            double mono = 0.0;
            if (idx < frame_count) {
                for (uint32_t c = 0; c < channels; ++c) {
                    mono += static_cast<double>(noise_pcm[idx * channels + c]);
                }
                mono /= static_cast<double>(channels);
            }
            time_buf[i] = mono * static_cast<double>(win[i]);
        }
        forward_rfft(time_buf, freq_buf);
        for (size_t b = 0; b < bins; ++b) {
            const double mag = std::abs(freq_buf[b]);
            power_accum[b] += mag * mag;
        }
    }
    for (size_t b = 0; b < bins; ++b) {
        out_profile[b] = static_cast<float>(std::sqrt(power_accum[b] / static_cast<double>(num_frames)));
    }
    return NLE_OK;
}

NleStatus spectral_denoise_with_print(
    const float* in_pcm,
    float* out_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    const float* noise_profile,
    size_t profile_len,
    float reduction_strength
) {
    if (!in_pcm || !out_pcm || !noise_profile || frame_count == 0 || channels == 0 || !is_power_of_two_fft_size(fft_size)) {
        return NLE_ERR_INVALID_ARG;
    }
    const size_t bins = fft_size / 2 + 1;
    if (profile_len < bins || !std::isfinite(reduction_strength)) {
        return NLE_ERR_INVALID_ARG;
    }
    const double strength = std::clamp(static_cast<double>(reduction_strength), 0.0, 1.0);
    const uint32_t hop = fft_size / 4;
    const std::vector<float> win = make_hann_window(fft_size);
    // Adaptive oversubtraction: stronger when a-posteriori SNR is low.
    const double alpha_max = 1.0 + 2.5 * strength;
    const double alpha_min = 1.0 + 0.5 * strength;
    const double floor_gain = 1.0 - 0.98 * strength;
    const double noise_bias = 0.15 * strength; // residual Wiener noise bias term

    std::vector<double> time_in(fft_size, 0.0);
    std::vector<double> time_out(fft_size, 0.0);
    std::vector<std::complex<double>> freq;
    std::vector<double> acc(frame_count + fft_size, 0.0);
    std::vector<double> norm(frame_count + fft_size, 0.0);
    std::vector<double> prev_gain(bins, 1.0);

    for (uint32_t ch = 0; ch < channels; ++ch) {
        std::fill(acc.begin(), acc.end(), 0.0);
        std::fill(norm.begin(), norm.end(), 0.0);
        std::fill(prev_gain.begin(), prev_gain.end(), 1.0);

        for (size_t pos = 0; pos < frame_count; pos += hop) {
            for (uint32_t i = 0; i < fft_size; ++i) {
                const size_t idx = pos + i;
                const double s = (idx < frame_count) ? static_cast<double>(in_pcm[idx * channels + ch]) : 0.0;
                time_in[i] = s * static_cast<double>(win[i]);
            }
            forward_rfft(time_in, freq);

            for (size_t b = 0; b < bins; ++b) {
                const double mag = std::abs(freq[b]);
                const double noise_mag = std::max(1e-12, static_cast<double>(noise_profile[b]));
                double gain = 1.0;
                if (mag > 1e-12) {
                    const double post_snr = (mag * mag) / (noise_mag * noise_mag + 1e-18);
                    const double alpha = alpha_min + (alpha_max - alpha_min) / (1.0 + post_snr);
                    const double sub = std::max(0.0, mag - alpha * noise_mag);
                    const double sig_pow = sub * sub;
                    const double noise_pow = noise_mag * noise_mag * (0.25 + noise_bias);
                    const double wiener = sig_pow / (sig_pow + noise_pow + 1e-18);
                    gain = std::max(floor_gain, wiener);
                }
                // Light temporal smoothing of gains to reduce musical noise.
                gain = 0.65 * gain + 0.35 * prev_gain[b];
                prev_gain[b] = gain;
                freq[b] *= gain;
            }

            inverse_irfft(freq, time_out, fft_size);
            for (uint32_t i = 0; i < fft_size; ++i) {
                const double w = static_cast<double>(win[i]);
                acc[pos + i] += time_out[i] * w;
                norm[pos + i] += w * w;
            }
        }

        for (size_t i = 0; i < frame_count; ++i) {
            const double d = norm[i] > 1e-6 ? norm[i] : 1.0;
            out_pcm[i * channels + ch] = static_cast<float>(acc[i] / d);
        }
    }
    return NLE_OK;
}

NleStatus spectral_attenuate_region(
    const float* in_pcm,
    float* out_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    uint32_t fft_size,
    const NleSpectralRegion& region
) {
    if (!in_pcm || !out_pcm || frame_count == 0 || sample_rate == 0 || channels == 0 || !is_power_of_two_fft_size(fft_size)) {
        return NLE_ERR_INVALID_ARG;
    }
    if (!std::isfinite(region.min_freq_hz) || !std::isfinite(region.max_freq_hz) ||
        !std::isfinite(region.attenuation_db) || region.max_freq_hz < region.min_freq_hz) {
        return NLE_ERR_INVALID_ARG;
    }
    const size_t bins = fft_size / 2 + 1;
    const uint32_t hop = fft_size / 4;
    const std::vector<float> win = make_hann_window(fft_size);
    const double atten_lin = std::pow(10.0, std::clamp(static_cast<double>(region.attenuation_db), -96.0, 12.0) / 20.0);
    const double hz_per_bin = static_cast<double>(sample_rate) / static_cast<double>(fft_size);
    const double min_hz = static_cast<double>(region.min_freq_hz);
    const double max_hz = static_cast<double>(region.max_freq_hz);
    // Soft raised-cosine taper width (~3 bins) at TF band edges to limit ringing.
    const double taper_hz = std::max(3.0 * hz_per_bin, 0.08 * std::max(1.0, max_hz - min_hz));
    const size_t fade_frames = static_cast<size_t>(std::max<uint32_t>(hop * 2, fft_size / 2));

    auto time_weight = [&](size_t center) -> double {
        if (center < region.start_frame || center > region.end_frame) {
            return 0.0;
        }
        const size_t from_start = center - region.start_frame;
        const size_t from_end = region.end_frame - center;
        const size_t edge = std::min(from_start, from_end);
        if (edge >= fade_frames || fade_frames == 0) {
            return 1.0;
        }
        const double u = static_cast<double>(edge) / static_cast<double>(fade_frames);
        return 0.5 - 0.5 * std::cos(std::numbers::pi_v<double> * u);
    };

    auto freq_mask = [&](double hz) -> double {
        if (hz < min_hz - taper_hz || hz > max_hz + taper_hz) {
            return 0.0;
        }
        if (hz >= min_hz && hz <= max_hz) {
            return 1.0;
        }
        if (hz < min_hz) {
            const double u = (hz - (min_hz - taper_hz)) / taper_hz;
            return 0.5 - 0.5 * std::cos(std::numbers::pi_v<double> * std::clamp(u, 0.0, 1.0));
        }
        const double u = ((max_hz + taper_hz) - hz) / taper_hz;
        return 0.5 - 0.5 * std::cos(std::numbers::pi_v<double> * std::clamp(u, 0.0, 1.0));
    };

    std::vector<double> time_in(fft_size, 0.0);
    std::vector<double> time_out(fft_size, 0.0);
    std::vector<std::complex<double>> freq;
    std::vector<double> acc(frame_count + fft_size, 0.0);
    std::vector<double> norm(frame_count + fft_size, 0.0);

    for (uint32_t ch = 0; ch < channels; ++ch) {
        std::fill(acc.begin(), acc.end(), 0.0);
        std::fill(norm.begin(), norm.end(), 0.0);

        for (size_t pos = 0; pos < frame_count; pos += hop) {
            const size_t center = pos + fft_size / 2;
            const double tw = time_weight(center);
            for (uint32_t i = 0; i < fft_size; ++i) {
                const size_t idx = pos + i;
                const double s = (idx < frame_count) ? static_cast<double>(in_pcm[idx * channels + ch]) : 0.0;
                time_in[i] = s * static_cast<double>(win[i]);
            }
            forward_rfft(time_in, freq);
            if (tw > 1e-6) {
                for (size_t b = 0; b < bins; ++b) {
                    const double hz = static_cast<double>(b) * hz_per_bin;
                    const double mask = freq_mask(hz) * tw;
                    if (mask > 1e-6) {
                        // Blend full-band pass (1) with attenuated gain inside the soft TF mask.
                        const double gain = 1.0 + mask * (atten_lin - 1.0);
                        freq[b] *= gain;
                    }
                }
            }
            inverse_irfft(freq, time_out, fft_size);
            for (uint32_t i = 0; i < fft_size; ++i) {
                const double w = static_cast<double>(win[i]);
                acc[pos + i] += time_out[i] * w;
                norm[pos + i] += w * w;
            }
        }

        for (size_t i = 0; i < frame_count; ++i) {
            const double d = norm[i] > 1e-6 ? norm[i] : 1.0;
            out_pcm[i * channels + ch] = static_cast<float>(acc[i] / d);
        }
    }
    return NLE_OK;
}

} // namespace nle::audio
