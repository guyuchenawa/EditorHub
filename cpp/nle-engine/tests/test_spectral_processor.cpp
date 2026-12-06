#include "audio/spectral_processor.hpp"

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <numeric>
#include <vector>

namespace {

int g_fails = 0;

void expect(bool cond, const char* expr, int line) {
    if (!cond) {
        std::fprintf(stderr, "FAIL %d %s\n", line, expr);
        ++g_fails;
    }
}

#define EXPECT(cond) expect(static_cast<bool>(cond), #cond, __LINE__)

float white(uint32_t& state) {
    state = state * 1664525u + 1013904223u;
    const float u = static_cast<float>(state >> 8) * (1.0f / 16777216.0f);
    return u * 2.0f - 1.0f;
}

double rms_diff(const std::vector<float>& a, const std::vector<float>& b, size_t begin, size_t end) {
    double acc = 0.0;
    size_t n = 0;
    for (size_t i = begin; i < end; ++i) {
        const double d = static_cast<double>(a[i]) - static_cast<double>(b[i]);
        acc += d * d;
        ++n;
    }
    return n == 0 ? 0.0 : std::sqrt(acc / static_cast<double>(n));
}

double tone_db(const std::vector<float>& x, size_t begin, size_t end, double freq, double sr) {
    double re = 0.0;
    double im = 0.0;
    const size_t n = end - begin;
    for (size_t i = begin; i < end; ++i) {
        const double ph = 2.0 * 3.141592653589793 * freq * static_cast<double>(i) / sr;
        re += static_cast<double>(x[i]) * std::cos(ph);
        im += static_cast<double>(x[i]) * std::sin(ph);
    }
    const double amp = 2.0 * std::sqrt(re * re + im * im) / static_cast<double>(n);
    return 20.0 * std::log10(std::max(amp, 1e-12));
}

double snr_db(const std::vector<float>& x, size_t begin, size_t end, double freq, double sr, double amp) {
    double sig = 0.0;
    double err = 0.0;
    for (size_t i = begin; i < end; ++i) {
        const double tone = amp * std::sin(2.0 * 3.141592653589793 * freq * static_cast<double>(i) / sr);
        const double e = static_cast<double>(x[i]) - tone;
        sig += tone * tone;
        err += e * e;
    }
    return 10.0 * std::log10(sig / std::max(err, 1e-20));
}

void test_cola() {
    constexpr double kSr = 48000.0;
    constexpr size_t kN = 48000;
    std::vector<float> in(kN);
    for (size_t i = 0; i < kN; ++i) {
        const double t = static_cast<double>(i) / kSr;
        in[i] = static_cast<float>(0.2 * std::sin(2.0 * 3.141592653589793 * 440.0 * t) +
            0.1 * std::sin(2.0 * 3.141592653589793 * 3000.0 * t));
    }
    nle::audio::StftConfig cfg;
    cfg.sample_rate = 48000;
    cfg.fft_size = 1024;
    cfg.hop_size = 256;
    cfg.channels = 1;
    std::vector<float> out(kN);
    EXPECT(nle::audio::SpectralProcessor::attenuate_patches(in.data(), out.data(), kN, cfg, {}) == NLE_OK);
    const double err = rms_diff(in, out, 2048, kN - 2048);
    std::printf("COLA rms diff %g\n", err);
    EXPECT(err < 1e-4);
}

void test_wiener() {
    constexpr double kSr = 48000.0;
    constexpr size_t kLead = 24000;
    constexpr size_t kBody = 96000;
    constexpr size_t kN = kLead + kBody;
    constexpr double kAmp = 0.25;
    uint32_t rng = 1;
    std::vector<float> noise(kN);
    std::vector<float> clean(kN, 0.0f);
    for (size_t i = 0; i < kN; ++i) {
        noise[i] = white(rng);
    }
    double nsum = 0.0;
    for (float s : noise) {
        nsum += static_cast<double>(s) * static_cast<double>(s);
    }
    const float nscale = 0.08f / static_cast<float>(std::sqrt(nsum / static_cast<double>(kN)));
    for (float& s : noise) {
        s *= nscale;
    }
    for (size_t i = kLead; i < kN; ++i) {
        const double t = static_cast<double>(i) / kSr;
        clean[i] = static_cast<float>(kAmp * std::sin(2.0 * 3.141592653589793 * 1000.0 * t));
    }
    std::vector<float> in(kN);
    for (size_t i = 0; i < kN; ++i) {
        in[i] = clean[i] + noise[i];
    }
    nle::audio::StftConfig cfg;
    cfg.sample_rate = 48000;
    cfg.fft_size = 1024;
    cfg.hop_size = 256;
    cfg.channels = 1;
    nle::audio::NoisePrintProfile profile;
    EXPECT(nle::audio::SpectralProcessor::capture_noise_print(in.data(), kLead, cfg, profile) == NLE_OK);
    std::vector<float> out(kN);
    EXPECT(nle::audio::SpectralProcessor::denoise_wiener(in.data(), out.data(), kN, cfg, profile, 0.85f, -30.0f) == NLE_OK);
    const size_t a = kLead + 4096;
    const size_t b = kN - 4096;
    const double snr_in = snr_db(in, a, b, 1000.0, kSr, kAmp);
    const double snr_out = snr_db(out, a, b, 1000.0, kSr, kAmp);
    const double tone_in = tone_db(in, a, b, 1000.0, kSr);
    const double tone_out = tone_db(out, a, b, 1000.0, kSr);
    std::printf("Wiener SNR %.2f -> %.2f (gain %.2f) tone %.2f -> %.2f\n", snr_in, snr_out, snr_out - snr_in, tone_in, tone_out);
    EXPECT(snr_out - snr_in >= 10.0);
    EXPECT(std::abs(tone_out - tone_in) <= 2.0);
}

void test_patch() {
    constexpr double kSr = 48000.0;
    constexpr size_t kN = 96000;
    std::vector<float> in(kN, 0.0f);
    for (size_t i = 0; i < kN; ++i) {
        const double t = static_cast<double>(i) / kSr;
        const double voice = 0.2 * std::sin(2.0 * 3.141592653589793 * 440.0 * t);
        double hum = 0.0;
        if (t >= 0.5 && t <= 1.5) {
            hum = 0.2 * std::sin(2.0 * 3.141592653589793 * 3000.0 * t);
        }
        in[i] = static_cast<float>(voice + hum);
    }
    nle::audio::StftConfig cfg;
    cfg.sample_rate = 48000;
    cfg.fft_size = 2048;
    cfg.hop_size = 512;
    cfg.channels = 1;
    nle::audio::SpectralPatch patch;
    patch.start_sec = 0.45;
    patch.end_sec = 1.55;
    patch.low_hz = 2800.0f;
    patch.high_hz = 3200.0f;
    patch.attenuation_db = -30.0f;
    patch.feather_ratio = 0.15f;
    std::vector<float> out(kN);
    EXPECT(nle::audio::SpectralProcessor::attenuate_patches(in.data(), out.data(), kN, cfg, {patch}) == NLE_OK);
    const size_t a = static_cast<size_t>(0.6 * kSr);
    const size_t b = static_cast<size_t>(1.4 * kSr);
    const double hum_in = tone_db(in, a, b, 3000.0, kSr);
    const double hum_out = tone_db(out, a, b, 3000.0, kSr);
    const double voice_in = tone_db(in, a, b, 440.0, kSr);
    const double voice_out = tone_db(out, a, b, 440.0, kSr);
    std::printf("Patch hum %.2f -> %.2f (drop %.2f) voice %.2f -> %.2f\n", hum_in, hum_out, hum_in - hum_out, voice_in, voice_out);
    EXPECT(hum_in - hum_out >= 18.0);
    EXPECT(std::abs(voice_out - voice_in) <= 1.0);
}

void test_loudness_and_true_peak() {
    constexpr uint32_t kSr = 48000;
    constexpr size_t kN = 48000 * 4;
    const double amp = std::pow(10.0, -23.0 / 20.0) * std::sqrt(2.0);
    std::vector<float> stereo(kN * 2);
    for (size_t i = 0; i < kN; ++i) {
        const float s = static_cast<float>(amp * std::sin(2.0 * 3.141592653589793 * 1000.0 * static_cast<double>(i) / kSr));
        stereo[i * 2] = s;
        stereo[i * 2 + 1] = s;
    }
    nle::audio::EbuR128Report report;
    EXPECT(nle::audio::SpectralProcessor::measure_ebu_r128(stereo.data(), kN, kSr, 2, report) == NLE_OK);
    EXPECT(std::abs(report.integrated_lufs - (-20.0f)) <= 0.5f);
    EXPECT(report.loudness_range_lu < 1.0f);

    std::vector<float> isp(kN);
    double peak_sample = 0.0;
    for (size_t i = 0; i < kN; ++i) {
        const double s = std::sin(2.0 * 3.141592653589793 * 0.25 * static_cast<double>(i) + 0.35);
        isp[i] = static_cast<float>(s);
        peak_sample = std::max(peak_sample, std::abs(s));
    }
    for (float& s : isp) {
        s = static_cast<float>(static_cast<double>(s) / peak_sample);
    }
    nle::audio::EbuR128Report tp;
    EXPECT(nle::audio::SpectralProcessor::measure_ebu_r128(isp.data(), kN, kSr, 1, tp) == NLE_OK);
    std::printf("Intersample true peak %.3f dBTP\n", tp.true_peak_dbtp);
    EXPECT(tp.true_peak_dbtp > 0.0f);
}

} // namespace

int main() {
    test_cola();
    test_wiener();
    test_patch();
    test_loudness_and_true_peak();
    if (g_fails != 0) {
        std::fprintf(stderr, "%d spectral assertion(s) failed\n", g_fails);
        return 1;
    }
    std::printf("nle_spectral_processor_tests passed\n");
    return 0;
}
