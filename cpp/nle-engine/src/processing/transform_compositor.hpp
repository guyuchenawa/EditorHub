#pragma once

#include <cstdint>

namespace nle::processing {

/// CURSOR_05 blend indices. This order is the compositor contract (0..=9).
/// It is not the Rust `BlendMode` discriminant order (`Add` is 9 here).
enum class BlendMode : uint8_t {
    Normal = 0,
    Multiply = 1,
    Screen = 2,
    Overlay = 3,
    SoftLight = 4,
    HardLight = 5,
    Darken = 6,
    Lighten = 7,
    Difference = 8,
    Add = 9,
};

/// 2D affine placement of a source frame onto a same-sized destination frame.
/// Anchor is normalized across the pixel lattice `[0, width - 1]` / `[0, height - 1]`.
/// Crop edges are normalized fractions removed from each side. `pos_*` is in pixels.
struct AffineFrameTransform {
    float pos_x = 0.0f;
    float pos_y = 0.0f;
    float scale_x = 1.0f;
    float scale_y = 1.0f;
    float rotation_deg = 0.0f;
    float anchor_x = 0.5f;
    float anchor_y = 0.5f;
    float crop_l = 0.0f;
    float crop_r = 0.0f;
    float crop_t = 0.0f;
    float crop_b = 0.0f;
    float opacity = 1.0f;
    uint8_t blend_mode = static_cast<uint8_t>(BlendMode::Normal);
};

enum class CompositeStatus : int32_t {
    Ok = 0,
    InvalidArgument = 1,
};

/// Bilinear-samples `src_rgba` through `xform` and composites it over `dst_rgba`.
/// Both buffers are tightly packed RGBA8 of `width` by `height`. They must not alias.
/// Returns `InvalidArgument` for null, aliasing, zero size, size overflow, NaN,
/// a zero scale axis, or `blend_mode > 9`. Does not throw and does not allocate.
CompositeStatus composite_src_over_dst(
    const AffineFrameTransform& xform,
    const uint8_t* src_rgba,
    uint8_t* dst_rgba,
    uint32_t width,
    uint32_t height) noexcept;

}  // namespace nle::processing
