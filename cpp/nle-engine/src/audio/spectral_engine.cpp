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
    std::vector<double> accum(bins, 0.0);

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
            accum[b] += std::abs(freq_buf[b]);
        }
    }
    for (size_t b = 0; b < bins; ++b) {
        out_profile[b] = static_cast<float>(accum[b] / static_cast<double>(num_frames));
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

    std::vector<double> time_in(fft_size, 0.0);
    std::vector<double> time_out(fft_size, 0.0);
    std::vector<std::complex<double>> freq;
    std::vector<double> acc(frame_count + fft_size, 0.0);
    std::vector<double> norm(frame_count + fft_size, 0.0);

    for (uint32_t ch = 0; ch < channels; ++ch) {
        std::fill(acc.begin(), acc.end(), 0.0);
        std::fill(norm.begin(), norm.end(), 0.0);

        for (size_t pos = 0; pos < frame_count; pos += hop) {
            for (uint32_t i = 0; i < fft_size; ++i) {
                const size_t idx = pos + i;
                const double s = (idx < frame_count) ? static_cast<double>(in_pcm[idx * channels + ch]) : 0.0;
                time_in[i] = s * static_cast<double>(win[i]);
            }
            forward_rfft(time_in, freq);

            for (size_t b = 0; b < bins; ++b) {
                const double mag = std::abs(freq[b]);
                const double noise_mag = static_cast<double>(noise_profile[b]) * (1.0 + 1.5 * strength);
                double gain = 1.0;
                if (mag > 1e-12) {
                    const double sub = std::max(0.0, mag - noise_mag);
                    const double wiener = (sub * sub) / (sub * sub + noise_mag * noise_mag * 0.25 + 1e-18);
                    const double floor_gain = 1.0 - 0.96 * strength;
                    gain = std::max(floor_gain, wiener);
                }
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
    const size_t bins = fft_size / 2 + 1;
    const uint32_t hop = fft_size / 4;
    const std::vector<float> win = make_hann_window(fft_size);
    const double atten_lin = std::pow(10.0, std::clamp(static_cast<double>(region.attenuation_db), -96.0, 12.0) / 20.0);
    const double hz_per_bin = static_cast<double>(sample_rate) / static_cast<double>(fft_size);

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
            const bool in_time = (center >= region.start_frame && center <= region.end_frame);
            for (uint32_t i = 0; i < fft_size; ++i) {
                const size_t idx = pos + i;
                const double s = (idx < frame_count) ? static_cast<double>(in_pcm[idx * channels + ch]) : 0.0;
                time_in[i] = s * static_cast<double>(win[i]);
            }
            forward_rfft(time_in, freq);
            if (in_time) {
                for (size_t b = 0; b < bins; ++b) {
                    const double hz = static_cast<double>(b) * hz_per_bin;
                    if (hz >= static_cast<double>(region.min_freq_hz) && hz <= static_cast<double>(region.max_freq_hz)) {
                        freq[b] *= atten_lin;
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
