#include "nle_engine_c_api.h"

#include <cassert>
#include <cmath>
#include <iostream>
#include <vector>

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
        (void)st;
        assert(st == NLE_OK);
        assert(count >= 6);
        assert(bpm >= 110.0f && bpm <= 130.0f);
        assert(beats[0].is_downbeat == 1);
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
        assert(st == NLE_OK);
        assert(count == 1);
        assert(ranges[0].start_sec >= 1.0 && ranges[0].start_sec <= 1.12);
        assert(ranges[0].end_sec >= 1.88 && ranges[0].end_sec <= 2.0);
    }

    std::cout << "[PASS] nle_beat_detector_tests\n";
    return 0;
}
