#include "audio/beat_detector.hpp"

#include <algorithm>
#include <cmath>
#include <complex>
#include <limits>
#include <numbers>

namespace nle::audio {
namespace {

void fft_radix2(std::vector<std::complex<double>>& buf) {
    const std::size_t n = buf.size();
    for (std::size_t i = 1, j = 0; i < n; ++i) {
        std::size_t bit = n >> 1;
        for (; j & bit; bit >>= 1) {
            j ^= bit;
        }
        j ^= bit;
        if (i < j) {
            std::swap(buf[i], buf[j]);
        }
    }
    for (std::size_t len = 2; len <= n; len <<= 1) {
        const double ang = -2.0 * std::numbers::pi / static_cast<double>(len);
        const std::complex<double> wlen(std::cos(ang), std::sin(ang));
        for (std::size_t i = 0; i < n; i += len) {
            std::complex<double> w(1.0, 0.0);
            for (std::size_t j = 0; j < len / 2; ++j) {
                const auto u = buf[i + j];
                const auto v = buf[i + j + len / 2] * w;
                buf[i + j] = u + v;
                buf[i + j + len / 2] = u - v;
                w *= wlen;
            }
        }
    }
}

std::vector<float> downmix_mono(
    const float* interleaved_pcm,
    std::size_t frame_count,
    uint32_t channels) {
    if (!interleaved_pcm || frame_count == 0 || channels == 0) {
        return {};
    }
    if (frame_count > std::numeric_limits<std::size_t>::max() / static_cast<std::size_t>(channels)) {
        return {};
    }
    std::vector<float> mono(frame_count, 0.0f);
    const double inv_ch = 1.0 / static_cast<double>(channels);
    for (std::size_t i = 0; i < frame_count; ++i) {
        double sum = 0.0;
        const std::size_t base = i * static_cast<std::size_t>(channels);
        for (uint32_t c = 0; c < channels; ++c) {
            const float s = interleaved_pcm[base + c];
            if (std::isfinite(s)) {
                sum += static_cast<double>(s);
            }
        }
        const double avg = sum * inv_ch;
        mono[i] = std::isfinite(avg) ? static_cast<float>(avg) : 0.0f;
    }
    return mono;
}

}  // namespace

BeatDetectResult detect_beats_pcm(
    const float* interleaved_pcm,
    std::size_t frame_count,
    uint32_t channels,
    uint32_t sample_rate_hz) {
    BeatDetectResult out;
    if (!interleaved_pcm || frame_count < 1024 || channels == 0 || sample_rate_hz == 0 ||
        frame_count > std::numeric_limits<std::size_t>::max() / static_cast<std::size_t>(channels)) {
        return out;
    }

    const auto mono = downmix_mono(interleaved_pcm, frame_count, channels);
    constexpr std::size_t kFftSize = 1024;
    constexpr std::size_t kHopSize = 256;

    std::vector<double> hann(kFftSize, 0.0);
    for (std::size_t i = 0; i < kFftSize; ++i) {
        hann[i] = 0.5 * (1.0 - std::cos(2.0 * std::numbers::pi * static_cast<double>(i) /
                                        static_cast<double>(kFftSize - 1)));
    }

    const std::size_t num_bins = kFftSize / 2 + 1;
    const double bin_hz = static_cast<double>(sample_rate_hz) / static_cast<double>(kFftSize);
    std::vector<double> weights(num_bins, 1.0);
    for (std::size_t b = 0; b < num_bins; ++b) {
        const double hz = static_cast<double>(b) * bin_hz;
        if (hz >= 40.0 && hz <= 160.0) {
            weights[b] = 2.5;
        } else if (hz >= 2000.0 && hz <= 8000.0) {
            weights[b] = 1.5;
        }
    }

    std::vector<double> prev_mag(num_bins, 0.0);
    std::vector<double> flux;
    std::vector<std::complex<double>> fft_buf(kFftSize);

    for (std::size_t pos = 0; pos + kFftSize <= mono.size(); pos += kHopSize) {
        for (std::size_t i = 0; i < kFftSize; ++i) {
            fft_buf[i] = std::complex<double>(static_cast<double>(mono[pos + i]) * hann[i], 0.0);
        }
        fft_radix2(fft_buf);

        double f = 0.0;
        for (std::size_t b = 1; b < num_bins; ++b) {
            const double mag = std::abs(fft_buf[b]);
            const double diff = mag - prev_mag[b];
            if (diff > 0.0) {
                f += diff * weights[b];
            }
            prev_mag[b] = mag;
        }
        flux.push_back(f);
    }

    if (flux.size() < 5) {
        return out;
    }

    const double max_flux = *std::max_element(flux.begin(), flux.end());
    if (!std::isfinite(max_flux) || max_flux <= 1e-9) {
        return out;
    }
    for (double& v : flux) {
        v /= max_flux;
    }

    const std::size_t refractory_hops =
        std::max<std::size_t>(1, static_cast<std::size_t>(0.18 * sample_rate_hz / kHopSize));
    std::size_t last_peak_hop = 0;
    bool has_last = false;

    for (std::size_t i = 2; i + 2 < flux.size(); ++i) {
        const std::size_t w0 = (i >= 10) ? (i - 10) : 0;
        const std::size_t w1 = std::min(flux.size(), i + 11);
        double avg = 0.0;
        for (std::size_t j = w0; j < w1; ++j) {
            avg += flux[j];
        }
        avg /= static_cast<double>(w1 - w0);

        const double thresh = std::max(0.12, avg * 1.65);
        if (flux[i] > thresh && flux[i] >= flux[i - 1] && flux[i] > flux[i + 1]) {
            if (!has_last || (i - last_peak_hop) >= refractory_hops) {
                BeatMarker m;
                m.time_sec = static_cast<double>(i * kHopSize) / static_cast<double>(sample_rate_hz);
                m.strength = static_cast<float>(std::clamp(flux[i], 0.0, 1.0));
                m.is_downbeat = (out.beats.size() % 4 == 0);
                out.beats.push_back(m);
                last_peak_hop = i;
                has_last = true;
            }
        }
    }

    if (out.beats.size() >= 2) {
        std::vector<double> ibis;
        ibis.reserve(out.beats.size() - 1);
        for (std::size_t i = 1; i < out.beats.size(); ++i) {
            const double dt = out.beats[i].time_sec - out.beats[i - 1].time_sec;
            if (dt > 0.25 && dt < 1.5) {
                ibis.push_back(dt);
            }
        }
        if (!ibis.empty()) {
            std::sort(ibis.begin(), ibis.end());
            const double median_dt = ibis[ibis.size() / 2];
            double bpm = 60.0 / median_dt;
            while (bpm < 60.0) bpm *= 2.0;
            while (bpm > 200.0) bpm *= 0.5;
            out.estimated_bpm = static_cast<float>(bpm);
        }
    }

    return out;
}

std::vector<SilenceRange> detect_silences_pcm(
    const float* interleaved_pcm,
    std::size_t frame_count,
    uint32_t channels,
    uint32_t sample_rate_hz,
    float threshold_db,
    float min_silence_ms,
    float padding_ms) {
    std::vector<SilenceRange> out;
    if (!interleaved_pcm || frame_count == 0 || channels == 0 || sample_rate_hz == 0 ||
        !std::isfinite(threshold_db) || !std::isfinite(min_silence_ms) || !std::isfinite(padding_ms) ||
        frame_count > std::numeric_limits<std::size_t>::max() / static_cast<std::size_t>(channels)) {
        return out;
    }

    const auto mono = downmix_mono(interleaved_pcm, frame_count, channels);
    const std::size_t win_frames = std::max<std::size_t>(1, sample_rate_hz / 100);  // 10 ms
    const double min_sec = std::max(0.05, static_cast<double>(min_silence_ms) / 1000.0);
    const double pad_sec = std::max(0.0, static_cast<double>(padding_ms) / 1000.0);

    bool in_silence = false;
    double sil_start = 0.0;

    for (std::size_t pos = 0; pos < mono.size(); pos += win_frames) {
        const std::size_t end = std::min(mono.size(), pos + win_frames);
        double sq = 0.0;
        for (std::size_t i = pos; i < end; ++i) {
            const double s = static_cast<double>(mono[i]);
            sq += s * s;
        }
        const double rms = std::sqrt(sq / static_cast<double>(end - pos));
        const double db = 20.0 * std::log10(std::max(rms, 1e-7));
        const double t_sec = static_cast<double>(pos) / static_cast<double>(sample_rate_hz);

        if (db < static_cast<double>(threshold_db)) {
            if (!in_silence) {
                in_silence = true;
                sil_start = t_sec;
            }
        } else if (in_silence) {
            in_silence = false;
            if ((t_sec - sil_start) >= min_sec) {
                const double s0 = sil_start + pad_sec;
                const double s1 = t_sec - pad_sec;
                if (s1 > s0 + 0.01) {
                    out.push_back(SilenceRange{s0, s1});
                }
            }
        }
    }

    if (in_silence) {
        const double total_sec = static_cast<double>(mono.size()) / static_cast<double>(sample_rate_hz);
        if ((total_sec - sil_start) >= min_sec) {
            const double s0 = sil_start + pad_sec;
            const double s1 = total_sec - pad_sec;
            if (s1 > s0 + 0.01) {
                out.push_back(SilenceRange{s0, s1});
            }
        }
    }

    return out;
}

}  // namespace nle::audio
