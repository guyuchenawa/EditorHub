#include "audio/loudness_meter.hpp"
#include "audio/spectral_processor.hpp"

#include <cmath>
#include <cstdio>
#include <numbers>
#include <vector>

namespace {

int g_fails = 0;

#define EXPECT(cond)                                                                              \
    do {                                                                                          \
        if (!(cond)) {                                                                            \
            std::printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);                            \
            ++g_fails;                                                                            \
        }                                                                                         \
    } while (0)

std::vector<float> tone_stereo(
    uint32_t sr,
    double seconds,
    double hz,
    double peak_amp,
    double phase = 0.0
) {
    const size_t n = static_cast<size_t>(sr * seconds);
    std::vector<float> pcm(n * 2, 0.0f);
    for (size_t i = 0; i < n; ++i) {
        const double t = static_cast<double>(i) / static_cast<double>(sr);
        const float s = static_cast<float>(peak_amp * std::sin(2.0 * std::numbers::pi_v<double> * hz * t + phase));
        pcm[i * 2 + 0] = s;
        pcm[i * 2 + 1] = s;
    }
    return pcm;
}

double rms_db(const float* pcm, size_t frames, uint32_t ch, double band_hz, uint32_t sr) {
    // Simple Goertzel-ish energy around band_hz via time-domain correlator
    double c = 0.0, s = 0.0;
    const double w = 2.0 * std::numbers::pi_v<double> * band_hz / static_cast<double>(sr);
    for (size_t i = 0; i < frames; ++i) {
        const double x = static_cast<double>(pcm[i * ch]);
        c += x * std::cos(w * static_cast<double>(i));
        s += x * std::sin(w * static_cast<double>(i));
    }
    const double mag = 2.0 * std::sqrt(c * c + s * s) / static_cast<double>(frames);
    return 20.0 * std::log10(std::max(mag, 1e-12));
}

double snr_db(const float* signal, const float* noisy, size_t frames, uint32_t channels) {
    double sig = 0.0, noise = 0.0;
    for (size_t i = 0; i < frames * channels; ++i) {
        const double s = static_cast<double>(signal[i]);
        const double n = static_cast<double>(noisy[i]) - s;
        sig += s * s;
        noise += n * n;
    }
    return 10.0 * std::log10(std::max(sig, 1e-20) / std::max(noise, 1e-20));
}

bool finite_pcm(const float* pcm, size_t n) {
    for (size_t i = 0; i < n; ++i) {
        if (!std::isfinite(pcm[i])) {
            return false;
        }
    }
    return true;
}

void test_cola_perfect_reconstruction() {
    constexpr uint32_t kSr = 48000;
    nle::audio::StftConfig cfg{kSr, 1024, 256, 2};
    auto pcm = tone_stereo(kSr, 1.0, 440.0, 0.25);
    std::vector<float> out(pcm.size(), 0.0f);
    EXPECT(
        nle::audio::SpectralProcessor::attenuate_patches(pcm.data(), out.data(), pcm.size() / 2, cfg, {}) ==
        NLE_OK
    );
    EXPECT(finite_pcm(out.data(), out.size()));
    double err = 0.0, energy = 0.0;
    for (size_t i = 0; i < pcm.size(); ++i) {
        const double d = static_cast<double>(out[i] - pcm[i]);
        err += d * d;
        energy += static_cast<double>(pcm[i]) * static_cast<double>(pcm[i]);
    }
    const double rms_diff = std::sqrt(err / static_cast<double>(pcm.size()));
    EXPECT(rms_diff < 1e-4);
    EXPECT(10.0 * std::log10(std::max(err, 1e-30) / std::max(energy, 1e-30)) < -80.0);
}

