#include "audio/spectral_processor.hpp"

#include <algorithm>
#include <cmath>
#include <complex>
#include <cstring>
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
    return n >= 256 && n <= 8192 && (n & (n - 1u)) == 0u;
}

bool cfg_ok(const StftConfig& cfg) noexcept {
    return is_valid_fft_size(cfg.fft_size) && cfg.hop_size > 0 && cfg.hop_size <= cfg.fft_size &&
           cfg.channels > 0 && cfg.channels <= 8 && cfg.sample_rate > 0;
}

std::vector<float> make_hann(uint32_t n) {
    std::vector<float> w(n, 0.0f);
    const double denom = static_cast<double>(std::max(1u, n - 1));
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
        const double ang =
            2.0 * std::numbers::pi_v<double> / static_cast<double>(len) * (inverse ? 1.0 : -1.0);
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

float patch_gain(const SpectralPatch& p, double t_sec, float hz) noexcept {
    if (hz < p.low_hz || hz > p.high_hz || t_sec < p.start_sec || t_sec > p.end_sec) {
        return 1.0f;
    }
    const float feather = std::clamp(p.feather_ratio, 0.0f, 0.45f);
    const double dur = std::max(1e-6, p.end_sec - p.start_sec);
    const double bw = std::max(1e-3, static_cast<double>(p.high_hz - p.low_hz));
    auto edge = [](double x, double width) -> double {
        if (width <= 1e-9) {
            return 1.0;
        }
        if (x <= 0.0) {
            return 0.0;
        }
        if (x >= width) {
            return 1.0;
        }
        return 0.5 - 0.5 * std::cos(std::numbers::pi_v<double> * x / width);
    };
    const double tw = feather * dur;
    const double fw = feather * bw;
    const double t_w = std::min(edge(t_sec - p.start_sec, tw), edge(p.end_sec - t_sec, tw));
    const double f_w = std::min(
        edge(static_cast<double>(hz) - p.low_hz, fw),
        edge(p.high_hz - static_cast<double>(hz), fw)
    );
    const double mask = std::clamp(t_w * f_w, 0.0, 1.0);
    const double atten = std::pow(10.0, std::min(0.0, static_cast<double>(p.attenuation_db)) / 20.0);
    return static_cast<float>(1.0 + mask * (atten - 1.0));
}

void magma_color(float t, uint8_t& r, uint8_t& g, uint8_t& b) noexcept {
    t = std::clamp(t, 0.0f, 1.0f);
    struct Stop {
        float pos, r, g, b;
    };
    static constexpr Stop kStops[5] = {
        {0.00f, 14.0f, 14.0f, 18.0f},
        {0.25f, 68.0f, 20.0f, 118.0f},
        {0.55f, 182.0f, 46.0f, 112.0f},
        {0.80f, 245.0f, 134.0f, 42.0f},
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
    r = 255;
    g = 244;
    b = 168;
}

} // namespace

bool spectral_processor_has_pocketfft() noexcept {
#if defined(NLE_HAS_POCKETFFT)
    return true;
#else
    return false;
#endif
}

NleStatus SpectralProcessor::capture_noise_print(
    const float* interleaved_pcm,
    size_t frame_count,
    const StftConfig& cfg,
    NoisePrintProfile& out_profile
) noexcept {
    try {
        out_profile = NoisePrintProfile{};
        if (!interleaved_pcm || frame_count == 0 || !cfg_ok(cfg)) {
            return NLE_ERR_INVALID_ARG;
        }
        const size_t bins = cfg.fft_size / 2 + 1;
        out_profile.fft_size = cfg.fft_size;
        out_profile.sample_rate = cfg.sample_rate;
        out_profile.mean_power.assign(bins, 0.0f);
        out_profile.std_power.assign(bins, 0.0f);

        const auto win = make_hann(cfg.fft_size);
        std::vector<double> time_in(cfg.fft_size, 0.0);
        std::vector<std::complex<double>> freq;
        std::vector<double> sum(bins, 0.0);
        std::vector<double> sum_sq(bins, 0.0);
        size_t frames = 0;

        for (uint32_t ch = 0; ch < cfg.channels; ++ch) {
            for (size_t pos = 0; pos + cfg.fft_size <= frame_count; pos += cfg.hop_size) {
                for (uint32_t i = 0; i < cfg.fft_size; ++i) {
                    time_in[i] = static_cast<double>(interleaved_pcm[(pos + i) * cfg.channels + ch]) *
                                 static_cast<double>(win[i]);
                }
                forward_rfft(time_in, freq);
                for (size_t b = 0; b < bins; ++b) {
                    const double p = std::norm(freq[b]);
                    sum[b] += p;
                    sum_sq[b] += p * p;
                }
                ++frames;
            }
        }
        if (frames == 0) {
            return NLE_ERR_INVALID_ARG;
        }
        const double inv = 1.0 / static_cast<double>(frames);
        for (size_t b = 0; b < bins; ++b) {
            const double mean = sum[b] * inv;
            const double var = std::max(0.0, sum_sq[b] * inv - mean * mean);
            out_profile.mean_power[b] = static_cast<float>(mean);
            out_profile.std_power[b] = static_cast<float>(std::sqrt(var));
        }
        return NLE_OK;
    } catch (...) {
        return NLE_ERR_INTERNAL;
    }
}

NleStatus SpectralProcessor::denoise_wiener(
    const float* in_pcm,
    float* out_pcm,
    size_t frame_count,
    const StftConfig& cfg,
    const NoisePrintProfile& profile,
    float reduction_strength,
    float spectral_floor_db
) noexcept {
    try {
        if (!in_pcm || !out_pcm || frame_count == 0 || !cfg_ok(cfg) ||
            profile.mean_power.size() != cfg.fft_size / 2 + 1 || profile.fft_size != cfg.fft_size) {
            return NLE_ERR_INVALID_ARG;
        }
        const float strength = std::clamp(reduction_strength, 0.0f, 1.0f);
        const double floor_lin = std::pow(10.0, std::clamp(static_cast<double>(spectral_floor_db), -80.0, 0.0) / 10.0);
        const size_t bins = cfg.fft_size / 2 + 1;
        const auto analysis = make_hann(cfg.fft_size);
        const auto synthesis = analysis; // same Hann → COLA with hop = N/4
        constexpr double kAlpha = 0.92;

        std::vector<double> time_in(cfg.fft_size, 0.0);
        std::vector<double> time_out(cfg.fft_size, 0.0);
        std::vector<std::complex<double>> freq;
        std::vector<double> apriori(bins, 0.0);

        for (uint32_t ch = 0; ch < cfg.channels; ++ch) {
            std::vector<double> acc(frame_count + cfg.fft_size, 0.0);
            std::vector<double> norm(frame_count + cfg.fft_size, 0.0);
            std::fill(apriori.begin(), apriori.end(), 0.0);

            for (size_t pos = 0; pos < frame_count; pos += cfg.hop_size) {
                for (uint32_t i = 0; i < cfg.fft_size; ++i) {
                    const size_t idx = pos + i;
                    const double s = (idx < frame_count)
                        ? static_cast<double>(in_pcm[idx * cfg.channels + ch])
                        : 0.0;
                    time_in[i] = s * static_cast<double>(analysis[i]);
                }
                forward_rfft(time_in, freq);
                for (size_t b = 0; b < bins; ++b) {
                    const double noise = std::max(1e-20, static_cast<double>(profile.mean_power[b]));
                    const double power = std::max(1e-20, std::norm(freq[b]));
                    // Decision-directed a-priori SNR (Ephraim–Malah) + over-subtraction
                    const double post = std::max(0.0, power / noise - 1.0);
                    apriori[b] = kAlpha * apriori[b] + (1.0 - kAlpha) * std::max(0.0, post);
                    const double wiener = apriori[b] / (1.0 + apriori[b]);
                    const double oversub = 1.0 + 1.5 * static_cast<double>(strength);
                    const double subtract = std::max(0.0, 1.0 - oversub * noise / power);
                    const double blend =
                        (1.0 - static_cast<double>(strength)) + static_cast<double>(strength) * wiener * subtract;
                    const double gain = std::max(floor_lin, blend);
                    freq[b] *= gain;
                }
                inverse_irfft(freq, time_out, cfg.fft_size);
                for (uint32_t i = 0; i < cfg.fft_size; ++i) {
                    const double w = static_cast<double>(synthesis[i]);
                    acc[pos + i] += time_out[i] * w;
                    norm[pos + i] += w * w;
                }
            }
            for (size_t i = 0; i < frame_count; ++i) {
                const double d = norm[i] > 1e-12 ? norm[i] : 1.0;
                out_pcm[i * cfg.channels + ch] = static_cast<float>(acc[i] / d);
            }
        }
        return NLE_OK;
    } catch (...) {
        return NLE_ERR_INTERNAL;
    }
}

NleStatus SpectralProcessor::attenuate_patches(
    const float* in_pcm,
    float* out_pcm,
    size_t frame_count,
    const StftConfig& cfg,
    const std::vector<SpectralPatch>& patches
) noexcept {
    try {
        if (!in_pcm || !out_pcm || frame_count == 0 || !cfg_ok(cfg)) {
            return NLE_ERR_INVALID_ARG;
        }
        const size_t bins = cfg.fft_size / 2 + 1;
        const auto analysis = make_hann(cfg.fft_size);
        const auto synthesis = analysis;
        const double hz_per_bin = static_cast<double>(cfg.sample_rate) / static_cast<double>(cfg.fft_size);

        std::vector<double> time_in(cfg.fft_size, 0.0);
        std::vector<double> time_out(cfg.fft_size, 0.0);
        std::vector<std::complex<double>> freq;

        for (uint32_t ch = 0; ch < cfg.channels; ++ch) {
            std::vector<double> acc(frame_count + cfg.fft_size, 0.0);
            std::vector<double> norm(frame_count + cfg.fft_size, 0.0);

            for (size_t pos = 0; pos < frame_count; pos += cfg.hop_size) {
                const double t_sec =
                    (static_cast<double>(pos) + 0.5 * static_cast<double>(cfg.fft_size)) /
                    static_cast<double>(cfg.sample_rate);
                for (uint32_t i = 0; i < cfg.fft_size; ++i) {
                    const size_t idx = pos + i;
                    const double s = (idx < frame_count)
                        ? static_cast<double>(in_pcm[idx * cfg.channels + ch])
                        : 0.0;
                    time_in[i] = s * static_cast<double>(analysis[i]);
                }
                forward_rfft(time_in, freq);
                if (!patches.empty()) {
                    for (size_t b = 0; b < bins; ++b) {
                        const float hz = static_cast<float>(static_cast<double>(b) * hz_per_bin);
                        float g = 1.0f;
                        for (const auto& p : patches) {
                            g = std::min(g, patch_gain(p, t_sec, hz));
                        }
                        freq[b] *= static_cast<double>(g);
                    }
                }
                inverse_irfft(freq, time_out, cfg.fft_size);
                for (uint32_t i = 0; i < cfg.fft_size; ++i) {
                    const double w = static_cast<double>(synthesis[i]);
                    acc[pos + i] += time_out[i] * w;
                    norm[pos + i] += w * w;
                }
            }
            for (size_t i = 0; i < frame_count; ++i) {
                const double d = norm[i] > 1e-12 ? norm[i] : 1.0;
                out_pcm[i * cfg.channels + ch] = static_cast<float>(acc[i] / d);
            }
        }
        return NLE_OK;
    } catch (...) {
        return NLE_ERR_INTERNAL;
    }
}

NleStatus SpectralProcessor::measure_ebu_r128(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    EbuR128Report& out_report
) noexcept {
    return nle::audio::measure_ebu_r128(interleaved_pcm, frame_count, sample_rate, channels, out_report);
}

NleStatus SpectralProcessor::render_heatmap_rgba8(
    const float* interleaved_pcm,
    size_t frame_count,
    const StftConfig& cfg,
    uint32_t out_width,
    uint32_t out_height,
    uint8_t* out_rgba
) noexcept {
    try {
        if (!interleaved_pcm || !out_rgba || frame_count == 0 || !cfg_ok(cfg) || out_width == 0 ||
            out_height == 0) {
            return NLE_ERR_INVALID_ARG;
        }
        const size_t bins = cfg.fft_size / 2 + 1;
        const size_t num_frames =
            (frame_count <= cfg.fft_size) ? 1 : (1 + (frame_count - cfg.fft_size) / cfg.hop_size);
        std::vector<float> db(num_frames * bins, -96.0f);
        const auto win = make_hann(cfg.fft_size);
        std::vector<double> time_buf(cfg.fft_size, 0.0);
        std::vector<std::complex<double>> freq_buf;
        const double norm = 2.0 / static_cast<double>(cfg.fft_size);

        for (size_t f = 0; f < num_frames; ++f) {
            const size_t start = f * cfg.hop_size;
            for (uint32_t i = 0; i < cfg.fft_size; ++i) {
                const size_t idx = start + i;
                double mono = 0.0;
                if (idx < frame_count) {
                    for (uint32_t c = 0; c < cfg.channels; ++c) {
                        mono += static_cast<double>(interleaved_pcm[idx * cfg.channels + c]);
                    }
                    mono /= static_cast<double>(cfg.channels);
                }
                time_buf[i] = mono * static_cast<double>(win[i]);
            }
            forward_rfft(time_buf, freq_buf);
            for (size_t b = 0; b < bins; ++b) {
                const double mag = std::abs(freq_buf[b]) * norm;
                const double v = 20.0 * std::log10(std::max(mag, 1e-5));
                db[f * bins + b] = static_cast<float>(std::clamp(v, -96.0, 0.0));
            }
        }

        for (uint32_t y = 0; y < out_height; ++y) {
            const float fy = 1.0f - (static_cast<float>(y) / static_cast<float>(std::max(1u, out_height - 1)));
            const size_t bin = std::min(bins - 1, static_cast<size_t>(fy * static_cast<float>(bins - 1)));
            for (uint32_t x = 0; x < out_width; ++x) {
                const size_t frame = (num_frames <= 1)
                    ? 0
                    : std::min(num_frames - 1, (static_cast<size_t>(x) * (num_frames - 1)) /
                                                   std::max(1u, out_width - 1));
                const float val_db = db[frame * bins + bin];
                const float t = (val_db + 84.0f) / 84.0f;
                uint8_t r = 0, g = 0, b = 0;
                magma_color(t, r, g, b);
                const size_t off = (static_cast<size_t>(y) * out_width + x) * 4;
                out_rgba[off + 0] = r;
                out_rgba[off + 1] = g;
                out_rgba[off + 2] = b;
                out_rgba[off + 3] = 255;
            }
        }
        return NLE_OK;
    } catch (...) {
        return NLE_ERR_INTERNAL;
    }
}

} // namespace nle::audio
