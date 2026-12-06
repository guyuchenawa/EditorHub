#pragma once

#include "nle_engine_c_api.h"

#include <cstddef>
#include <cstdint>
#include <vector>

namespace nle::audio {

/** Full ITU-R BS.1770-4 / EBU R128 report including LRA. */
struct EbuR128Report {
    float momentary_lufs = -70.0f;   // latest 400 ms
    float short_term_lufs = -70.0f;  // latest 3.0 s
    float integrated_lufs = -70.0f;  // absolute (−70) + relative (−10 LU) gated
    float loudness_range_lu = 0.0f;  // 10th–95th percentile of gated short-term blocks
    float true_peak_dbtp = -120.0f;  // 4× windowed-sinc oversampled true peak
};

/**
 * Measures Momentary / Short-Term / Integrated LUFS, LRA, and True Peak.
 * Strictly noexcept across the public boundary (exceptions → NLE_ERR_INTERNAL).
 */
NleStatus measure_ebu_r128(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    EbuR128Report& out_report
) noexcept;

/** Convenience fill of the C ABI metrics struct (no LRA field). */
NleStatus measure_ebu_r128_metrics(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    NleLoudnessMetrics& out_metrics
) noexcept;

} // namespace nle::audio
