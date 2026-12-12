#pragma once

#include "nle_engine_c_api.h"

#include <cstddef>
#include <cstdint>

namespace nle::processing {

NleStatus compute_video_scopes_rgba8(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    NleVideoScopesData& out_scopes
) noexcept;

NleStatus estimate_motion_rgba8(
    const uint8_t* prev_rgba,
    const uint8_t* curr_rgba,
    uint32_t width,
    uint32_t height,
    NleMotionVector& out_motion
) noexcept;

NleStatus stabilize_trajectory(
    const NleMotionVector* raw_motions,
    size_t frame_count,
    float smoothness,
    float max_zoom_pct,
    NleMotionVector* out_corrections,
    float& out_recommended_scale
) noexcept;

NleStatus auto_reframe_rgba8(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    float target_aspect,
    NleAutoReframeResult& out_reframe
) noexcept;

NleStatus render_title_overlay_rgba8(
    uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    const NleTitleStyleParams& style
) noexcept;

} // namespace nle::processing
