#pragma once

#include "nle_engine_c_api.h"

#include <cstdint>

namespace nle::processing {

/// Applies a built-in FX kernel (0..=12) in-place on an RGBA8 image.
NleStatus apply_fx_rgba8(
    uint32_t fx_kind,
    const NleFxParams& params,
    uint8_t* rgba,
    uint32_t width,
    uint32_t height) noexcept;

/// Composites a transition (0..=4) between `from_rgba` and `to_rgba` into `out_rgba`
/// at normalized progress `t` in `[0.0, 1.0]`.
NleStatus apply_transition_rgba8(
    uint32_t transition_kind,
    float t,
    const uint8_t* from_rgba,
    const uint8_t* to_rgba,
    uint8_t* out_rgba,
    uint32_t width,
    uint32_t height) noexcept;

}  // namespace nle::processing
