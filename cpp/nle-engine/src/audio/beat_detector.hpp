#pragma once

#include <cstdint>
#include <vector>

namespace nle::audio {

struct BeatMarker {
    double time_sec = 0.0;
    float strength = 0.0f;
    bool is_downbeat = false;
};

struct SilenceRange {
    double start_sec = 0.0;
    double end_sec = 0.0;
};

struct BeatDetectResult {
    float estimated_bpm = 120.0f;
    std::vector<BeatMarker> beats;
};

/// Detects musical onsets/beats using Hann-windowed STFT spectral flux
/// (weighted 2.5x on 40-160 Hz kick band and 1.5x on 2-8 kHz snare/hat band).
BeatDetectResult detect_beats_pcm(
    const float* interleaved_pcm,
    std::size_t frame_count,
    uint32_t channels,
    uint32_t sample_rate_hz);

/// Detects silence/breath intervals below `threshold_db` lasting at least `min_silence_ms`,
/// shrinking each region inward by `padding_ms` on both sides.
std::vector<SilenceRange> detect_silences_pcm(
    const float* interleaved_pcm,
    std::size_t frame_count,
    uint32_t channels,
    uint32_t sample_rate_hz,
    float threshold_db,
    float min_silence_ms,
    float padding_ms);

}  // namespace nle::audio
