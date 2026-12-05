#include "audio/spectral_engine.hpp"

#include <algorithm>
#include <cmath>
#include <complex>
#include <cstring>
#include <fstream>
#include <numbers>

#if defined(NLE_HAS_POCKETFFT)
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wunused-parameter"
#pragma GCC diagnostic ignored "-Wsign-compare"
#pragma GCC diagnostic ignored "-Wconversion"
#pragma GCC diagnostic ignored "-Wshadow"
#endif
#include "pocketfft_hdronly.h"
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic pop
#endif
#endif

namespace nle::audio {

namespace {

bool is_valid_fft_size(uint32_t n) noexcept {
    return n >= 64 && n <= 8192 && (n & (n - 1)) == 0;
}

std::vector<float> make_hann_window(uint32_t n) {
    std::vector<float> w(n, 0.0f);
    const double denom = static_cast<double>(n);
    for (uint32_t i = 0; i < n; ++i) {
        w[i] = static_cast<float>(0.5 * (1.0 - std::cos(2.0 * std::numbers::pi_v<double> * i / denom)));
    }
    return w;
}

#if !defined(NLE_HAS_POCKETFFT)
void radix2_fft(std::vector<std::complex<double>>& a, bool inverse) {
    const size_t n = a.size();
    for (size_t i = 1, j = 0; i < n; ++i) {
        size_t bit = n >> 1;
        for (; j & bit; bit >>= 1) {
            j ^= bit;
        }
        j ^= bit;
        if (i < j) {
            std::swap(a[i], a[j]);
        }
    }
    for (size_t len = 2; len <= n; len <<= 1) {
        const double ang = 2.0 * std::numbers::pi_v<double> / static_cast<double>(len) * (inverse ? 1.0 : -1.0);
        const std::complex<double> wlen(std::cos(ang), std::sin(ang));
        for (size_t i = 0; i < n; i += len) {
            std::complex<double> w(1.0, 0.0);
            for (size_t j = 0; j < len / 2; ++j) {
                const auto u = a[i + j];
                const auto v = a[i + j + len / 2] * w;
                a[i + j] = u + v;
                a[i + j + len / 2] = u - v;
                w *= wlen;
            }
        }
    }
    if (inverse) {
        for (auto& x : a) {
            x /= static_cast<double>(n);
        }
    }
}
#endif

void forward_rfft(const std::vector<double>& time_in, std::vector<std::complex<double>>& freq_out) {
    const size_t n = time_in.size();
    const size_t bins = n / 2 + 1;
    freq_out.assign(bins, std::complex<double>(0.0, 0.0));
#if defined(NLE_HAS_POCKETFFT)
    pocketfft::shape_t shape{n};
    pocketfft::stride_t stride_in{static_cast<std::ptrdiff_t>(sizeof(double))};
    pocketfft::stride_t stride_out{static_cast<std::ptrdiff_t>(sizeof(std::complex<double>))};
    pocketfft::r2c(shape, stride_in, stride_out, 0, pocketfft::FORWARD, time_in.data(), freq_out.data(), 1.0);
#else
    std::vector<std::complex<double>> buf(n);
    for (size_t i = 0; i < n; ++i) {
        buf[i] = std::complex<double>(time_in[i], 0.0);
    }
    radix2_fft(buf, false);
    for (size_t b = 0; b < bins; ++b) {
        freq_out[b] = buf[b];
    }
#endif
}

void inverse_irfft(const std::vector<std::complex<double>>& freq_in, std::vector<double>& time_out, size_t n) {
    time_out.assign(n, 0.0);
#if defined(NLE_HAS_POCKETFFT)
    pocketfft::shape_t shape{n};
    pocketfft::stride_t stride_in{static_cast<std::ptrdiff_t>(sizeof(std::complex<double>))};
    pocketfft::stride_t stride_out{static_cast<std::ptrdiff_t>(sizeof(double))};
    pocketfft::c2r(
        shape,
        stride_in,
        stride_out,
        0,
        pocketfft::BACKWARD,
        freq_in.data(),
        time_out.data(),
        1.0 / static_cast<double>(n)
    );
#else
    std::vector<std::complex<double>> buf(n, std::complex<double>(0.0, 0.0));
    const size_t bins = n / 2 + 1;
    for (size_t b = 0; b < bins && b < freq_in.size(); ++b) {
        buf[b] = freq_in[b];
        if (b > 0 && b < n - b) {
            buf[n - b] = std::conj(freq_in[b]);
        }
    }
    radix2_fft(buf, true);
    for (size_t i = 0; i < n; ++i) {
        time_out[i] = buf[i].real();
    }
#endif
}

void magma_color(float t, uint8_t& r, uint8_t& g, uint8_t& b) noexcept {
    t = std::clamp(t, 0.0f, 1.0f);
    // 5-stop Audition/Magma thermal spectrogram palette
    struct Stop { float pos, r, g, b; };
    static constexpr Stop kStops[5] = {
        {0.00f,  14.0f,  14.0f,  18.0f},
        {0.25f,  68.0f,  20.0f, 118.0f},
        {0.55f, 182.0f,  46.0f, 112.0f},
        {0.80f, 245.0f, 134.0f,  42.0f},
        {1.00f, 255.0f, 244.0f, 168.0f},
    };
    for (int i = 0; i < 4; ++i) {
        if (t <= kStops[i + 1].pos) {
            const float u = (t - kStops[i].pos) / (kStops[i + 1].pos - kStops[i].pos);
            r = static_cast<uint8_t>(std::clamp(kStops[i].r + (kStops[i + 1].r - kStops[i].r) * u, 0.0f, 255.0f));
            g = static_cast<uint8_t>(std::clamp(kStops[i].g + (kStops[i + 1].g - kStops[i].g) * u, 0.0f, 255.0f));
            b = static_cast<uint8_t>(std::clamp(kStops[i].b + (kStops[i + 1].b - kStops[i].b) * u, 0.0f, 255.0f));
            return;
        }
    }
    r = 255; g = 244; b = 168;
}

struct BiquadDouble {
    double b0 = 1.0, b1 = 0.0, b2 = 0.0, a1 = 0.0, a2 = 0.0;
    double z1 = 0.0, z2 = 0.0;

