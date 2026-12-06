#pragma once

#include "nle_engine_c_api.h"

#include <cstddef>
#include <cstdint>

namespace nle::audio {

/**
 * Measures EBU R128 / ITU-R BS.1770-4 K-weighted Loudness
 * (Momentary 400 ms, Short-Term 3 s, gated Integrated LUFS)
 * and 4x oversampled True Peak (dBTP).
 *
 * Channel weighting follows BS.1770-4 Table 1 for up to 8 interleaved channels
 * (L/R/C = 1.0, LFE excluded, surrounds = 1.41).
 */
NleStatus measure_ebu_r128_loudness(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    NleLoudnessMetrics& out_metrics
) noexcept;

} // namespace nle::audio
