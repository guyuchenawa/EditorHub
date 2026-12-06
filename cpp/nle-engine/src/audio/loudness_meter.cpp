#include "audio/loudness_meter.hpp"

#include <algorithm>
#include <cmath>
#include <numbers>
#include <vector>

namespace nle::audio {
namespace {

struct Biquad {
    double b0 = 1.0, b1 = 0.0, b2 = 0.0, a1 = 0.0, a2 = 0.0;
    double z1 = 0.0, z2 = 0.0;

    double process(double x) noexcept {
        const double y = b0 * x + z1;
        z1 = b1 * x - a1 * y + z2;
        z2 = b2 * x - a2 * y;
        return y;
    }
};

void init_k_weighting(uint32_t sample_rate, Biquad& shelf, Biquad& hp) noexcept {
    if (sample_rate == 48000) {
        // Exact ITU-R BS.1770-4 Stage-1 / Stage-2 coefficients at 48 kHz
        shelf = {1.53512485958697, -2.69169618940638, 1.19839281085285, -1.69065929318241, 0.73248077421585};
        hp = {1.0, -2.0, 1.0, -1.99004745483398, 0.99007225036621};
        return;
    }
    const double fs = static_cast<double>(std::max<uint32_t>(8000, sample_rate));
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

double energy_to_lufs(double mean_sq) noexcept {
    if (!(mean_sq > 1e-20) || !std::isfinite(mean_sq)) {
        return -70.0;
    }
    return std::max(-70.0, -0.691 + 10.0 * std::log10(mean_sq));
}

/** 4× polyphase windowed-sinc true-peak estimator (half-band, 24 taps / phase). */
double true_peak_abs(const float* pcm, size_t frame_count, uint32_t channels) noexcept {
    // Kaiser-windowed sinc coefficients for 4× oversampling (normalized).
    // 12 taps each side → 24 taps, 4 phases.
    static constexpr int kHalf = 12;
    static constexpr int kFactor = 4;
    double max_abs = 0.0;

    auto sinc = [](double x) -> double {
        if (std::abs(x) < 1e-12) {
            return 1.0;
        }
        const double px = std::numbers::pi_v<double> * x;
        return std::sin(px) / px;
    };
    auto kaiser = [](double n, double N, double beta) -> double {
        // I0 approximation
        auto i0 = [](double x) {
            double sum = 1.0, t = 1.0;
            const double half = x * 0.5;
            for (int k = 1; k <= 20; ++k) {
                t *= (half / static_cast<double>(k));
                sum += t * t;
            }
            return sum;
        };
        const double r = (2.0 * n) / N - 1.0;
        const double a = std::sqrt(std::max(0.0, 1.0 - r * r));
        return i0(beta * a) / i0(beta);
    };

    double taps[kFactor][kHalf * 2]{};
    for (int phase = 0; phase < kFactor; ++phase) {
        double sum = 0.0;
        for (int i = 0; i < kHalf * 2; ++i) {
            const double n = static_cast<double>(i - kHalf) + static_cast<double>(phase) / kFactor;
            const double w = kaiser(static_cast<double>(i), static_cast<double>(kHalf * 2 - 1), 8.0);
            taps[phase][i] = sinc(n) * w;
            sum += taps[phase][i];
        }
        if (std::abs(sum) > 1e-12) {
            for (int i = 0; i < kHalf * 2; ++i) {
                taps[phase][i] /= sum;
            }
        }
    }

    for (uint32_t ch = 0; ch < channels; ++ch) {
        for (size_t i = 0; i < frame_count; ++i) {
            const double s = static_cast<double>(pcm[i * channels + ch]);
            max_abs = std::max(max_abs, std::abs(s));
            if (i + 1 >= frame_count) {
                continue;
            }
            for (int phase = 1; phase < kFactor; ++phase) {
                double y = 0.0;
                for (int t = 0; t < kHalf * 2; ++t) {
                    const int src = static_cast<int>(i) - kHalf + 1 + t;
                    if (src < 0 || static_cast<size_t>(src) >= frame_count) {
                        continue;
                    }
                    y += taps[phase][t] * static_cast<double>(pcm[static_cast<size_t>(src) * channels + ch]);
                }
                max_abs = std::max(max_abs, std::abs(y));
            }
        }
    }
    return max_abs;
}

double channel_weight(uint32_t channels, uint32_t ch) noexcept {
    // BS.1770-4 Table 1: L/R/C = 1.0; Ls/Rs = 1.41; LFE ignored (we have no LFE layout here)
    if (channels == 1) {
        return 1.0;
    }
    if (channels == 2) {
        return 1.0;
    }
    if (ch <= 2) {
        return 1.0;
    }
    if (ch <= 4) {
        return 1.41;
    }
    return 1.0;
}

NleStatus measure_impl(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    EbuR128Report& out_report
) {
    out_report = EbuR128Report{};
    if (!interleaved_pcm || frame_count == 0 || sample_rate == 0 || channels == 0 || channels > 8) {
        return NLE_ERR_INVALID_ARG;
    }

    Biquad shelf[8]{};
    Biquad hp[8]{};
    for (uint32_t c = 0; c < channels; ++c) {
        init_k_weighting(sample_rate, shelf[c], hp[c]);
    }

    const size_t block_frames = std::max<size_t>(1, (static_cast<size_t>(sample_rate) * 400) / 1000);
    const size_t hop_frames = std::max<size_t>(1, block_frames / 4);
    const size_t short_term_frames = std::max<size_t>(1, static_cast<size_t>(sample_rate) * 3);

    std::vector<double> frame_energy(frame_count, 0.0);
    for (size_t i = 0; i < frame_count; ++i) {
        double e = 0.0;
        for (uint32_t c = 0; c < channels; ++c) {
            const double s = static_cast<double>(interleaved_pcm[i * channels + c]);
            if (!std::isfinite(s)) {
                return NLE_ERR_INVALID_ARG;
            }
            const double k = hp[c].process(shelf[c].process(s));
            const double w = channel_weight(channels, c);
            e += w * k * k;
        }
        frame_energy[i] = e;
    }

    std::vector<double> prefix(frame_count + 1, 0.0);
    for (size_t i = 0; i < frame_count; ++i) {
        prefix[i + 1] = prefix[i] + frame_energy[i];
    }

    auto mean_range = [&](size_t start, size_t end) -> double {
        if (end <= start) {
            return 0.0;
        }
        return (prefix[end] - prefix[start]) / static_cast<double>(end - start);
    };

    const size_t m_start = (frame_count > block_frames) ? (frame_count - block_frames) : 0;
    const size_t st_start = (frame_count > short_term_frames) ? (frame_count - short_term_frames) : 0;

    // Gated integrated + short-term histogram for LRA
    std::vector<double> abs_gated_means;
    std::vector<double> short_term_lufs_blocks;
    if (frame_count < block_frames) {
        abs_gated_means.push_back(mean_range(0, frame_count));
    } else {
        for (size_t pos = 0; pos + block_frames <= frame_count; pos += hop_frames) {
            const double bm = mean_range(pos, pos + block_frames);
            if (energy_to_lufs(bm) > -70.0) {
                abs_gated_means.push_back(bm);
            }
        }
        for (size_t pos = 0; pos + short_term_frames <= frame_count; pos += hop_frames) {
            short_term_lufs_blocks.push_back(energy_to_lufs(mean_range(pos, pos + short_term_frames)));
        }
    }

    double integrated = -70.0;
    if (!abs_gated_means.empty()) {
        double ungated_sum = 0.0;
        for (double bm : abs_gated_means) {
            ungated_sum += bm;
        }
        const double rel_thresh =
            energy_to_lufs(ungated_sum / static_cast<double>(abs_gated_means.size())) - 10.0;
        double gated_sum = 0.0;
        size_t gated_cnt = 0;
        for (double bm : abs_gated_means) {
            if (energy_to_lufs(bm) >= rel_thresh) {
                gated_sum += bm;
                ++gated_cnt;
            }
        }
        if (gated_cnt > 0) {
            integrated = energy_to_lufs(gated_sum / static_cast<double>(gated_cnt));
        }
    }

    double lra = 0.0;
    if (short_term_lufs_blocks.size() >= 2) {
        std::vector<double> gated_st;
        gated_st.reserve(short_term_lufs_blocks.size());
        // Absolute gate −70 LUFS then relative gate vs ungated mean −20 LU (EBU Tech 3342)
        double sum = 0.0;
        size_t n = 0;
        for (double v : short_term_lufs_blocks) {
            if (v > -70.0) {
                sum += v;
                ++n;
            }
        }
        if (n > 0) {
            const double rel = (sum / static_cast<double>(n)) - 20.0;
            for (double v : short_term_lufs_blocks) {
                if (v >= rel) {
                    gated_st.push_back(v);
                }
            }
        }
        if (gated_st.size() >= 2) {
            std::sort(gated_st.begin(), gated_st.end());
            const auto pct = [&](double p) {
                const double idx = p * static_cast<double>(gated_st.size() - 1);
                const size_t i0 = static_cast<size_t>(idx);
                const size_t i1 = std::min(gated_st.size() - 1, i0 + 1);
                const double t = idx - static_cast<double>(i0);
                return gated_st[i0] * (1.0 - t) + gated_st[i1] * t;
            };
            lra = std::max(0.0, pct(0.95) - pct(0.10));
        }
    }

    const double tp = true_peak_abs(interleaved_pcm, frame_count, channels);
    out_report.momentary_lufs = static_cast<float>(energy_to_lufs(mean_range(m_start, frame_count)));
    out_report.short_term_lufs = static_cast<float>(energy_to_lufs(mean_range(st_start, frame_count)));
    out_report.integrated_lufs = static_cast<float>(integrated);
    out_report.loudness_range_lu = static_cast<float>(lra);
    out_report.true_peak_dbtp = static_cast<float>(20.0 * std::log10(std::max(tp, 1e-12)));
    return NLE_OK;
}

} // namespace

NleStatus measure_ebu_r128(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    EbuR128Report& out_report
) noexcept {
    try {
        return measure_impl(interleaved_pcm, frame_count, sample_rate, channels, out_report);
    } catch (...) {
        out_report = EbuR128Report{};
        return NLE_ERR_INTERNAL;
    }
}

NleStatus measure_ebu_r128_metrics(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    NleLoudnessMetrics& out_metrics
) noexcept {
    EbuR128Report report{};
    const NleStatus st = measure_ebu_r128(interleaved_pcm, frame_count, sample_rate, channels, report);
    out_metrics.momentary_lufs = report.momentary_lufs;
    out_metrics.short_term_lufs = report.short_term_lufs;
    out_metrics.integrated_lufs = report.integrated_lufs;
    out_metrics.true_peak_dbtp = report.true_peak_dbtp;
    return st;
}

} // namespace nle::audio
