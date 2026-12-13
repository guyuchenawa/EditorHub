#include "nle_engine_c_api.h"

#include <cassert>
#include <cmath>
#include <cstdint>
#include <iostream>
#include <limits>
#include <vector>

#define NLE_BD_REQUIRE(cond)                                                     \
    do {                                                                         \
        assert(cond);                                                            \
        if (!(cond)) {                                                           \
            std::cerr << "[FAIL] Line " << __LINE__ << ": " #cond << '\n';       \
            return 1;                                                            \
        }                                                                        \
    } while (0)

int main() {
    constexpr uint32_t kSr = 48000;
    constexpr uint32_t kCh = 2;

    // 1. Synthetic 120 BPM kick pulse train (4.0 seconds -> 8 beats at 0.5s intervals)
    {
        const size_t frames = kSr * 4;
        std::vector<float> pcm(frames * kCh, 0.0f);
        for (int b = 0; b < 8; ++b) {
            const size_t start = static_cast<size_t>(b * 0.5 * kSr);
            const size_t len = static_cast<size_t>(0.08 * kSr);
            for (size_t i = 0; i < len && (start + i) < frames; ++i) {
                const double t = static_cast<double>(i) / kSr;
                const float env = static_cast<float>(std::exp(-t * 35.0));
                const float val = env * static_cast<float>(std::sin(2.0 * 3.14159265 * 80.0 * t));
                pcm[(start + i) * 2] = val;
                pcm[(start + i) * 2 + 1] = val;
            }
        }

        NleBeatMarker beats[32]{};
        size_t count = 0;
        float bpm = 0.0f;
        const NleStatus st = nle_audio_detect_beats(pcm.data(), frames, kCh, kSr, beats, 32, &count, &bpm);
        NLE_BD_REQUIRE(st == NLE_OK);
        NLE_BD_REQUIRE(count >= 6);
        NLE_BD_REQUIRE(bpm >= 110.0f && bpm <= 130.0f);
        NLE_BD_REQUIRE(beats[0].is_downbeat == 1);
    }

    // 2. Synthetic speech/tone + 1.0s silence + tone (3.0 seconds total)
    {
        const size_t frames = kSr * 3;
        std::vector<float> pcm(frames * kCh, 0.0f);
        for (size_t i = 0; i < frames; ++i) {
            const double t = static_cast<double>(i) / kSr;
            if (t < 1.0 || t >= 2.0) {
                const float val = 0.5f * static_cast<float>(std::sin(2.0 * 3.14159265 * 440.0 * t));
                pcm[i * 2] = val;
                pcm[i * 2 + 1] = val;
            }
        }

        NleSilenceRange ranges[16]{};
        size_t count = 0;
        const NleStatus st = nle_audio_detect_silences(
            pcm.data(), frames, kCh, kSr, -42.0f, 350.0f, 60.0f, ranges, 16, &count);
        (void)st;
        NLE_BD_REQUIRE(st == NLE_OK);
        NLE_BD_REQUIRE(count == 1);
        NLE_BD_REQUIRE(ranges[0].start_sec >= 1.0 && ranges[0].start_sec <= 1.12);
        NLE_BD_REQUIRE(ranges[0].end_sec >= 1.88 && ranges[0].end_sec <= 2.0);
    }

    // 3. Overflow guards for frame_count * channels
    {
        std::vector<float> pcm(4, 0.0f);
        const size_t overflow_frames = SIZE_MAX / 2u + 1u;

        NleBeatMarker beats[32]{};
        size_t beat_count = 99;
        float bpm = 0.0f;
        const NleStatus st_beats = nle_audio_detect_beats(
            pcm.data(), overflow_frames, 2, kSr, beats, 32, &beat_count, &bpm);
        NLE_BD_REQUIRE(st_beats == NLE_OK);
        NLE_BD_REQUIRE(beat_count == 0);
        NLE_BD_REQUIRE(std::isfinite(bpm));

        NleSilenceRange ranges[16]{};
        size_t silence_count = 99;
        const NleStatus st_sil = nle_audio_detect_silences(
            pcm.data(), overflow_frames, 2, kSr, -42.0f, 350.0f, 60.0f, ranges, 16, &silence_count);
        NLE_BD_REQUIRE(st_sil == NLE_OK);
        NLE_BD_REQUIRE(silence_count == 0);
    }

    // 4. Non-finite (NaN / Inf) PCM input safety
    {
        const size_t frames = kSr * 2;
        std::vector<float> pcm(frames * kCh, 0.0f);
        const float qnan = std::numeric_limits<float>::quiet_NaN();
        const float pinf = std::numeric_limits<float>::infinity();
        const float ninf = -std::numeric_limits<float>::infinity();
        for (size_t i = 0; i < frames; ++i) {
            if (i % 3 == 0) {
                pcm[i * 2] = qnan;
                pcm[i * 2 + 1] = pinf;
            } else if (i % 3 == 1) {
                pcm[i * 2] = ninf;
                pcm[i * 2 + 1] = qnan;
            } else {
                pcm[i * 2] = pinf;
                pcm[i * 2 + 1] = ninf;
            }
        }

        NleBeatMarker beats[32]{};
        size_t beat_count = 99;
        float bpm = 0.0f;
        const NleStatus st_beats = nle_audio_detect_beats(
            pcm.data(), frames, kCh, kSr, beats, 32, &beat_count, &bpm);
        NLE_BD_REQUIRE(st_beats == NLE_OK);
        NLE_BD_REQUIRE(std::isfinite(bpm));
        NLE_BD_REQUIRE(beat_count <= 32);

        NleSilenceRange ranges[16]{};
        size_t silence_count = 0;
        const NleStatus st_sil = nle_audio_detect_silences(
            pcm.data(), frames, kCh, kSr, -42.0f, 350.0f, 60.0f, ranges, 16, &silence_count);
        NLE_BD_REQUIRE(st_sil == NLE_OK);
        NLE_BD_REQUIRE(silence_count >= 1);
        for (size_t i = 0; i < silence_count && i < 16; ++i) {
            NLE_BD_REQUIRE(std::isfinite(ranges[i].start_sec));
            NLE_BD_REQUIRE(std::isfinite(ranges[i].end_sec));
            NLE_BD_REQUIRE(ranges[i].end_sec > ranges[i].start_sec);
        }
    }

    std::cout << "[PASS] nle_beat_detector_tests\n";
    return 0;
}
