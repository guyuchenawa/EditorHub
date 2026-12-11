#pragma once

#include <cstdint>
#include "nle_engine_c_api.h"

namespace nle::processing {

struct TransformCompositeParams {
    float pos_x = 0.0f;
    float pos_y = 0.0f;
    float scale_x = 1.0f;
    float scale_y = 1.0f;
    float rotation_deg = 0.0f;
    float anchor_x = 0.5f;
    float anchor_y = 0.5f;
    float crop_left = 0.0f;
    float crop_right = 0.0f;
    float crop_top = 0.0f;
    float crop_bottom = 0.0f;
    float opacity = 1.0f;
    uint32_t blend_mode = 0; // 0..=9
};

NleStatus composite_transform_rgba8(
    const uint8_t* src_rgba,
    uint32_t src_w,
    uint32_t src_h,
    uint8_t* dst_rgba,
    uint32_t dst_w,
    uint32_t dst_h,
    const TransformCompositeParams& params) noexcept;

} // namespace nle::processing