void test_wiener_snr_gain() {
    constexpr uint32_t kSr = 48000;
    nle::audio::StftConfig cfg{kSr, 1024, 256, 2};
    const size_t lead = kSr / 2; // 0.5 s noise print
    const size_t tone_n = kSr * 2;
    const size_t total = lead + tone_n;
    std::vector<float> noisy(total * 2, 0.0f);
    std::vector<float> clean(total * 2, 0.0f);

    // Deterministic LCG noise
    uint32_t rng = 0xC0FFEEu;
    auto next_u = [&]() {
        rng = rng * 1664525u + 1013904223u;
        return rng;
    };
    for (size_t i = 0; i < total; ++i) {
        const double n0 = (static_cast<double>(next_u() & 0xFFFF) / 65535.0 - 0.5) * 2.0 * 0.08 * std::sqrt(12.0);
        const double n1 = (static_cast<double>(next_u() & 0xFFFF) / 65535.0 - 0.5) * 2.0 * 0.08 * std::sqrt(12.0);
        double s0 = 0.0, s1 = 0.0;
        if (i >= lead) {
            const double t = static_cast<double>(i - lead) / static_cast<double>(kSr);
            s0 = s1 = 0.25 * std::sin(2.0 * std::numbers::pi_v<double> * 1000.0 * t);
        }
        clean[i * 2 + 0] = static_cast<float>(s0);
        clean[i * 2 + 1] = static_cast<float>(s1);
        noisy[i * 2 + 0] = static_cast<float>(s0 + n0);
        noisy[i * 2 + 1] = static_cast<float>(s1 + n1);
    }

    nle::audio::NoisePrintProfile profile;
    EXPECT(
        nle::audio::SpectralProcessor::capture_noise_print(noisy.data(), lead, cfg, profile) == NLE_OK
    );
    std::vector<float> denoised(noisy.size(), 0.0f);
    EXPECT(
        nle::audio::SpectralProcessor::denoise_wiener(
            noisy.data(),
            denoised.data(),
            total,
            cfg,
            profile,
            1.0f
        ) == NLE_OK
    );
    EXPECT(finite_pcm(denoised.data(), denoised.size()));

    const double snr_in = snr_db(clean.data() + lead * 2, noisy.data() + lead * 2, tone_n, 2);
    const double snr_out = snr_db(clean.data() + lead * 2, denoised.data() + lead * 2, tone_n, 2);
    EXPECT(snr_out - snr_in >= 10.0);

    const double tone_in = rms_db(clean.data() + lead * 2, tone_n, 2, 1000.0, kSr);
    const double tone_out = rms_db(denoised.data() + lead * 2, tone_n, 2, 1000.0, kSr);
    EXPECT(std::abs(tone_out - tone_in) <= 2.0);
}

void test_tf_region_repair() {
    constexpr uint32_t kSr = 48000;
    nle::audio::StftConfig cfg{kSr, 1024, 256, 1};
    const size_t n = kSr * 2;
    std::vector<float> pcm(n, 0.0f);
    for (size_t i = 0; i < n; ++i) {
        const double t = static_cast<double>(i) / static_cast<double>(kSr);
        double s = 0.3 * std::sin(2.0 * std::numbers::pi_v<double> * 440.0 * t);
        if (t >= 0.5 && t <= 1.5) {
            s += 0.25 * std::sin(2.0 * std::numbers::pi_v<double> * 3000.0 * t);
        }
        pcm[i] = static_cast<float>(s);
    }
    nle::audio::SpectralPatch patch{
        0.45,
        1.55,
        2800.0f,
        3200.0f,
        -30.0f,
        0.15f,
    };
    std::vector<float> out(n, 0.0f);
    EXPECT(
        nle::audio::SpectralProcessor::attenuate_patches(pcm.data(), out.data(), n, cfg, {patch}) ==
        NLE_OK
    );
    EXPECT(finite_pcm(out.data(), out.size()));

    auto goertzel_power = [&](const float* x, double hz, size_t i0, size_t i1) {
        double c = 0.0;
        double s = 0.0;
        const double w = 2.0 * std::numbers::pi_v<double> * hz / static_cast<double>(kSr);
        for (size_t i = i0; i < i1; ++i) {
            const double v = static_cast<double>(x[i]);
            c += v * std::cos(w * static_cast<double>(i));
            s += v * std::sin(w * static_cast<double>(i));
        }
        return c * c + s * s;
    };
    const size_t a0 = static_cast<size_t>(0.6 * kSr);
    const size_t a1 = static_cast<size_t>(1.4 * kSr);
    const double hum_in = goertzel_power(pcm.data(), 3000.0, a0, a1);
    const double hum_out = goertzel_power(out.data(), 3000.0, a0, a1);
    const double drop_db = 10.0 * std::log10(std::max(hum_in, 1e-20) / std::max(hum_out, 1e-20));
    EXPECT(drop_db >= 18.0);

    const double voice_in = goertzel_power(pcm.data(), 440.0, a0, a1);
    const double voice_out = goertzel_power(out.data(), 440.0, a0, a1);
    const double voice_db = 10.0 * std::log10(std::max(voice_out, 1e-20) / std::max(voice_in, 1e-20));
    EXPECT(std::abs(voice_db) <= 1.0);
}

/** Peak amplitude for a sine whose RMS is `rms_dbfs` (dBFS). */
double peak_for_rms_dbfs(double rms_dbfs) {
    return std::pow(10.0, rms_dbfs / 20.0) * std::sqrt(2.0);
}

