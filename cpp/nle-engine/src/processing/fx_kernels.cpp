#include "processing/fx_kernels.hpp"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <limits>
#include <new>
#include <vector>

namespace nle::processing {
namespace {

inline uint8_t clamp_u8(float v) noexcept {
    return static_cast<uint8_t>(std::clamp(v, 0.0f, 255.0f));
}

void box_blur_rgba8(uint8_t* rgba, uint32_t w, uint32_t h, int radius) {
    if (radius <= 0) return;
    const int r = std::min(radius, 24);
    std::vector<uint8_t> tmp(static_cast<size_t>(w) * h * 4);
    // Horizontal pass
    for (uint32_t y = 0; y < h; ++y) {
        for (uint32_t x = 0; x < w; ++x) {
            float acc[4]{0, 0, 0, 0};
            int cnt = 0;
            for (int dx = -r; dx <= r; ++dx) {
                const int sx = std::clamp(static_cast<int>(x) + dx, 0, static_cast<int>(w) - 1);
                const size_t idx = (static_cast<size_t>(y) * w + sx) * 4;
                for (int c = 0; c < 4; ++c) acc[c] += rgba[idx + c];
                ++cnt;
            }
            const size_t dst = (static_cast<size_t>(y) * w + x) * 4;
            for (int c = 0; c < 4; ++c) tmp[dst + c] = clamp_u8(acc[c] / static_cast<float>(cnt));
        }
    }
    // Vertical pass
    for (uint32_t y = 0; y < h; ++y) {
        for (uint32_t x = 0; x < w; ++x) {
            float acc[4]{0, 0, 0, 0};
            int cnt = 0;
            for (int dy = -r; dy <= r; ++dy) {
                const int sy = std::clamp(static_cast<int>(y) + dy, 0, static_cast<int>(h) - 1);
                const size_t idx = (static_cast<size_t>(sy) * w + x) * 4;
                for (int c = 0; c < 4; ++c) acc[c] += tmp[idx + c];
                ++cnt;
            }
            const size_t dst = (static_cast<size_t>(y) * w + x) * 4;
            for (int c = 0; c < 4; ++c) rgba[dst + c] = clamp_u8(acc[c] / static_cast<float>(cnt));
        }
    }
}

}  // namespace

NleStatus apply_fx_rgba8(
    uint32_t fx_kind,
    const NleFxParams& params,
    uint8_t* rgba,
    uint32_t width,
    uint32_t height) noexcept {
    if (!rgba || width == 0 || height == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    if (static_cast<size_t>(width) > (std::numeric_limits<size_t>::max() / 4u) / static_cast<size_t>(height)) {
        return NLE_ERR_INVALID_ARG;
    }
    try {

    const size_t total_px = static_cast<size_t>(width) * height;

    switch (fx_kind) {
        case 0: {  // GaussianBlur
            box_blur_rgba8(rgba, width, height, static_cast<int>(std::round(params.p0)));
            break;
        }
        case 1: {  // DirectionalBlur
            const float rad = params.p0 * 0.0174532925f;
            const int dist = std::clamp(static_cast<int>(std::round(params.p1)), 1, 24);
            const float dx = std::cos(rad);
            const float dy = std::sin(rad);
            std::vector<uint8_t> src(rgba, rgba + total_px * 4);
            for (uint32_t y = 0; y < height; ++y) {
                for (uint32_t x = 0; x < width; ++x) {
                    float acc[4]{0, 0, 0, 0};
                    for (int s = -dist; s <= dist; ++s) {
                        const int sx = std::clamp(static_cast<int>(std::round(x + dx * s)), 0, static_cast<int>(width) - 1);
                        const int sy = std::clamp(static_cast<int>(std::round(y + dy * s)), 0, static_cast<int>(height) - 1);
                        const size_t idx = (static_cast<size_t>(sy) * width + sx) * 4;
                        for (int c = 0; c < 4; ++c) acc[c] += src[idx + c];
                    }
                    const float inv = 1.0f / static_cast<float>(dist * 2 + 1);
                    const size_t dst = (static_cast<size_t>(y) * width + x) * 4;
                    for (int c = 0; c < 4; ++c) rgba[dst + c] = clamp_u8(acc[c] * inv);
                }
            }
            break;
        }
        case 2: {  // UsmSharpen
            std::vector<uint8_t> blurred(rgba, rgba + total_px * 4);
            box_blur_rgba8(blurred.data(), width, height, std::max(1, static_cast<int>(std::round(params.p1))));
            const float amt = std::clamp(params.p0, 0.0f, 4.0f);
            for (size_t i = 0; i < total_px * 4; i += 4) {
                for (int c = 0; c < 3; ++c) {
                    const float orig = rgba[i + c];
                    const float diff = orig - blurred[i + c];
                    rgba[i + c] = clamp_u8(orig + diff * amt);
                }
            }
            break;
        }
        case 3: {  // Vignette
            const float amt = std::clamp(params.p0, 0.0f, 1.0f);
            const float feather = std::clamp(params.p1, 0.05f, 1.0f);
            const float cx = (width - 1) * 0.5f;
            const float cy = (height - 1) * 0.5f;
            for (uint32_t y = 0; y < height; ++y) {
                for (uint32_t x = 0; x < width; ++x) {
                    const float nx = (x - cx) / std::max(1.0f, cx);
                    const float ny = (y - cy) / std::max(1.0f, cy);
                    const float d = std::sqrt(nx * nx + ny * ny);
                    const float falloff = std::clamp((d - (1.0f - feather)) / feather, 0.0f, 1.0f);
                    const float gain = 1.0f - amt * falloff * falloff;
                    const size_t idx = (static_cast<size_t>(y) * width + x) * 4;
                    for (int c = 0; c < 3; ++c) rgba[idx + c] = clamp_u8(rgba[idx + c] * gain);
                }
            }
            break;
        }
        case 4: {  // GlowBloom
            const float thresh = std::clamp(params.p0, 0.0f, 1.0f) * 255.0f;
            const float intensity = std::clamp(params.p1, 0.0f, 2.0f);
            std::vector<uint8_t> hi(total_px * 4, 0);
            for (size_t i = 0; i < total_px * 4; i += 4) {
                const float luma = 0.299f * rgba[i] + 0.587f * rgba[i + 1] + 0.114f * rgba[i + 2];
                if (luma > thresh) {
                    for (int c = 0; c < 3; ++c) hi[i + c] = rgba[i + c];
                }
                hi[i + 3] = 255;
            }
            box_blur_rgba8(hi.data(), width, height, std::max(1, static_cast<int>(std::round(params.p2))));
            for (size_t i = 0; i < total_px * 4; i += 4) {
                for (int c = 0; c < 3; ++c) {
                    rgba[i + c] = clamp_u8(rgba[i + c] + hi[i + c] * intensity);
                }
            }
            break;
        }
        case 5: {  // ChromaticAberration
            const int shift = std::clamp(static_cast<int>(std::round(params.p0)), 1, 32);
            std::vector<uint8_t> src(rgba, rgba + total_px * 4);
            for (uint32_t y = 0; y < height; ++y) {
                for (uint32_t x = 0; x < width; ++x) {
                    const int xr = std::clamp(static_cast<int>(x) + shift, 0, static_cast<int>(width) - 1);
                    const int xb = std::clamp(static_cast<int>(x) - shift, 0, static_cast<int>(width) - 1);
                    const size_t dst = (static_cast<size_t>(y) * width + x) * 4;
                    rgba[dst] = src[(static_cast<size_t>(y) * width + xr) * 4];
                    rgba[dst + 2] = src[(static_cast<size_t>(y) * width + xb) * 4 + 2];
                }
            }
            break;
        }
        case 6: {  // FilmGrain
            const float amt = std::clamp(params.p0, 0.0f, 1.0f) * 64.0f;
            uint32_t seed = 0x12345678u;
            for (size_t i = 0; i < total_px * 4; i += 4) {
                seed = seed * 1664525u + 1013904223u;
                const float n = ((static_cast<float>(seed & 0xFFFFu) / 65535.0f) - 0.5f) * 2.0f * amt;
                for (int c = 0; c < 3; ++c) rgba[i + c] = clamp_u8(rgba[i + c] + n);
            }
            break;
        }
        case 7: {  // Mosaic
            const int blk = std::clamp(static_cast<int>(std::round(params.p0)), 2, 64);
            for (uint32_t by = 0; by < height; by += blk) {
                for (uint32_t bx = 0; bx < width; bx += blk) {
                    const size_t rep = (static_cast<size_t>(by) * width + bx) * 4;
                    const uint8_t r = rgba[rep], g = rgba[rep + 1], b = rgba[rep + 2], a = rgba[rep + 3];
                    for (uint32_t y = by; y < std::min(height, by + blk); ++y) {
                        for (uint32_t x = bx; x < std::min(width, bx + blk); ++x) {
                            const size_t dst = (static_cast<size_t>(y) * width + x) * 4;
                            rgba[dst] = r; rgba[dst + 1] = g; rgba[dst + 2] = b; rgba[dst + 3] = a;
                        }
                    }
                }
            }
            break;
        }
        case 8: {  // ChromaKey
            const float tol = std::clamp(params.p0, 0.01f, 1.0f) * 255.0f;
            const float soft = std::max(1.0f, std::clamp(params.p1, 0.0f, 1.0f) * 255.0f);
            for (size_t i = 0; i < total_px * 4; i += 4) {
                const float dr = static_cast<float>(rgba[i]) - params.color_r;
                const float dg = static_cast<float>(rgba[i + 1]) - params.color_g;
                const float db = static_cast<float>(rgba[i + 2]) - params.color_b;
                const float dist = std::sqrt(dr * dr + dg * dg + db * db);
                if (dist < tol) {
                    rgba[i + 3] = 0;
                } else if (dist < tol + soft) {
                    const float a = (dist - tol) / soft;
                    rgba[i + 3] = clamp_u8(rgba[i + 3] * a);
                }
            }
            break;
        }
        case 9: {  // LumaKey
            const float thresh = std::clamp(params.p0, 0.0f, 1.0f) * 255.0f;
            for (size_t i = 0; i < total_px * 4; i += 4) {
                const float luma = 0.299f * rgba[i] + 0.587f * rgba[i + 1] + 0.114f * rgba[i + 2];
                if (luma < thresh) rgba[i + 3] = 0;
            }
            break;
        }
        case 10: {  // ShapeMask
            const float rx = std::max(0.05f, params.p0);
            const float ry = std::max(0.05f, params.p1);
            const float cx = (width - 1) * 0.5f;
            const float cy = (height - 1) * 0.5f;
            for (uint32_t y = 0; y < height; ++y) {
                for (uint32_t x = 0; x < width; ++x) {
                    const float nx = (x - cx) / std::max(1.0f, width * rx);
                    const float ny = (y - cy) / std::max(1.0f, height * ry);
                    const bool inside = (nx * nx + ny * ny) <= 1.0f;
                    const bool keep = params.invert_mask ? !inside : inside;
                    if (!keep) rgba[(static_cast<size_t>(y) * width + x) * 4 + 3] = 0;
                }
            }
            break;
        }
        case 11: {  // Mirror
            const bool mh = params.p0 >= 0.5f;
            const bool mv = params.p1 >= 0.5f;
            std::vector<uint8_t> src(rgba, rgba + total_px * 4);
            for (uint32_t y = 0; y < height; ++y) {
                const uint32_t sy = mv ? (height - 1 - y) : y;
                for (uint32_t x = 0; x < width; ++x) {
                    const uint32_t sx = mh ? (width - 1 - x) : x;
                    const size_t dst = (static_cast<size_t>(y) * width + x) * 4;
                    const size_t sidx = (static_cast<size_t>(sy) * width + sx) * 4;
                    std::memcpy(&rgba[dst], &src[sidx], 4);
                }
            }
            break;
        }
        case 12: {  // DropShadow (subtle dark offset behind transparent pixels)
            const int ox = static_cast<int>(std::round(params.p0));
            const int oy = static_cast<int>(std::round(params.p1));
            const float op = std::clamp(params.p2, 0.0f, 1.0f);
            std::vector<uint8_t> src(rgba, rgba + total_px * 4);
            for (uint32_t y = 0; y < height; ++y) {
                for (uint32_t x = 0; x < width; ++x) {
                    const size_t dst = (static_cast<size_t>(y) * width + x) * 4;
                    if (src[dst + 3] < 128) {
                        const int sx = static_cast<int>(x) - ox;
                        const int sy = static_cast<int>(y) - oy;
                        if (sx >= 0 && sx < static_cast<int>(width) && sy >= 0 && sy < static_cast<int>(height)) {
                            const uint8_t sa = src[(static_cast<size_t>(sy) * width + sx) * 4 + 3];
                            if (sa > 0) {
                                rgba[dst] = 0; rgba[dst + 1] = 0; rgba[dst + 2] = 0;
                                rgba[dst + 3] = clamp_u8(sa * op);
                            }
                        }
                    }
                }
            }
            break;
        }
        default:
            return NLE_ERR_INVALID_ARG;
    }
    return NLE_OK;
    } catch (const std::bad_alloc&) {
        return NLE_ERR_INTERNAL;
    }
}

NleStatus apply_transition_rgba8(
    uint32_t transition_kind,
    float t,
    const uint8_t* from_rgba,
    const uint8_t* to_rgba,
    uint8_t* out_rgba,
    uint32_t width,
    uint32_t height) noexcept {
    if (!from_rgba || !to_rgba || !out_rgba || width == 0 || height == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    if (static_cast<size_t>(width) > (std::numeric_limits<size_t>::max() / 4u) / static_cast<size_t>(height)) {
        return NLE_ERR_INVALID_ARG;
    }
    const float u = std::clamp(t, 0.0f, 1.0f);
    const size_t total_px = static_cast<size_t>(width) * height;

    switch (transition_kind) {
        case 0: {  // CrossDissolve
            for (size_t i = 0; i < total_px * 4; ++i) {
                out_rgba[i] = clamp_u8(from_rgba[i] * (1.0f - u) + to_rgba[i] * u);
            }
            break;
        }
        case 1: {  // DipToBlack
            const float g = u < 0.5f ? (1.0f - u * 2.0f) : ((u - 0.5f) * 2.0f);
            const uint8_t* src = u < 0.5f ? from_rgba : to_rgba;
            for (size_t i = 0; i < total_px * 4; i += 4) {
                for (int c = 0; c < 3; ++c) out_rgba[i + c] = clamp_u8(src[i + c] * g);
                out_rgba[i + 3] = src[i + 3];
            }
            break;
        }
        case 2: {  // DipToWhite
            const float g = u < 0.5f ? (u * 2.0f) : ((1.0f - u) * 2.0f);
            const uint8_t* src = u < 0.5f ? from_rgba : to_rgba;
            for (size_t i = 0; i < total_px * 4; i += 4) {
                for (int c = 0; c < 3; ++c) out_rgba[i + c] = clamp_u8(src[i + c] * (1.0f - g) + 255.0f * g);
                out_rgba[i + 3] = src[i + 3];
            }
            break;
        }
        case 3: {  // Wipe (left-to-right)
            const uint32_t split_x = static_cast<uint32_t>(std::round(u * width));
            for (uint32_t y = 0; y < height; ++y) {
                for (uint32_t x = 0; x < width; ++x) {
                    const size_t idx = (static_cast<size_t>(y) * width + x) * 4;
                    const uint8_t* src = (x < split_x) ? to_rgba : from_rgba;
                    std::memcpy(&out_rgba[idx], &src[idx], 4);
                }
            }
            break;
        }
        case 4: {  // PushSlide
            const uint32_t offset = static_cast<uint32_t>(std::round(u * width));
            for (uint32_t y = 0; y < height; ++y) {
                for (uint32_t x = 0; x < width; ++x) {
                    const size_t dst = (static_cast<size_t>(y) * width + x) * 4;
                    if (x + offset < width) {
                        const size_t sidx = (static_cast<size_t>(y) * width + (x + offset)) * 4;
                        std::memcpy(&out_rgba[dst], &from_rgba[sidx], 4);
                    } else {
                        const uint32_t sx = (x + offset) - width;
                        const size_t sidx = (static_cast<size_t>(y) * width + sx) * 4;
                        std::memcpy(&out_rgba[dst], &to_rgba[sidx], 4);
                    }
                }
            }
            break;
        }
        default:
            return NLE_ERR_INVALID_ARG;
    }
    return NLE_OK;
}

}  // namespace nle::processing
