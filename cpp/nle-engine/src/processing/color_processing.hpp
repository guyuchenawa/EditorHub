#pragma once

#include "nle_engine_c_api.h"

#include <array>
#include <cstddef>
#include <cstdint>
#include <string_view>
#include <vector>

namespace nle::processing {

struct RgbFloat {
    float r = 0.0f;
    float g = 0.0f;
    float b = 0.0f;
};

class Lut3D {
public:
    static NleStatus parse_cube(std::string_view cube_text, Lut3D& out_lut);

    uint32_t size() const noexcept { return grid_size_; }

    RgbFloat sample_trilinear(float r, float g, float b) const noexcept;

    NleStatus apply_rgba8_inplace(
        uint8_t* rgba,
        uint32_t width,
        uint32_t height,
        float intensity
    ) const noexcept;

private:
    inline const RgbFloat& at(uint32_t r, uint32_t g, uint32_t b) const noexcept {
        // Standard Adobe .cube ordering: R varies fastest, then G, then B.
        return table_[static_cast<size_t>(b) * grid_size_ * grid_size_ +
                      static_cast<size_t>(g) * grid_size_ +
                      static_cast<size_t>(r)];
    }

    uint32_t grid_size_ = 0;
    std::array<float, 3> domain_min_{0.0f, 0.0f, 0.0f};
    std::array<float, 3> domain_max_{1.0f, 1.0f, 1.0f};
    std::vector<RgbFloat> table_;
};

NleStatus nv12_to_rgba8_bt709(
    const uint8_t* y_plane,
    uint32_t y_stride,
    const uint8_t* uv_plane,
    uint32_t uv_stride,
    uint32_t width,
    uint32_t height,
    uint8_t* out_rgba,
    uint32_t out_stride
) noexcept;

NleStatus rasterize_polygon_mask(
    const NleVec2* vertices,
    size_t vertex_count,
    uint32_t width,
    uint32_t height,
    uint8_t* out_alpha_mask
);

NleStatus apply_hsl_secondary_rgba8(
    const NleHslSecondaryParams& params,
    uint8_t* rgba,
    uint32_t width,
    uint32_t height
) noexcept;

NleStatus rasterize_bezier_mask(
    const NleBezierVertex* vertices,
    size_t vertex_count,
    uint32_t width,
    uint32_t height,
    float feather_px,
    bool invert,
    uint8_t* out_alpha_mask
);

NleStatus apply_mask_rgba8(
    uint8_t* rgba,
    const uint8_t* alpha_mask,
    uint32_t width,
    uint32_t height
) noexcept;

NleStatus track_patch_rgba8(
    const uint8_t* prev_rgba,
    const uint8_t* curr_rgba,
    uint32_t width,
    uint32_t height,
    NleVec2 prev_center,
    uint32_t patch_radius_px,
    uint32_t search_radius_px,
    NleVec2& out_next_center,
    float& out_confidence
) noexcept;

NleStatus apply_color_grade_rgba8(
    const NleColorGradeParams& params,
    uint8_t* rgba,
    uint32_t width,
    uint32_t height
) noexcept;

NleStatus composite_overlay_rgba8(
    uint8_t* dst_rgba,
    uint32_t dst_width,
    uint32_t dst_height,
    const uint8_t* src_rgba,
    uint32_t src_width,
    uint32_t src_height,
    float opacity
) noexcept;

} // namespace nle::processing
