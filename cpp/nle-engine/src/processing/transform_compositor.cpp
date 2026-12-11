#include "processing/transform_compositor.hpp"

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <limits>

namespace nle::processing {
namespace {

struct Rgba {
    float r;
    float g;
    float b;
    float a;
};

bool transform_is_finite(const AffineFrameTransform& t) noexcept {
    return std::isfinite(t.pos_x) && std::isfinite(t.pos_y) && std::isfinite(t.scale_x) &&
           std::isfinite(t.scale_y) && std::isfinite(t.rotation_deg) && std::isfinite(t.anchor_x) &&
           std::isfinite(t.anchor_y) && std::isfinite(t.crop_l) && std::isfinite(t.crop_r) &&
           std::isfinite(t.crop_t) && std::isfinite(t.crop_b) && std::isfinite(t.opacity);
}

void sin_cos_deg(float deg, float& sin_out, float& cos_out) noexcept {
    float wrapped = std::fmod(deg, 360.0f);
    if (wrapped < 0.0f) {
        wrapped += 360.0f;
    }
    if (wrapped < 1.0e-3f || wrapped > 359.999f) {
        sin_out = 0.0f;
        cos_out = 1.0f;
        return;
    }
    if (std::fabs(wrapped - 90.0f) < 1.0e-3f) {
        sin_out = 1.0f;
        cos_out = 0.0f;
        return;
    }
    if (std::fabs(wrapped - 180.0f) < 1.0e-3f) {
        sin_out = 0.0f;
        cos_out = -1.0f;
        return;
    }
    if (std::fabs(wrapped - 270.0f) < 1.0e-3f) {
        sin_out = -1.0f;
        cos_out = 0.0f;
        return;
    }
    const float rad = wrapped * 0.017453292519943295f;
    sin_out = std::sin(rad);
    cos_out = std::cos(rad);
}

float channel_at(const uint8_t* px, int channel) noexcept {
    return static_cast<float>(px[channel]) / 255.0f;
}

float lerp(float a, float b, float t) noexcept {
    return a + (b - a) * t;
}

bool sample_bilinear(
    const uint8_t* src,
    uint32_t width,
    uint32_t height,
    float sx,
    float sy,
    const AffineFrameTransform& xform,
    Rgba& out) noexcept {
    const float left = std::clamp(xform.crop_l, 0.0f, 1.0f) * static_cast<float>(width);
    const float right = (1.0f - std::clamp(xform.crop_r, 0.0f, 1.0f)) * static_cast<float>(width);
    const float top = std::clamp(xform.crop_t, 0.0f, 1.0f) * static_cast<float>(height);
    const float bottom = (1.0f - std::clamp(xform.crop_b, 0.0f, 1.0f)) * static_cast<float>(height);
    if (!(right > left) || !(bottom > top)) {
        return false;
    }
    if (!(sx >= left && sx < right && sy >= top && sy < bottom)) {
        return false;
    }
    const float max_x = static_cast<float>(width - 1);
    const float max_y = static_cast<float>(height - 1);
    if (!(sx >= 0.0f && sy >= 0.0f && sx <= max_x && sy <= max_y)) {
        return false;
    }

    const int x0 = static_cast<int>(std::floor(sx));
    const int y0 = static_cast<int>(std::floor(sy));
    const int x1 = std::min(x0 + 1, static_cast<int>(width) - 1);
    const int y1 = std::min(y0 + 1, static_cast<int>(height) - 1);
    const float tx = sx - static_cast<float>(x0);
    const float ty = sy - static_cast<float>(y0);

    const uint8_t* p00 = src + (static_cast<std::size_t>(y0) * width + static_cast<std::size_t>(x0)) * 4;
    const uint8_t* p10 = src + (static_cast<std::size_t>(y0) * width + static_cast<std::size_t>(x1)) * 4;
    const uint8_t* p01 = src + (static_cast<std::size_t>(y1) * width + static_cast<std::size_t>(x0)) * 4;
    const uint8_t* p11 = src + (static_cast<std::size_t>(y1) * width + static_cast<std::size_t>(x1)) * 4;

    float channels[4];
    for (int c = 0; c < 4; ++c) {
        const float top_row = lerp(channel_at(p00, c), channel_at(p10, c), tx);
        const float bot_row = lerp(channel_at(p01, c), channel_at(p11, c), tx);
        channels[c] = lerp(top_row, bot_row, ty);
    }
    out.r = channels[0];
    out.g = channels[1];
    out.b = channels[2];
    out.a = channels[3];
    return true;
}

float hard_light(float cs, float cd) noexcept {
    if (cs <= 0.5f) {
        return 2.0f * cs * cd;
    }
    return 1.0f - 2.0f * (1.0f - cs) * (1.0f - cd);
}

float soft_light(float cs, float cd) noexcept {
    if (cs <= 0.5f) {
        return cd - (1.0f - 2.0f * cs) * cd * (1.0f - cd);
    }
    const float d = (cd <= 0.25f) ? ((16.0f * cd - 12.0f) * cd + 4.0f) * cd : std::sqrt(cd);
    return cd + (2.0f * cs - 1.0f) * (d - cd);
}

float blend_channel(uint8_t mode, float cs, float cd) noexcept {
    switch (mode) {
        case 0:
            return cs;
        case 1:
            return cs * cd;
        case 2:
            return 1.0f - (1.0f - cs) * (1.0f - cd);
        case 3:
            return hard_light(cd, cs);
        case 4:
            return soft_light(cs, cd);
        case 5:
            return hard_light(cs, cd);
        case 6:
            return std::min(cs, cd);
        case 7:
            return std::max(cs, cd);
        case 8:
            return std::fabs(cs - cd);
        case 9:
            return std::min(1.0f, cs + cd);
        default:
            return cs;
    }
}

uint8_t quantize(float v) noexcept {
    const float clamped = std::clamp(v, 0.0f, 1.0f);
    const long rounded = std::lround(static_cast<double>(clamped) * 255.0);
    return static_cast<uint8_t>(rounded);
}

}  // namespace

CompositeStatus composite_src_over_dst(
    const AffineFrameTransform& xform,
    const uint8_t* src_rgba,
    uint8_t* dst_rgba,
    uint32_t width,
    uint32_t height) noexcept {
    if (src_rgba == nullptr || dst_rgba == nullptr || src_rgba == dst_rgba) {
        return CompositeStatus::InvalidArgument;
    }
    if (width == 0 || height == 0) {
        return CompositeStatus::InvalidArgument;
    }
    if (static_cast<std::size_t>(width) > (std::numeric_limits<std::size_t>::max() / 4) / height) {
        return CompositeStatus::InvalidArgument;
    }
    if (xform.blend_mode > static_cast<uint8_t>(BlendMode::Add)) {
        return CompositeStatus::InvalidArgument;
    }
    if (!transform_is_finite(xform)) {
        return CompositeStatus::InvalidArgument;
    }
    if (std::fabs(xform.scale_x) < 1.0e-6f || std::fabs(xform.scale_y) < 1.0e-6f) {
        return CompositeStatus::InvalidArgument;
    }

    float sin_r = 0.0f;
    float cos_r = 1.0f;
    sin_cos_deg(xform.rotation_deg, sin_r, cos_r);
    const float opacity = std::clamp(xform.opacity, 0.0f, 1.0f);
    const float ax = xform.anchor_x * static_cast<float>(width - 1);
    const float ay = xform.anchor_y * static_cast<float>(height - 1);
    const float inv_sx = 1.0f / xform.scale_x;
    const float inv_sy = 1.0f / xform.scale_y;

    for (uint32_t y = 0; y < height; ++y) {
        for (uint32_t x = 0; x < width; ++x) {
            const float dx = static_cast<float>(x) - ax - xform.pos_x;
            const float dy = static_cast<float>(y) - ay - xform.pos_y;
            const float rx = dx * cos_r + dy * sin_r;
            const float ry = -dx * sin_r + dy * cos_r;
            const float sx = rx * inv_sx + ax;
            const float sy = ry * inv_sy + ay;

            Rgba src{};
            if (!sample_bilinear(src_rgba, width, height, sx, sy, xform, src)) {
                continue;
            }
            const float sa = src.a * opacity;
            if (sa <= 0.0f) {
                continue;
            }

            uint8_t* dst = dst_rgba + (static_cast<std::size_t>(y) * width + x) * 4;
            const float da = static_cast<float>(dst[3]) / 255.0f;
            const float out_a = sa + da * (1.0f - sa);
            if (out_a <= 1.0e-8f) {
                dst[0] = 0;
                dst[1] = 0;
                dst[2] = 0;
                dst[3] = 0;
                continue;
            }
            const float cd[3] = {
                static_cast<float>(dst[0]) / 255.0f,
                static_cast<float>(dst[1]) / 255.0f,
                static_cast<float>(dst[2]) / 255.0f,
            };
            const float cs[3] = {src.r, src.g, src.b};
            for (int c = 0; c < 3; ++c) {
                const float blended = blend_channel(xform.blend_mode, cs[c], cd[c]);
                const float out = (blended * sa + cd[c] * da * (1.0f - sa)) / out_a;
                dst[c] = quantize(out);
            }
            dst[3] = quantize(out_a);
        }
    }
    return CompositeStatus::Ok;
}

}  // namespace nle::processing
