#include "audio/loudness_meter.hpp"

#include <algorithm>
#include <cmath>
#include <numbers>
#include <vector>

namespace nle::audio {
namespace {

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

/** ITU-R BS.1770-4 K-weighting: stage-1 high shelf + stage-2 RLB high-pass. */
void init_k_weighting(uint32_t sample_rate, BiquadDouble& shelf, BiquadDouble& hp) noexcept {
    if (sample_rate == 48000) {
        shelf = {1.53512485958697, -2.69169618940638, 1.19839281085285, -1.69065929318241, 0.73248077421585, 0.0, 0.0};
        hp = {1.0, -2.0, 1.0, -1.99004745483398, 0.99007225036621, 0.0, 0.0};
        return;
    }
    const double fs = static_cast<double>(std::max<uint32_t>(8000, sample_rate));
    // Stage 1: ~+4 dB high-shelf at 1681.97 Hz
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

/**
 * BS.1770-4 Table 1 channel weights for common interleaved layouts
 * (1=mono, 2=stereo, 6=5.1, 8=7.1). LFE (index 3 in 5.1/7.1) is excluded.
 */
double channel_weight(uint32_t channels, uint32_t ch) noexcept {
    static constexpr double kSurround = 1.41; // ≈ +1.5 dB
    if (channels <= 2) {
        return 1.0;
    }
    if (channels == 3) {
        return 1.0; // L, R, C
    }
    // 4+ : treat as 5.1 / 7.1 style ordering L R C LFE Ls Rs [Lb Rb]
    switch (ch) {
        case 0: // L
        case 1: // R
        case 2: // C
            return 1.0;
        case 3: // LFE
            return 0.0;
        case 4: // Ls
        case 5: // Rs
        case 6: // Lb / Lrs
        case 7: // Rb / Rrs
            return kSurround;
        default:
            return 1.0;
    }
}

double energy_to_lufs(double mean_sq) noexcept {
    if (mean_sq <= 1e-12) {
        return -70.0;
    }
    return std::max(-70.0, -0.691 + 10.0 * std::log10(mean_sq));
}

} // namespace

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
    double weights[8]{};
    for (uint32_t c = 0; c < channels; ++c) {
        init_k_weighting(sample_rate, shelf[c], hp[c]);
        weights[c] = channel_weight(channels, c);
    }

    const size_t block_frames = std::max<size_t>(1, (static_cast<size_t>(sample_rate) * 400) / 1000); // 400 ms
    const size_t hop_frames = std::max<size_t>(1, block_frames / 4); // 75% overlap → 100 ms
    const size_t short_term_frames = std::max<size_t>(1, static_cast<size_t>(sample_rate) * 3); // 3 s

    std::vector<double> frame_energy(frame_count, 0.0);
    double max_true_peak = 0.0;

    for (size_t i = 0; i < frame_count; ++i) {
        double e = 0.0;
        for (uint32_t c = 0; c < channels; ++c) {
            const double s = static_cast<double>(interleaved_pcm[i * channels + c]);
            max_true_peak = std::max(max_true_peak, std::abs(s));
            // 4x Catmull-Rom cubic oversampling for inter-sample True Peak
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
            if (weights[c] <= 0.0) {
                continue; // LFE excluded from loudness
            }
            const double k_sample = hp[c].process(shelf[c].process(s));
            e += weights[c] * k_sample * k_sample;
        }
        frame_energy[i] = e;
    }

    // Prefix sum for O(1) sliding-window mean energy
    std::vector<double> prefix(frame_count + 1, 0.0);
    for (size_t i = 0; i < frame_count; ++i) {
        prefix[i + 1] = prefix[i] + frame_energy[i];
    }

    // Momentary (latest 400 ms) & Short-Term (latest 3 s)
    const size_t m_start = (frame_count > block_frames) ? (frame_count - block_frames) : 0;
    const double m_mean = (prefix[frame_count] - prefix[m_start]) / static_cast<double>(frame_count - m_start);
    const size_t st_start = (frame_count > short_term_frames) ? (frame_count - short_term_frames) : 0;
    const double st_mean = (prefix[frame_count] - prefix[st_start]) / static_cast<double>(frame_count - st_start);

    // Gated Integrated LUFS: absolute gate (-70 LUFS) then relative (-10 LU)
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
        for (double bm : block_means) {
            ungated_sum += bm;
        }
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

} // namespace nle::audio