void test_ebu_r128_calibration_minus23_and_minus14() {
    constexpr uint32_t kSr = 48000;

    // Stereo 1 kHz at −23.0 dBFS RMS per channel → BS.1770-4 stereo sum ≈ −20.0 LUFS
    // (K-weighting nearly cancels the −0.691 offset on a 1 kHz tone).
    {
        auto pcm = tone_stereo(kSr, 4.0, 1000.0, peak_for_rms_dbfs(-23.0));
        nle::audio::EbuR128Report report{};
        EXPECT(
            nle::audio::SpectralProcessor::measure_ebu_r128(pcm.data(), pcm.size() / 2, kSr, 2, report) ==
            NLE_OK
        );
        EXPECT(std::isfinite(report.momentary_lufs));
        EXPECT(std::isfinite(report.short_term_lufs));
        EXPECT(std::isfinite(report.integrated_lufs));
        EXPECT(std::isfinite(report.true_peak_dbtp));
        EXPECT(std::abs(report.integrated_lufs - (-20.0f)) <= 0.5f);
        // Explicit −23 LUFS mono target: same RMS on one channel reads ≈ −23 LUFS
        auto mono = tone_stereo(kSr, 4.0, 1000.0, peak_for_rms_dbfs(-23.0));
        for (size_t i = 0; i < mono.size() / 2; ++i) {
            mono[i * 2 + 1] = 0.0f;
        }
        // Better: true mono buffer
        std::vector<float> mono_pcm(kSr * 4, 0.0f);
        const double pk = peak_for_rms_dbfs(-23.0);
        for (size_t i = 0; i < mono_pcm.size(); ++i) {
            const double t = static_cast<double>(i) / static_cast<double>(kSr);
            mono_pcm[i] = static_cast<float>(pk * std::sin(2.0 * std::numbers::pi_v<double> * 1000.0 * t));
        }
        nle::audio::EbuR128Report mono_r{};
        EXPECT(
            nle::audio::measure_ebu_r128(mono_pcm.data(), mono_pcm.size(), kSr, 1, mono_r) == NLE_OK
        );
        EXPECT(std::abs(mono_r.integrated_lufs - (-23.0f)) <= 0.5f);
    }

    // Stereo target −14.0 LUFS integrated: choose RMS so stereo sum ≈ −14 LUFS
    // For 1 kHz stereo, integrated ≈ RMS_dBFS + 3.0 (approx) → RMS ≈ −17 dBFS
    {
        auto pcm = tone_stereo(kSr, 4.0, 1000.0, peak_for_rms_dbfs(-17.0));
        nle::audio::EbuR128Report report{};
        EXPECT(nle::audio::measure_ebu_r128(pcm.data(), pcm.size() / 2, kSr, 2, report) == NLE_OK);
        EXPECT(std::abs(report.integrated_lufs - (-14.0f)) <= 0.5f);
        EXPECT(report.momentary_lufs > -70.0f);
        EXPECT(report.short_term_lufs > -70.0f);
    }

    // True Peak: fs/4 sine at 0 dBFS with phase offset produces inter-sample peaks
    {
        const size_t n = kSr;
        std::vector<float> isp(n, 0.0f);
        const double phase = std::numbers::pi_v<double> / 4.0;
        for (size_t i = 0; i < n; ++i) {
            const double t = static_cast<double>(i) / static_cast<double>(kSr);
            isp[i] = static_cast<float>(std::sin(2.0 * std::numbers::pi_v<double> * (kSr / 4.0) * t + phase));
        }
        nle::audio::EbuR128Report tp{};
        EXPECT(nle::audio::measure_ebu_r128(isp.data(), n, kSr, 1, tp) == NLE_OK);
        EXPECT(tp.true_peak_dbtp > 0.0f);
        EXPECT(std::isfinite(tp.true_peak_dbtp));
    }
}

void test_heatmap_and_null_guards() {
    constexpr uint32_t kSr = 48000;
    nle::audio::StftConfig cfg{kSr, 512, 128, 2};
    auto pcm = tone_stereo(kSr, 0.25, 880.0, 0.2);
    std::vector<uint8_t> rgba(64 * 48 * 4, 0);
    EXPECT(
        nle::audio::SpectralProcessor::render_heatmap_rgba8(
            pcm.data(),
            pcm.size() / 2,
            cfg,
            64,
            48,
            rgba.data()
        ) == NLE_OK
    );
    EXPECT(rgba[3] == 255);

    nle::audio::EbuR128Report r{};
    EXPECT(nle::audio::measure_ebu_r128(nullptr, 10, kSr, 2, r) == NLE_ERR_INVALID_ARG);
    nle::audio::NoisePrintProfile p;
    EXPECT(nle::audio::SpectralProcessor::capture_noise_print(nullptr, 10, cfg, p) == NLE_ERR_INVALID_ARG);
}

} // namespace

int main() {
    test_cola_perfect_reconstruction();
    test_wiener_snr_gain();
    test_tf_region_repair();
    test_ebu_r128_calibration_minus23_and_minus14();
    test_heatmap_and_null_guards();
    if (g_fails != 0) {
        std::printf("nle_spectral_processor_tests FAILED (%d)\n", g_fails);
        return 1;
    }
    std::printf("nle_spectral_processor_tests passed\n");
    return 0;
}
