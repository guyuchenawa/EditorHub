#pragma once

#include "nle_engine_c_api.h"

#include <cstdint>

namespace nle::processing {

bool has_onnxruntime() noexcept;

/**
 * Computes an 8-bit foreground alpha matte from an RGBA8 frame.
 * Delegates to ONNX Runtime when compiled with NLE_HAS_ONNXRUNTIME and `model_path_utf8`
 * points to a valid `.onnx` matting model; otherwise executes a fast edge-aware
 * chroma/background-distance smart matte kernel.
 */
NleStatus compute_smart_matte_rgba8(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    const char* model_path_utf8,
    const NleSmartMatteParams& params,
    uint8_t* out_alpha_mask
);

} // namespace nle::processing
