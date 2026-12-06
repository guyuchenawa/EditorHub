#include "audio/spectral_processor.hpp"

#include <algorithm>
#include <cmath>
#include <complex>
#include <cstddef>
#include <numbers>
#include <vector>

#if defined(NLE_HAS_POCKETFFT)
#if defined(__GNUC__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wall"
#pragma GCC diagnostic ignored "-Wextra"
#pragma GCC diagnostic ignored "-Wpedantic"
#pragma GCC diagnostic ignored "-Wunused-function"
#pragma GCC diagnostic ignored "-Wunused-parameter"
#pragma GCC diagnostic ignored "-Wconversion"
#pragma GCC diagnostic ignored "-Wdouble-promotion"
#pragma GCC diagnostic ignored "-Wmaybe-uninitialized"
#endif
#include "pocketfft_hdronly.h"
#if defined(__GNUC__)
#pragma GCC diagnostic pop
#endif
#endif

namespace nle::audio {

namespace {

constexpr double kPi = std::numbers::pi_v<double>;

bool is_pow2_fft(uint32_t n) noexcept {
    return n >= 256 && n <= 8192 && (n & (n - 1u)) == 0u;
}

bool has_non_finite(const float* data, size_t count) noexcept {
    for (size_t i = 0; i < count; ++i) {
        if (!std::isfinite(data[i])) {
            return true;
        }
    }
    return false;
}

#if !defined(NLE_HAS_POCKETFFT)
void fft_radix2(std::vector<std::complex<double>>& a, bool inverse) {
    const size_t n = a.size();
    for (size_t i = 1, j = 0; i < n; ++i) {
        size_t bit = n >> 1;
        for (; (j & bit) != 0; bit >>= 1) {
            j ^= bit;
        }
        j ^= bit;
        if (i < j) {
            std::swap(a[i], a[j]);
        }
    }
    for (size_t len = 2; len <= n; len <<= 1) {
        const double ang = (inverse ? 2.0 : -2.0) * kPi / static_cast<double>(len);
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
        const double inv = 1.0 / static_cast<double>(n);
        for (auto& x : a) {
            x *= inv;
        }
    }
}
#endif

void transform(std::vector<std::complex<double>>& data, bool inverse) {
#if defined(NLE_HAS_POCKETFFT)
    std::vector<std::complex<double>> out(data.size());
    const pocketfft::shape_t shape{data.size()};
    const pocketfft::stride_t stride{static_cast<ptrdiff_t>(sizeof(std::complex<double>))};
    const pocketfft::shape_t axes{0};
    const double fct = inverse ? 1.0 / static_cast<double>(data.size()) : 1.0;
    pocketfft::c2c(shape, stride, stride, axes, !inverse, data.data(), out.data(), fct);
    data.swap(out);
#else
    fft_radix2(data, inverse);
#endif
}

std::vector<double> hann_window(uint32_t n) {
    std::vector<double> w(n, 0.0);
    if (n == 0) {
        return w;
    }
    for (uint32_t i = 0; i < n; ++i) {
        w[i] = 0.5 * (1.0 - std::cos(2.0 * kPi * static_cast<double>(i) / static_cast<double>(n)));
    }
    return w;
}

NleStatus check_pcm(const float* pcm, size_t frame_count, const StftConfig& cfg) noexcept {
    if (!pcm || frame_count == 0 || cfg.channels == 0 || cfg.channels > 8 || cfg.sample_rate == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    if (!is_pow2_fft(cfg.fft_size) || cfg.hop_size == 0 || cfg.hop_size > cfg.fft_size) {
        return NLE_ERR_INVALID_ARG;
    }
    if (has_non_finite(pcm, frame_count * cfg.channels)) {
        return NLE_ERR_INVALID_ARG;
    }
    return NLE_OK;
}

void channel_slice(const float* interleaved, size_t frames, uint32_t channels, uint32_t channel, std::vector<double>& mono) {
    mono.resize(frames);
    for (size_t i = 0; i < frames; ++i) {
        mono[i] = static_cast<double>(interleaved[i * channels + channel]);
    }
}

struct Biquad {
    double b0 = 1, b1 = 0, b2 = 0, a1 = 0, a2 = 0;
    double z1 = 0, z2 = 0;
    double process(double x) noexcept {
        const double y = b0 * x + z1;
        z1 = b1 * x - a1 * y + z2;
        z2 = b2 * x - a2 * y;
        return y;
    }
};

void init_k_weighting(uint32_t sample_rate, Biquad& shelf, Biquad& hp) noexcept {
    if (sample_rate == 48000) {
        shelf = {1.53512485958697, -2.69169618940638, 1.19839281085285, -1.69065929318241, 0.73248077421585, 0, 0};
        hp = {1.0, -2.0, 1.0, -1.99004745483398, 0.99007225036621, 0, 0};
        return;
    }
    const double fs = static_cast<double>(std::max<uint32_t>(8000, sample_rate));
    const double db = 3.999843853973347;
    const double f0 = 1681.974450955533;
    const double q_shelf = 0.7071752369554196;
    const double k = std::tan(kPi * f0 / fs);
    const double vh = std::pow(10.0, db / 20.0);
    const double vb = std::pow(vh, 0.4996667741545416);
    const double a0 = 1.0 + k / q_shelf + k * k;
    shelf.b0 = (vh + vb * k / q_shelf + k * k) / a0;
    shelf.b1 = 2.0 * (k * k - vh) / a0;
    shelf.b2 = (vh - vb * k / q_shelf + k * k) / a0;
    shelf.a1 = 2.0 * (k * k - 1.0) / a0;
    shelf.a2 = (1.0 - k / q_shelf + k * k) / a0;

    const double fhp = 38.13547087602444;
    const double qhp = 0.5003270373238773;
    const double kh = std::tan(kPi * fhp / fs);
    const double ah = 1.0 + kh / qhp + kh * kh;
    hp.b0 = 1.0 / ah;
    hp.b1 = -2.0 / ah;
    hp.b2 = 1.0 / ah;
    hp.a1 = 2.0 * (kh * kh - 1.0) / ah;
    hp.a2 = (1.0 - kh / qhp + kh * kh) / ah;
}

double sinc_pi(double x) noexcept {
    if (std::abs(x) < 1e-12) {
        return 1.0;
    }
    return std::sin(kPi * x) / (kPi * x);
}

double true_peak_linear(const std::vector<double>& mono) {
    constexpr int kHalf = 24;
    double peak = 0.0;
    for (double s : mono) {
        peak = std::max(peak, std::abs(s));
    }
    for (size_t i = 0; i < mono.size(); ++i) {
        for (int phase = 1; phase < 4; ++phase) {
            const double frac = static_cast<double>(phase) / 4.0;
            double acc = 0.0;
            for (int k = -kHalf; k <= kHalf; ++k) {
                const int idx = static_cast<int>(i) + k;
                if (idx < 0 || idx >= static_cast<int>(mono.size())) {
                    continue;
                }
                const double t = static_cast<double>(k) - frac;
                const double window = 0.42 + 0.5 * std::cos(kPi * t / static_cast<double>(kHalf)) +
                    0.08 * std::cos(2.0 * kPi * t / static_cast<double>(kHalf));
                acc += mono[static_cast<size_t>(idx)] * sinc_pi(t) * window;
            }
            peak = std::max(peak, std::abs(acc));
        }
    }
    return peak;
}

double lufs_from_mean_square(double mean_sq) noexcept {
    if (!(mean_sq > 1e-20)) {
        return -70.0;
    }
    return std::max(-70.0, -0.691 + 10.0 * std::log10(mean_sq));
}

using SpectrumFn = void (*)(std::vector<std::complex<double>>& spec, size_t frame_index, void* ctx);

NleStatus process_mono(
    const std::vector<double>& in,
    std::vector<double>& out,
    const StftConfig& cfg,
    SpectrumFn fn,
    void* ctx
) {
    const uint32_t nfft = cfg.fft_size;
    const uint32_t hop = cfg.hop_size;
    const auto window = hann_window(nfft);
    out.assign(in.size(), 0.0);
    std::vector<double> weight(in.size(), 0.0);
    std::vector<std::complex<double>> spec(nfft);
    size_t frame_index = 0;
    for (size_t start = 0; start < in.size(); start += hop, ++frame_index) {
        std::fill(spec.begin(), spec.end(), std::complex<double>(0.0, 0.0));
        for (uint32_t i = 0; i < nfft; ++i) {
            const size_t pos = start + i;
            if (pos < in.size()) {
                spec[i] = std::complex<double>(in[pos] * window[i], 0.0);
            }
        }
        transform(spec, false);
        fn(spec, frame_index, ctx);
        transform(spec, true);
        for (uint32_t i = 0; i < nfft; ++i) {
            const size_t pos = start + i;
            if (pos >= in.size()) {
                break;
            }
            out[pos] += spec[i].real() * window[i];
            weight[pos] += window[i] * window[i];
        }
    }
    for (size_t i = 0; i < out.size(); ++i) {
        if (weight[i] > 1e-8) {
            out[i] /= weight[i];
        } else {
            out[i] = in[i];
        }
    }
    return NLE_OK;
}

void apply_conjugate_gain(std::vector<std::complex<double>>& spec, size_t bin, double gain) {
    const size_t n = spec.size();
    spec[bin] *= gain;
    if (bin != 0 && bin != n / 2) {
        spec[n - bin] *= gain;
    }
}

struct PatchCtx {
    const StftConfig* cfg = nullptr;
    const std::vector<SpectralPatch>* patches = nullptr;
};

void apply_patches(std::vector<std::complex<double>>& spec, size_t frame_index, void* raw) {
    const auto* ctx = static_cast<const PatchCtx*>(raw);
    if (!ctx->patches || ctx->patches->empty()) {
        return;
    }
    const StftConfig& cfg = *ctx->cfg;
    const double t = (static_cast<double>(frame_index * cfg.hop_size) + 0.5 * cfg.fft_size) /
        static_cast<double>(cfg.sample_rate);
    const size_t bins = cfg.fft_size / 2;
    for (size_t bin = 0; bin <= bins; ++bin) {
        const double hz = static_cast<double>(bin) * static_cast<double>(cfg.sample_rate) /
            static_cast<double>(cfg.fft_size);
        double gain = 1.0;
        for (const SpectralPatch& patch : *ctx->patches) {
            const double t0 = patch.start_sec;
            const double t1 = patch.end_sec;
            const double f0 = patch.low_hz;
            const double f1 = patch.high_hz;
            if (!(t1 > t0) || !(f1 > f0) || t < t0 || t > t1 || hz < f0 || hz > f1) {
                continue;
            }
            const double feather = std::clamp(static_cast<double>(patch.feather_ratio), 0.0, 0.45);
            const double tw = (t1 - t0) * feather;
            const double fw = (f1 - f0) * feather;
            auto ramp = [](double pos, double a, double b, double edge) {
                if (edge <= 1e-9) {
                    return 1.0;
                }
                if (pos < a + edge) {
                    return 0.5 - 0.5 * std::cos(kPi * (pos - a) / edge);
                }
                if (pos > b - edge) {
                    return 0.5 - 0.5 * std::cos(kPi * (b - pos) / edge);
                }
                return 1.0;
            };
            const double mask = ramp(t, t0, t1, tw) * ramp(hz, f0, f1, fw);
            const double db = static_cast<double>(patch.attenuation_db) * mask;
            gain *= std::pow(10.0, db / 20.0);
        }
        apply_conjugate_gain(spec, bin, gain);
    }
}

struct WienerCtx {
    const NoisePrintProfile* profile = nullptr;
    float strength = 1.0f;
    float floor_db = -30.0f;
    std::vector<double> prev_gain;
    std::vector<double> prev_power;
};

void apply_wiener(std::vector<std::complex<double>>& spec, size_t, void* raw) {
    auto* ctx = static_cast<WienerCtx*>(raw);
    const size_t bins = spec.size() / 2;
    const double alpha = 0.92;
    const double floor_lin = std::pow(10.0, static_cast<double>(ctx->floor_db) / 20.0);
    const double strength = std::clamp(static_cast<double>(ctx->strength), 0.0, 1.0);
    if (ctx->prev_gain.size() != bins + 1) {
        ctx->prev_gain.assign(bins + 1, 1.0);
        ctx->prev_power.assign(bins + 1, 0.0);
    }
    for (size_t bin = 0; bin <= bins; ++bin) {
        const double noise = std::max(1e-16, static_cast<double>(ctx->profile->mean_power[bin]));
        const double power = std::norm(spec[bin]);
        const double gamma = power / noise;
        const double priori = alpha * ctx->prev_gain[bin] * ctx->prev_gain[bin] * ctx->prev_power[bin] / noise +
            (1.0 - alpha) * std::max(0.0, gamma - 1.0);
        double gain = priori / (1.0 + priori);
        gain = std::max(gain, floor_lin);
        gain = 1.0 - strength * (1.0 - gain);
        ctx->prev_gain[bin] = gain;
        ctx->prev_power[bin] = power;
        apply_conjugate_gain(spec, bin, gain);
    }
}

} // namespace

NleStatus SpectralProcessor::capture_noise_print(
    const float* interleaved_pcm,
    size_t frame_count,
    const StftConfig& cfg,
    NoisePrintProfile& out_profile
) noexcept {
    try {
        const NleStatus st = check_pcm(interleaved_pcm, frame_count, cfg);
        if (st != NLE_OK) {
            return st;
        }
        const size_t bins = cfg.fft_size / 2 + 1;
        std::vector<double> sum(bins, 0.0);
        std::vector<double> sumsq(bins, 0.0);
        size_t count = 0;
        const auto window = hann_window(cfg.fft_size);
        std::vector<double> mono;
        for (uint32_t ch = 0; ch < cfg.channels; ++ch) {
            channel_slice(interleaved_pcm, frame_count, cfg.channels, ch, mono);
            for (size_t start = 0; start + cfg.fft_size <= mono.size(); start += cfg.hop_size) {
                std::vector<std::complex<double>> spec(cfg.fft_size);
                for (uint32_t i = 0; i < cfg.fft_size; ++i) {
                    spec[i] = std::complex<double>(mono[start + i] * window[i], 0.0);
                }
                transform(spec, false);
                for (size_t bin = 0; bin < bins; ++bin) {
                    const double power = std::norm(spec[bin]);
                    sum[bin] += power;
                    sumsq[bin] += power * power;
                }
                ++count;
            }
        }
        if (count == 0) {
            return NLE_ERR_INVALID_ARG;
        }
        out_profile.fft_size = cfg.fft_size;
        out_profile.sample_rate = cfg.sample_rate;
        out_profile.mean_power.resize(bins);
        out_profile.std_power.resize(bins);
        const double inv = 1.0 / static_cast<double>(count);
        for (size_t bin = 0; bin < bins; ++bin) {
            const double mean = sum[bin] * inv;
            const double var = std::max(0.0, sumsq[bin] * inv - mean * mean);
            out_profile.mean_power[bin] = static_cast<float>(mean);
            out_profile.std_power[bin] = static_cast<float>(std::sqrt(var));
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
        const NleStatus st = check_pcm(in_pcm, frame_count, cfg);
        if (st != NLE_OK || !out_pcm) {
            return NLE_ERR_INVALID_ARG;
        }
        const size_t bins = cfg.fft_size / 2 + 1;
        if (profile.mean_power.size() != bins || !std::isfinite(reduction_strength) || !std::isfinite(spectral_floor_db)) {
            return NLE_ERR_INVALID_ARG;
        }
        std::vector<double> mono;
        std::vector<double> processed;
        for (uint32_t ch = 0; ch < cfg.channels; ++ch) {
            channel_slice(in_pcm, frame_count, cfg.channels, ch, mono);
            WienerCtx ctx;
            ctx.profile = &profile;
            ctx.strength = reduction_strength;
            ctx.floor_db = spectral_floor_db;
            process_mono(mono, processed, cfg, apply_wiener, &ctx);
            for (size_t i = 0; i < frame_count; ++i) {
                out_pcm[i * cfg.channels + ch] = static_cast<float>(processed[i]);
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
        const NleStatus st = check_pcm(in_pcm, frame_count, cfg);
        if (st != NLE_OK || !out_pcm) {
            return NLE_ERR_INVALID_ARG;
        }
        for (const SpectralPatch& patch : patches) {
            if (!std::isfinite(patch.attenuation_db) || patch.attenuation_db > 0.0f) {
                return NLE_ERR_INVALID_ARG;
            }
        }
        std::vector<double> mono;
        std::vector<double> processed;
        PatchCtx ctx{&cfg, &patches};
        for (uint32_t ch = 0; ch < cfg.channels; ++ch) {
            channel_slice(in_pcm, frame_count, cfg.channels, ch, mono);
            process_mono(mono, processed, cfg, apply_patches, &ctx);
            for (size_t i = 0; i < frame_count; ++i) {
                out_pcm[i * cfg.channels + ch] = static_cast<float>(processed[i]);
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
    out_report = EbuR128Report{};
    try {
        if (!interleaved_pcm || frame_count == 0 || sample_rate < 8000 || channels == 0 || channels > 8) {
            return NLE_ERR_INVALID_ARG;
        }
        if (has_non_finite(interleaved_pcm, frame_count * channels)) {
            return NLE_ERR_INVALID_ARG;
        }
        std::vector<Biquad> shelf(channels);
        std::vector<Biquad> hp(channels);
        for (uint32_t c = 0; c < channels; ++c) {
            init_k_weighting(sample_rate, shelf[c], hp[c]);
        }
        std::vector<double> energy(frame_count, 0.0);
        std::vector<double> ch0(frame_count, 0.0);
        for (size_t i = 0; i < frame_count; ++i) {
            double e = 0.0;
            for (uint32_t c = 0; c < channels; ++c) {
                const double s = static_cast<double>(interleaved_pcm[i * channels + c]);
                if (c == 0) {
                    ch0[i] = s;
                }
                const double k = hp[c].process(shelf[c].process(s));
                e += k * k;
            }
            energy[i] = e;
        }
        const double peak = true_peak_linear(ch0);
        double peak_all = peak;
        if (channels > 1) {
            std::vector<double> extra(frame_count);
            for (uint32_t c = 1; c < channels; ++c) {
                for (size_t i = 0; i < frame_count; ++i) {
                    extra[i] = static_cast<double>(interleaved_pcm[i * channels + c]);
                }
                peak_all = std::max(peak_all, true_peak_linear(extra));
            }
        }

        const size_t block = std::max<size_t>(1, (static_cast<size_t>(sample_rate) * 400) / 1000);
        const size_t hop = std::max<size_t>(1, block / 4);
        const size_t short_len = std::max<size_t>(block, static_cast<size_t>(sample_rate) * 3);
        std::vector<double> prefix(frame_count + 1, 0.0);
        for (size_t i = 0; i < frame_count; ++i) {
            prefix[i + 1] = prefix[i] + energy[i];
        }
        auto window_mean = [&](size_t a, size_t b) {
            return (prefix[b] - prefix[a]) / static_cast<double>(b - a);
        };
        const size_t m0 = frame_count > block ? frame_count - block : 0;
        const size_t s0 = frame_count > short_len ? frame_count - short_len : 0;
        out_report.momentary_lufs = static_cast<float>(lufs_from_mean_square(window_mean(m0, frame_count)));
        out_report.short_term_lufs = static_cast<float>(lufs_from_mean_square(window_mean(s0, frame_count)));

        std::vector<double> gated;
        if (frame_count < block) {
            gated.push_back(window_mean(0, frame_count));
        } else {
            for (size_t pos = 0; pos + block <= frame_count; pos += hop) {
                const double mean = window_mean(pos, pos + block);
                if (lufs_from_mean_square(mean) > -70.0) {
                    gated.push_back(mean);
                }
            }
        }
        double integrated = -70.0;
        if (!gated.empty()) {
            double sum = 0.0;
            for (double v : gated) {
                sum += v;
            }
            const double rel = lufs_from_mean_square(sum / static_cast<double>(gated.size())) - 10.0;
            double gsum = 0.0;
            size_t gcount = 0;
            for (double v : gated) {
                if (lufs_from_mean_square(v) >= rel) {
                    gsum += v;
                    ++gcount;
                }
            }
            if (gcount > 0) {
                integrated = lufs_from_mean_square(gsum / static_cast<double>(gcount));
            }
        }
        out_report.integrated_lufs = static_cast<float>(integrated);

        std::vector<float> short_blocks;
        if (frame_count >= short_len) {
            const size_t short_hop = std::max<size_t>(1, sample_rate);
            for (size_t pos = 0; pos + short_len <= frame_count; pos += short_hop) {
                const double mean = window_mean(pos, pos + short_len);
                if (lufs_from_mean_square(mean) > -70.0) {
                    short_blocks.push_back(static_cast<float>(lufs_from_mean_square(mean)));
                }
            }
        }
        if (short_blocks.size() >= 2) {
            std::sort(short_blocks.begin(), short_blocks.end());
            const auto at = [&](double p) {
                const double idx = p * static_cast<double>(short_blocks.size() - 1);
                return short_blocks[static_cast<size_t>(std::clamp(idx, 0.0, static_cast<double>(short_blocks.size() - 1)))];
            };
            out_report.loudness_range_lu = std::max(0.0f, at(0.95) - at(0.10));
        } else {
            out_report.loudness_range_lu = 0.0f;
        }
        out_report.true_peak_dbtp = static_cast<float>(20.0 * std::log10(std::max(peak_all, 1e-8)));
        return NLE_OK;
    } catch (...) {
        return NLE_ERR_INTERNAL;
    }
}

} // namespace nle::audio
