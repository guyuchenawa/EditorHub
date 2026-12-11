#include "processing/transform_compositor.hpp"

#include <algorithm>
#include <cmath>

namespace nle::processing {

namespace {

inline float clamp01(float v) noexcept {
    if (!std::isfinite(v)) return 0.0f;
    return std::clamp(v, 0.0f, 1.0f);
}

inline float sanitize(float v, float fallback) noexcept {
    return std::isfinite(v) ? v : fallback;
}

inline float blend_channel(float d, float s, uint32_t mode) noexcept {
    switch (mode) {
        case 1: // Multiply
            return d * s;
        case 2: // Screen
            return 1.0f - (1.0f - d) * (1.0f - s);
        case 3: // Overlay
            return (d < 0.5f) ? (2.0f * d * s) : (1.0f - 2.0f * (1.0f - d) * (1.0f - s));
        case 4: // SoftLight
            return (s <= 0.5f)
                ? (d - (1.0f - 2.0f * s) * d * (1.0f - d))
                : (d + (2.0f * s - 1.0f) * (std::sqrt(std::max(0.0f, d)) - d));
        case 5: // HardLight
            return (s < 0.5f) ? (2.0f * d * s) : (1.0f - 2.0f * (1.0f - d) * (1.0f - s));
        case 6: // Darken
            return std::min(d, s);
        case 7: // Lighten
            return std::max(d, s);
        case 8: // Difference
            return std::fabs(d - s);
        case 9: // Add
            return std::min(1.0f, d + s);
        default: // 0: Normal
            return s;
    }
}

} // namespace

NleStatus composite_transform_rgba8(
    const uint8_t* src_rgba,
    uint32_t src_w,
    uint32_t src_h,
    uint8_t* dst_rgba,
    uint32_t dst_w,
    uint32_t dst_h,
    const TransformCompositeParams& p) noexcept {
    if (!src_rgba || !dst_rgba || src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0) {
        return NLE_ERR_INVALID_ARG;
    }

    const float opacity = clamp01(sanitize(p.opacity, 1.0f));
    if (opacity <= 1e-5f) {
        return NLE_OK;
    }

    const float sx = sanitize(p.scale_x, 1.0f);
    const float sy = sanitize(p.scale_y, 1.0f);
    if (std::fabs(sx) < 1e-4f || std::fabs(sy) < 1e-4f) {
        return NLE_OK;
    }

    const float px = sanitize(p.pos_x, 0.0f);
    const float py = sanitize(p.pos_y, 0.0f);
    const float ax = clamp01(sanitize(p.anchor_x, 0.5f));
    const float ay = clamp01(sanitize(p.anchor_y, 0.5f));
    const float cl = clamp01(sanitize(p.crop_left, 0.0f));
    const float cr = clamp01(sanitize(p.crop_right, 0.0f));
    const float ct = clamp01(sanitize(p.crop_top, 0.0f));
    const float cb = clamp01(sanitize(p.crop_bottom, 0.0f));
    if (cl + cr >= 1.0f || ct + cb >= 1.0f) {
        return NLE_OK;
    }

    const float rad = sanitize(p.rotation_deg, 0.0f) * 3.14159265358979323846f / 180.0f;
    const float cos_r = std::cos(-rad);
    const float sin_r = std::sin(-rad);

    const float cx_dst = (ax + px * 0.5f) * static_cast<float>(dst_w);
    const float cy_dst = (ay + py * 0.5f) * static_cast<float>(dst_h);
    const float cx_src = ax * static_cast<float>(src_w);
    const float cy_src = ay * static_cast<float>(src_h);
    const float inv_sx = 1.0f / sx;
    const float inv_sy = 1.0f / sy;

    for (uint32_t dy = 0; dy < dst_h; ++dy) {
        const float y_rel = (static_cast<float>(dy) + 0.5f) - cy_dst;
        for (uint32_t dx = 0; dx < dst_w; ++dx) {
            const float x_rel = (static_cast<float>(dx) + 0.5f) - cx_dst;
            const float xr = (x_rel * cos_r - y_rel * sin_r) * inv_sx + cx_src;
            const float yr = (x_rel * sin_r + y_rel * cos_r) * inv_sy + cy_src;

            const float u = xr / static_cast<float>(src_w);
            const float v = yr / static_cast<float>(src_h);
            if (u < cl || u > (1.0f - cr) || v < ct || v > (1.0f - cb)) {
                continue;
            }

            const float fx = std::clamp(xr - 0.5f, 0.0f, static_cast<float>(src_w - 1));
            const float fy = std::clamp(yr - 0.5f, 0.0f, static_cast<float>(src_h - 1));
            const uint32_t x0 = static_cast<uint32_t>(fx);
            const uint32_t y0 = static_cast<uint32_t>(fy);
            const uint32_t x1 = std::min(x0 + 1, src_w - 1);
            const uint32_t y1 = std::min(y0 + 1, src_h - 1);
            const float tx = fx - static_cast<float>(x0);
            const float ty = fy - static_cast<float>(y0);

            const size_t i00 = (static_cast<size_t>(y0) * src_w + x0) * 4;
            const size_t i10 = (static_cast<size_t>(y0) * src_w + x1) * 4;
            const size_t i01 = (static_cast<size_t>(y1) * src_w + x0) * 4;
            const size_t i11 = (static_cast<size_t>(y1) * src_w + x1) * 4;

            float s_rgba[4];
            for (int c = 0; c < 4; ++c) {
                const float top = static_cast<float>(src_rgba[i00 + c]) * (1.0f - tx)
                    + static_cast<float>(src_rgba[i10 + c]) * tx;
                const float bot = static_cast<float>(src_rgba[i01 + c]) * (1.0f - tx)
                    + static_cast<float>(src_rgba[i11 + c]) * tx;
                s_rgba[c] = (top * (1.0f - ty) + bot * ty) / 255.0f;
            }

            const float eff_a = s_rgba[3] * opacity;
            if (eff_a <= 1e-5f) {
                continue;
            }

            const size_t di = (static_cast<size_t>(dy) * dst_w + dx) * 4;
            for (int c = 0; c < 3; ++c) {
                const float d_c = static_cast<float>(dst_rgba[di + c]) / 255.0f;
                const float blended = blend_channel(d_c, s_rgba[c], p.blend_mode);
                const float out_c = d_c * (1.0f - eff_a) + blended * eff_a;
                dst_rgba[di + c] = static_cast<uint8_t>(std::clamp(out_c * 255.0f + 0.5f, 0.0f, 255.0f));
            }
            const float d_a = static_cast<float>(dst_rgba[di + 3]) / 255.0f;
            const float out_a = std::clamp(eff_a + d_a * (1.0f - eff_a), 0.0f, 1.0f);
            dst_rgba[di + 3] = static_cast<uint8_t>(out_a * 255.0f + 0.5f);
        }
    }

    return NLE_OK;
}

} // namespace nle::processing
