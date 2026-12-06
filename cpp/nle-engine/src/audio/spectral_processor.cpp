#include "audio/spectral_processor.hpp"

#include <algorithm>
#include <cmath>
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

bool processor_has_pocketfft() noexcept {
#if defined(NLE_HAS_POCKETFFT)
    return true;
#else
    return false;
#endif
}

bool is_power_of_two_fft_size(uint32_t n) noexcept {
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

NleStatus compute_stft_spectrogram_db(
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
    if (!interleaved_pcm || frame_count == 0 || channels == 0 || !is_power_of_two_fft_size(fft_size)) {
        return NLE_ERR_INVALID_ARG;
    }
    // Default hop = N/4 → 75% overlap; Hann is COLA at this hop for weighted OLA synthesis.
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

NleStatus render_stft_spectrogram_rgba8(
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
    size_t nf = 0;
    size_t nb = 0;
    const NleStatus st = compute_stft_spectrogram_db(
        interleaved_pcm, frame_count, channels, fft_size, hop_size, db, nf, nb
    );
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
            const float t = (val_db + 84.0f) / 84.0f;
            uint8_t r = 0;
            uint8_t g = 0;
            uint8_t b = 0;
            magma_color(t, r, g, b);
            const size_t off = (static_cast<size_t>(y) * out_width + x) * 4;
            out_rgba[off + 0] = r;
            out_rgba[off + 1] = g;
            out_rgba[off + 2] = b;
            out_rgba[off + 3] = 255;
        }
    }
    return NLE_OK;
}

} // namespace nle::audio