    double process(double x) noexcept {
        const double y = b0 * x + z1;
        z1 = b1 * x - a1 * y + z2;
        z2 = b2 * x - a2 * y;
        return y;
    }
};

// ITU-R BS.1770-4 K-weighting coefficients (exact for 48kHz, bilinear generalized for other rates)
void init_k_weighting(uint32_t sample_rate, BiquadDouble& shelf, BiquadDouble& hp) noexcept {
    if (sample_rate == 48000) {
        shelf = {1.53512485958697, -2.69169618940638, 1.19839281085285, -1.69065929318241, 0.73248077421585, 0.0, 0.0};
        hp = {1.0, -2.0, 1.0, -1.99004745483398, 0.99007225036621, 0.0, 0.0};
        return;
    }
    const double fs = static_cast<double>(std::max<uint32_t>(8000, sample_rate));
    // Stage 1: +4 dB high-shelf at 1681.97 Hz
    {
        const double db = 3.999843853973347;
        const double f0 = 1681.974450955533;
        const double Q = 0.7071752369554196;
        const double K = std::tan(std::numbers::pi_v<double> * f0 / fs);
        const double Vh = std::pow(10.0, db / 20.0);
        const double Vb = std::pow(Vh, 0.4996667741545416);
        const double a0 = 1.0 + K / Q + K * K;
        shelf.b0 = (Vh + Vb * K / Q + K * K) / a0;
        shelf.b1 = 2.0 * (K * K - Vh) / a0;
        shelf.b2 = (Vh - Vb * K / Q + K * K) / a0;
        shelf.a1 = 2.0 * (K * K - 1.0) / a0;
        shelf.a2 = (1.0 - K / Q + K * K) / a0;
    }
    // Stage 2: RLB high-pass at 38.135 Hz
    {
        const double f0 = 38.13547087602444;
        const double Q = 0.5003270373238773;
        const double K = std::tan(std::numbers::pi_v<double> * f0 / fs);
        const double a0 = 1.0 + K / Q + K * K;
        hp.b0 = 1.0 / a0;
        hp.b1 = -2.0 / a0;
        hp.b2 = 1.0 / a0;
        hp.a1 = 2.0 * (K * K - 1.0) / a0;
        hp.a2 = (1.0 - K / Q + K * K) / a0;
    }
}

} // namespace

bool has_pocketfft() noexcept {
#if defined(NLE_HAS_POCKETFFT)
    return true;
#else
    return false;
#endif
}

NleStatus compute_spectrogram_db(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    uint32_t hop_size,
    std::vector<float>& out_db,
    size_t& out_num_frames,
    size_t& out_num_bins
) {
    out_db.clear();
    out_num_frames = 0;
    out_num_bins = 0;
    if (!interleaved_pcm || frame_count == 0 || channels == 0 || !is_valid_fft_size(fft_size)) {
        return NLE_ERR_INVALID_ARG;
    }
    const uint32_t hop = (hop_size == 0) ? (fft_size / 4) : std::min(hop_size, fft_size);
    const size_t bins = fft_size / 2 + 1;
    const size_t num_frames = (frame_count <= fft_size) ? 1 : (1 + (frame_count - fft_size) / hop);

    out_num_frames = num_frames;
    out_num_bins = bins;
    out_db.resize(num_frames * bins, -96.0f);

    const std::vector<float> win = make_hann_window(fft_size);
    std::vector<double> time_buf(fft_size, 0.0);
    std::vector<std::complex<double>> freq_buf;
    const double norm = 2.0 / static_cast<double>(fft_size);

    for (size_t f = 0; f < num_frames; ++f) {
        const size_t start = f * hop;
        for (uint32_t i = 0; i < fft_size; ++i) {
            const size_t idx = start + i;
            double mono = 0.0;
            if (idx < frame_count) {
                for (uint32_t c = 0; c < channels; ++c) {
                    mono += static_cast<double>(interleaved_pcm[idx * channels + c]);
                }
                mono /= static_cast<double>(channels);
            }
            time_buf[i] = mono * static_cast<double>(win[i]);
        }
        forward_rfft(time_buf, freq_buf);
        for (size_t b = 0; b < bins; ++b) {
            const double mag = std::abs(freq_buf[b]) * norm;
            const double db = 20.0 * std::log10(std::max(mag, 1e-5));
            out_db[f * bins + b] = static_cast<float>(std::clamp(db, -96.0, 0.0));
        }
    }
    return NLE_OK;
}

NleStatus render_spectrogram_rgba8(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    uint32_t hop_size,
    uint32_t out_width,
    uint32_t out_height,
    uint8_t* out_rgba
) {
    if (!out_rgba || out_width == 0 || out_height == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    std::vector<float> db;
    size_t nf = 0, nb = 0;
    const NleStatus st = compute_spectrogram_db(interleaved_pcm, frame_count, channels, fft_size, hop_size, db, nf, nb);
    if (st != NLE_OK) {
        return st;
    }

    for (uint32_t y = 0; y < out_height; ++y) {
        // y=0 is top (highest frequency), y=out_height-1 is bottom (DC / bass)
        const float fy = 1.0f - (static_cast<float>(y) / static_cast<float>(std::max<uint32_t>(1, out_height - 1)));
        const size_t bin = std::min<size_t>(nb - 1, static_cast<size_t>(fy * static_cast<float>(nb - 1)));
        for (uint32_t x = 0; x < out_width; ++x) {
            const size_t frame = (nf <= 1)
                ? 0
                : std::min<size_t>(nf - 1, (static_cast<size_t>(x) * (nf - 1)) / std::max<uint32_t>(1, out_width - 1));
            const float val_db = db[frame * nb + bin];
            const float norm = (val_db + 84.0f) / 84.0f;
            uint8_t r = 0, g = 0, b = 0;
            magma_color(norm, r, g, b);
            const size_t off = (static_cast<size_t>(y) * out_width + x) * 4;
            out_rgba[off + 0] = r;
            out_rgba[off + 1] = g;
            out_rgba[off + 2] = b;
            out_rgba[off + 3] = 255;
        }
    }
    return NLE_OK;
}

NleStatus capture_noise_print(
    const float* noise_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    float* out_profile,
    size_t profile_len
) {
    if (!noise_pcm || !out_profile || frame_count == 0 || channels == 0 || !is_valid_fft_size(fft_size)) {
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
    if (!in_pcm || !out_pcm || !noise_profile || frame_count == 0 || channels == 0 || !is_valid_fft_size(fft_size)) {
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
    if (!in_pcm || !out_pcm || frame_count == 0 || sample_rate == 0 || channels == 0 || !is_valid_fft_size(fft_size)) {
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

NleStatus measure_ebu_r128_loudness(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    NleLoudnessMetrics& out_metrics
) noexcept {
    out_metrics = NleLoudnessMetrics{-70.0f, -70.0f, -70.0f, -96.0f};
    if (!interleaved_pcm || frame_count == 0 || sample_rate == 0 || channels == 0 || channels > 8) {
        return NLE_ERR_INVALID_ARG;
    }

    BiquadDouble shelf[8]{};
    BiquadDouble hp[8]{};
    for (uint32_t c = 0; c < channels; ++c) {
        init_k_weighting(sample_rate, shelf[c], hp[c]);
    }

    const size_t block_frames = std::max<size_t>(1, (static_cast<size_t>(sample_rate) * 400) / 1000); // 400ms
    const size_t hop_frames = std::max<size_t>(1, block_frames / 4); // 100ms
    const size_t short_term_frames = std::max<size_t>(1, static_cast<size_t>(sample_rate) * 3); // 3s

    std::vector<double> frame_energy(frame_count, 0.0);
    double max_true_peak = 0.0;

    for (size_t i = 0; i < frame_count; ++i) {
        double e = 0.0;
        for (uint32_t c = 0; c < channels; ++c) {
            const double s = static_cast<double>(interleaved_pcm[i * channels + c]);
            max_true_peak = std::max(max_true_peak, std::abs(s));
            // 4x Catmull-Rom cubic oversampling for inter-sample True Peak estimation
            if (i >= 1 && i + 2 < frame_count) {
                const double y0 = static_cast<double>(interleaved_pcm[(i - 1) * channels + c]);
                const double y1 = s;
                const double y2 = static_cast<double>(interleaved_pcm[(i + 1) * channels + c]);
                const double y3 = static_cast<double>(interleaved_pcm[(i + 2) * channels + c]);
                for (int k = 1; k <= 3; ++k) {
                    const double t = static_cast<double>(k) * 0.25;
                    const double t2 = t * t;
                    const double t3 = t2 * t;
                    const double interp = 0.5 * ((2.0 * y1) + (-y0 + y2) * t +
                        (2.0 * y0 - 5.0 * y1 + 4.0 * y2 - y3) * t2 +
                        (-y0 + 3.0 * y1 - 3.0 * y2 + y3) * t3);
                    max_true_peak = std::max(max_true_peak, std::abs(interp));
                }
            }
            const double k_sample = hp[c].process(shelf[c].process(s));
            e += k_sample * k_sample;
        }
        frame_energy[i] = e;
    }

    auto energy_to_lufs = [](double mean_sq) -> double {
        if (mean_sq <= 1e-12) {
            return -70.0;
        }
        return std::max(-70.0, -0.691 + 10.0 * std::log10(mean_sq));
    };

    // Prefix sum for O(1) sliding window queries
    std::vector<double> prefix(frame_count + 1, 0.0);
    for (size_t i = 0; i < frame_count; ++i) {
        prefix[i + 1] = prefix[i] + frame_energy[i];
    }

    // Momentary (latest 400ms) & Short-Term (latest 3s)
    const size_t m_start = (frame_count > block_frames) ? (frame_count - block_frames) : 0;
    const double m_mean = (prefix[frame_count] - prefix[m_start]) / static_cast<double>(frame_count - m_start);
    const size_t st_start = (frame_count > short_term_frames) ? (frame_count - short_term_frames) : 0;
    const double st_mean = (prefix[frame_count] - prefix[st_start]) / static_cast<double>(frame_count - st_start);

    // Gated Integrated LUFS (absolute -70 LUFS + relative -10 LU)
    std::vector<double> block_means;
    if (frame_count < block_frames) {
        block_means.push_back(prefix[frame_count] / static_cast<double>(frame_count));
    } else {
        for (size_t pos = 0; pos + block_frames <= frame_count; pos += hop_frames) {
            const double bm = (prefix[pos + block_frames] - prefix[pos]) / static_cast<double>(block_frames);
            if (energy_to_lufs(bm) > -70.0) {
                block_means.push_back(bm);
            }
        }
    }

    double integrated = -70.0;
    if (!block_means.empty()) {
        double ungated_sum = 0.0;
        for (double bm : block_means) ungated_sum += bm;
        const double rel_thresh = energy_to_lufs(ungated_sum / static_cast<double>(block_means.size())) - 10.0;
        double gated_sum = 0.0;
        size_t gated_cnt = 0;
        for (double bm : block_means) {
            if (energy_to_lufs(bm) >= rel_thresh) {
                gated_sum += bm;
                ++gated_cnt;
            }
        }
        if (gated_cnt > 0) {
            integrated = energy_to_lufs(gated_sum / static_cast<double>(gated_cnt));
        }
    }

    out_metrics.momentary_lufs = static_cast<float>(energy_to_lufs(m_mean));
    out_metrics.short_term_lufs = static_cast<float>(energy_to_lufs(st_mean));
    out_metrics.integrated_lufs = static_cast<float>(integrated);
    out_metrics.true_peak_dbtp = static_cast<float>(20.0 * std::log10(std::max(max_true_peak, 1e-5)));
    return NLE_OK;
}

NleStatus decode_wav_file_stereo_f32(
    const char* input_wav_path_utf8,
    float* out_interleaved_stereo,
    size_t max_frames,
    size_t& out_frames_read,
    uint32_t& out_sample_rate
) {
    out_frames_read = 0;
    out_sample_rate = 0;
    if (!input_wav_path_utf8 || input_wav_path_utf8[0] == '\0' ||
        !out_interleaved_stereo || max_frames == 0) {
        return NLE_ERR_INVALID_ARG;
    }

    std::ifstream in(input_wav_path_utf8, std::ios::binary | std::ios::ate);
    if (!in.is_open()) {
        return NLE_ERR_IO;
    }
    const std::streamoff sz = in.tellg();
    if (sz < 44) {
        return NLE_ERR_PARSE;
    }
    in.seekg(0, std::ios::beg);
    std::vector<uint8_t> buf(static_cast<size_t>(sz));
    in.read(reinterpret_cast<char*>(buf.data()), sz);
    if (!in.good()) {
        return NLE_ERR_IO;
    }

    if (std::memcmp(buf.data(), "RIFF", 4) != 0 || std::memcmp(buf.data() + 8, "WAVE", 4) != 0) {
        return NLE_ERR_PARSE;
    }

    auto rd16 = [&](size_t off) -> uint16_t {
        return static_cast<uint16_t>(buf[off]) | (static_cast<uint16_t>(buf[off + 1]) << 8);
    };
    auto rd32 = [&](size_t off) -> uint32_t {
        return static_cast<uint32_t>(buf[off]) |
               (static_cast<uint32_t>(buf[off + 1]) << 8) |
               (static_cast<uint32_t>(buf[off + 2]) << 16) |
               (static_cast<uint32_t>(buf[off + 3]) << 24);
    };

    uint16_t audio_fmt = 0;
    uint16_t num_channels = 0;
    uint32_t sample_rate = 0;
    uint16_t bits_per_sample = 0;
    size_t data_offset = 0;
    size_t data_size = 0;

    size_t pos = 12;
    while (pos + 8 <= buf.size()) {
        const uint32_t chunk_sz = rd32(pos + 4);
        const size_t body = pos + 8;
        if (body + chunk_sz > buf.size()) {
            break;
        }
        if (std::memcmp(buf.data() + pos, "fmt ", 4) == 0 && chunk_sz >= 16) {
            audio_fmt = rd16(body + 0);
            num_channels = rd16(body + 2);
            sample_rate = rd32(body + 4);
            bits_per_sample = rd16(body + 14);
        } else if (std::memcmp(buf.data() + pos, "data", 4) == 0) {
            data_offset = body;
            data_size = chunk_sz;
        }
        pos = body + chunk_sz + (chunk_sz & 1u);
    }

    if (data_offset == 0 || data_size == 0 || num_channels == 0 || sample_rate == 0) {
        return NLE_ERR_PARSE;
    }
    const size_t bytes_per_sample = bits_per_sample / 8;
    const size_t frame_bytes = static_cast<size_t>(num_channels) * bytes_per_sample;
    if (frame_bytes == 0 || !((audio_fmt == 1 && (bits_per_sample == 16 || bits_per_sample == 24)) ||
                              (audio_fmt == 3 && bits_per_sample == 32))) {
        return NLE_ERR_UNSUPPORTED;
    }

    const size_t total_frames = std::min(max_frames, data_size / frame_bytes);
    auto read_sample = [&](size_t off) -> float {
        if (audio_fmt == 1 && bits_per_sample == 16) {
            const int16_t v = static_cast<int16_t>(rd16(off));
            return static_cast<float>(v) / 32768.0f;
        }
        if (audio_fmt == 1 && bits_per_sample == 24) {
            int32_t v = static_cast<int32_t>(buf[off]) |
                        (static_cast<int32_t>(buf[off + 1]) << 8) |
                        (static_cast<int32_t>(buf[off + 2]) << 16);
            if (v & 0x800000) v |= ~0xFFFFFF;
            return static_cast<float>(v) / 8388608.0f;
        }
        float f = 0.0f;
        std::memcpy(&f, buf.data() + off, sizeof(float));
        return std::clamp(f, -1.0f, 1.0f);
    };

    for (size_t i = 0; i < total_frames; ++i) {
        const size_t f_off = data_offset + i * frame_bytes;
        const float left = read_sample(f_off);
        const float right = (num_channels >= 2) ? read_sample(f_off + bytes_per_sample) : left;
        out_interleaved_stereo[i * 2 + 0] = left;
        out_interleaved_stereo[i * 2 + 1] = right;
    }

    out_frames_read = total_frames;
    out_sample_rate = sample_rate;
    return NLE_OK;
}

NleStatus export_wav_file_f32(
    const char* output_wav_path_utf8,
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels
) {
    if (!output_wav_path_utf8 || output_wav_path_utf8[0] == '\0' || !interleaved_pcm ||
        frame_count == 0 || sample_rate < 8000 || (channels != 1 && channels != 2)) {
        return NLE_ERR_INVALID_ARG;
    }

    const uint64_t total_samples = static_cast<uint64_t>(frame_count) * static_cast<uint64_t>(channels);
    const uint64_t data_bytes64 = total_samples * 2ull;
    if (data_bytes64 > 0x7FFFFF00ull) {
        return NLE_ERR_INVALID_ARG;
    }

    const uint32_t data_bytes = static_cast<uint32_t>(data_bytes64);
    const uint32_t riff_size = 36u + data_bytes;
    const uint32_t fmt_size = 16u;
    const uint16_t pcm_tag = 1u;
    const uint16_t num_ch = static_cast<uint16_t>(channels);
    const uint16_t bits_per_sample = 16u;
    const uint16_t block_align = static_cast<uint16_t>(num_ch * 2u);
    const uint32_t byte_rate = sample_rate * static_cast<uint32_t>(block_align);

    auto wr16 = [](std::ofstream& out, uint16_t v) {
        const uint8_t b[2] = {
            static_cast<uint8_t>(v & 0xFFu),
            static_cast<uint8_t>((v >> 8) & 0xFFu),
        };
        out.write(reinterpret_cast<const char*>(b), 2);
    };
    auto wr32 = [](std::ofstream& out, uint32_t v) {
        const uint8_t b[4] = {
            static_cast<uint8_t>(v & 0xFFu),
            static_cast<uint8_t>((v >> 8) & 0xFFu),
            static_cast<uint8_t>((v >> 16) & 0xFFu),
            static_cast<uint8_t>((v >> 24) & 0xFFu),
        };
        out.write(reinterpret_cast<const char*>(b), 4);
    };

    std::ofstream out(output_wav_path_utf8, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) {
        return NLE_ERR_IO;
    }

    out.write("RIFF", 4);
    wr32(out, riff_size);
    out.write("WAVE", 4);
    out.write("fmt ", 4);
    wr32(out, fmt_size);
    wr16(out, pcm_tag);
    wr16(out, num_ch);
    wr32(out, sample_rate);
    wr32(out, byte_rate);
    wr16(out, block_align);
    wr16(out, bits_per_sample);
    out.write("data", 4);
    wr32(out, data_bytes);

    std::vector<int16_t> pcm16;
    pcm16.resize(static_cast<size_t>(total_samples));
    for (size_t i = 0; i < static_cast<size_t>(total_samples); ++i) {
        const float clamped = std::clamp(interleaved_pcm[i], -1.0f, 1.0f);
        const float scaled = std::round(clamped * 32767.0f);
        pcm16[i] = static_cast<int16_t>(std::clamp(scaled, -32768.0f, 32767.0f));
    }
    out.write(reinterpret_cast<const char*>(pcm16.data()), static_cast<std::streamsize>(data_bytes));
    out.flush();
    return out.good() ? NLE_OK : NLE_ERR_IO;
}

} // namespace nle::audio
