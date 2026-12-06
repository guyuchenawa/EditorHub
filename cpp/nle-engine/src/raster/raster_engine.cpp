#include "raster/raster_engine.hpp"

#include "interop/psd_codec.hpp"
#include "processing/image_encode.hpp"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <fstream>
#include <sstream>

#ifdef NLE_HAS_STB_IMAGE
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wunused-function"
#pragma GCC diagnostic ignored "-Wsign-compare"
#pragma GCC diagnostic ignored "-Wmissing-field-initializers"
#endif
#define STB_IMAGE_IMPLEMENTATION
#define STBI_NO_FAILURE_STRINGS
#include "stb_image.h"
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic pop
#endif
#endif

namespace nle::raster {

namespace {

inline void copy_cstr(char* dst, size_t cap, const std::string& src) noexcept {
    if (!dst || cap == 0) return;
    const size_t n = std::min(src.size(), cap - 1);
    std::memcpy(dst, src.data(), n);
    dst[n] = '\0';
}

inline float blend_channel(float dst, float src, NleRasterBlendMode mode) noexcept {
    switch (mode) {
        case NLE_RASTER_BLEND_MULTIPLY:
            return dst * src;
        case NLE_RASTER_BLEND_SCREEN:
            return 1.0f - (1.0f - dst) * (1.0f - src);
        case NLE_RASTER_BLEND_OVERLAY:
            return (dst < 0.5f) ? (2.0f * dst * src) : (1.0f - 2.0f * (1.0f - dst) * (1.0f - src));
        case NLE_RASTER_BLEND_ADD:
            return std::min(1.0f, dst + src);
        case NLE_RASTER_BLEND_SOFT_LIGHT:
            return (src <= 0.5f)
                       ? (dst - (1.0f - 2.0f * src) * dst * (1.0f - dst))
                       : (dst + (2.0f * src - 1.0f) * (((dst <= 0.25f) ? ((16.0f * dst - 12.0f) * dst + 4.0f) * dst : std::sqrt(std::max(0.0f, dst))) - dst));
        case NLE_RASTER_BLEND_HARD_LIGHT:
            return (src < 0.5f) ? (2.0f * dst * src) : (1.0f - 2.0f * (1.0f - dst) * (1.0f - src));
        case NLE_RASTER_BLEND_DARKEN:
            return std::min(dst, src);
        case NLE_RASTER_BLEND_LIGHTEN:
            return std::max(dst, src);
        case NLE_RASTER_BLEND_COLOR_DODGE:
            return (src >= 0.9999f) ? 1.0f : std::min(1.0f, dst / std::max(1e-4f, 1.0f - src));
        case NLE_RASTER_BLEND_COLOR_BURN:
            return (src <= 0.0001f) ? 0.0f : std::max(0.0f, 1.0f - (1.0f - dst) / std::max(1e-4f, src));
        case NLE_RASTER_BLEND_DIFFERENCE:
            return std::abs(dst - src);
        case NLE_RASTER_BLEND_NORMAL:
        default:
            return src;
    }
}

inline void apply_adjustment_pixel(
    NleRasterAdjustmentKind kind,
    const NleRasterAdjustmentParams& p,
    float& r,
    float& g,
    float& b
) noexcept {
    switch (kind) {
        case NLE_RASTER_ADJ_BRIGHTNESS_CONTRAST: {
            const float c = 1.0f + p.contrast;
            r = std::clamp((r - 0.5f) * c + 0.5f + p.brightness, 0.0f, 1.0f);
            g = std::clamp((g - 0.5f) * c + 0.5f + p.brightness, 0.0f, 1.0f);
            b = std::clamp((b - 0.5f) * c + 0.5f + p.brightness, 0.0f, 1.0f);
            break;
        }
        case NLE_RASTER_ADJ_LEVELS: {
            const float bp = std::clamp(p.levels_black, 0.0f, 0.95f);
            const float wp = std::clamp(p.levels_white, bp + 0.01f, 1.0f);
            const float gam = std::clamp(p.levels_gamma > 0.0f ? p.levels_gamma : 1.0f, 0.1f, 4.0f);
            const float inv_g = 1.0f / gam;
            auto lv = [&](float v) {
                const float norm = std::clamp((v - bp) / (wp - bp), 0.0f, 1.0f);
                return std::pow(norm, inv_g);
            };
            r = lv(r);
            g = lv(g);
            b = lv(b);
            break;
        }
        case NLE_RASTER_ADJ_CURVES: {
            const float mid = std::clamp(p.curve_midtone, -0.5f, 0.5f);
            auto cv = [&](float v) {
                return std::clamp(v + mid * 4.0f * v * (1.0f - v), 0.0f, 1.0f);
            };
            r = cv(r);
            g = cv(g);
            b = cv(b);
            break;
        }
        case NLE_RASTER_ADJ_HUE_SATURATION: {
            const float luma = 0.2126f * r + 0.7152f * g + 0.0722f * b;
            const float sat = std::clamp(p.saturation, 0.0f, 2.0f);
            r = std::clamp(luma + (r - luma) * sat + p.lightness, 0.0f, 1.0f);
            g = std::clamp(luma + (g - luma) * sat + p.lightness, 0.0f, 1.0f);
            b = std::clamp(luma + (b - luma) * sat + p.lightness, 0.0f, 1.0f);
            if (std::abs(p.hue_shift_deg) > 0.5f) {
                const float rad = p.hue_shift_deg * 0.0174532925f;
                const float cs = std::cos(rad);
                const float sn = std::sin(rad);
                const float nr = r * (0.213f + 0.787f * cs - 0.213f * sn) +
                                 g * (0.715f - 0.715f * cs - 0.715f * sn) +
                                 b * (0.072f - 0.072f * cs + 0.928f * sn);
                const float ng = r * (0.213f - 0.213f * cs + 0.143f * sn) +
                                 g * (0.715f + 0.285f * cs + 0.140f * sn) +
                                 b * (0.072f - 0.072f * cs - 0.283f * sn);
                const float nb = r * (0.213f - 0.213f * cs - 0.787f * sn) +
                                 g * (0.715f - 0.715f * cs + 0.715f * sn) +
                                 b * (0.072f + 0.928f * cs + 0.072f * sn);
                r = std::clamp(nr, 0.0f, 1.0f);
                g = std::clamp(ng, 0.0f, 1.0f);
                b = std::clamp(nb, 0.0f, 1.0f);
            }
            break;
        }
        case NLE_RASTER_ADJ_COLOR_BALANCE: {
            r = std::clamp(r + p.balance_rgb[0], 0.0f, 1.0f);
            g = std::clamp(g + p.balance_rgb[1], 0.0f, 1.0f);
            b = std::clamp(b + p.balance_rgb[2], 0.0f, 1.0f);
            break;
        }
        case NLE_RASTER_ADJ_BLACK_WHITE: {
            const float luma = std::clamp(0.299f * r + 0.587f * g + 0.114f * b + p.brightness, 0.0f, 1.0f);
            r = g = b = luma;
            break;
        }
        default:
            break;
    }
}

// Compact 5x7 ASCII bitmap font for zero-dependency crisp Text Layer rendering
const uint8_t* glyph_5x7(char c) noexcept {
    static const uint8_t blank[7] = {0, 0, 0, 0, 0, 0, 0};
    static const uint8_t box[7] = {0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F};
    if (c == ' ') return blank;
    if (c >= 'a' && c <= 'z') c = static_cast<char>(c - 'a' + 'A');
    switch (c) {
        case 'A': { static const uint8_t g[7]={0x0E,0x11,0x11,0x1F,0x11,0x11,0x11}; return g; }
        case 'B': { static const uint8_t g[7]={0x1E,0x11,0x11,0x1E,0x11,0x11,0x1E}; return g; }
        case 'C': { static const uint8_t g[7]={0x0E,0x11,0x10,0x10,0x10,0x11,0x0E}; return g; }
        case 'D': { static const uint8_t g[7]={0x1E,0x11,0x11,0x11,0x11,0x11,0x1E}; return g; }
        case 'E': { static const uint8_t g[7]={0x1F,0x10,0x10,0x1E,0x10,0x10,0x1F}; return g; }
        case 'F': { static const uint8_t g[7]={0x1F,0x10,0x10,0x1E,0x10,0x10,0x10}; return g; }
        case 'G': { static const uint8_t g[7]={0x0E,0x11,0x10,0x17,0x11,0x11,0x0F}; return g; }
        case 'H': { static const uint8_t g[7]={0x11,0x11,0x11,0x1F,0x11,0x11,0x11}; return g; }
        case 'I': { static const uint8_t g[7]={0x0E,0x04,0x04,0x04,0x04,0x04,0x0E}; return g; }
        case 'J': { static const uint8_t g[7]={0x07,0x02,0x02,0x02,0x12,0x12,0x0C}; return g; }
        case 'K': { static const uint8_t g[7]={0x11,0x12,0x14,0x18,0x14,0x12,0x11}; return g; }
        case 'L': { static const uint8_t g[7]={0x10,0x10,0x10,0x10,0x10,0x10,0x1F}; return g; }
        case 'M': { static const uint8_t g[7]={0x11,0x1B,0x15,0x15,0x11,0x11,0x11}; return g; }
        case 'N': { static const uint8_t g[7]={0x11,0x19,0x15,0x13,0x11,0x11,0x11}; return g; }
        case 'O': { static const uint8_t g[7]={0x0E,0x11,0x11,0x11,0x11,0x11,0x0E}; return g; }
        case 'P': { static const uint8_t g[7]={0x1E,0x11,0x11,0x1E,0x10,0x10,0x10}; return g; }
        case 'Q': { static const uint8_t g[7]={0x0E,0x11,0x11,0x11,0x15,0x12,0x0D}; return g; }
        case 'R': { static const uint8_t g[7]={0x1E,0x11,0x11,0x1E,0x14,0x12,0x11}; return g; }
        case 'S': { static const uint8_t g[7]={0x0F,0x10,0x10,0x0E,0x01,0x01,0x1E}; return g; }
        case 'T': { static const uint8_t g[7]={0x1F,0x04,0x04,0x04,0x04,0x04,0x04}; return g; }
        case 'U': { static const uint8_t g[7]={0x11,0x11,0x11,0x11,0x11,0x11,0x0E}; return g; }
        case 'V': { static const uint8_t g[7]={0x11,0x11,0x11,0x11,0x11,0x0A,0x04}; return g; }
        case 'W': { static const uint8_t g[7]={0x11,0x11,0x11,0x15,0x15,0x1B,0x11}; return g; }
        case 'X': { static const uint8_t g[7]={0x11,0x11,0x0A,0x04,0x0A,0x11,0x11}; return g; }
        case 'Y': { static const uint8_t g[7]={0x11,0x11,0x0A,0x04,0x04,0x04,0x04}; return g; }
        case 'Z': { static const uint8_t g[7]={0x1F,0x01,0x02,0x04,0x08,0x10,0x1F}; return g; }
        case '0': { static const uint8_t g[7]={0x0E,0x11,0x13,0x15,0x19,0x11,0x0E}; return g; }
        case '1': { static const uint8_t g[7]={0x04,0x0C,0x04,0x04,0x04,0x04,0x0E}; return g; }
        case '2': { static const uint8_t g[7]={0x0E,0x11,0x01,0x06,0x08,0x10,0x1F}; return g; }
        case '3': { static const uint8_t g[7]={0x0E,0x11,0x01,0x06,0x01,0x11,0x0E}; return g; }
        case '4': { static const uint8_t g[7]={0x02,0x06,0x0A,0x12,0x1F,0x02,0x02}; return g; }
        case '5': { static const uint8_t g[7]={0x1F,0x10,0x1E,0x01,0x01,0x11,0x0E}; return g; }
        case '6': { static const uint8_t g[7]={0x06,0x08,0x10,0x1E,0x11,0x11,0x0E}; return g; }
        case '7': { static const uint8_t g[7]={0x1F,0x01,0x02,0x04,0x08,0x08,0x08}; return g; }
        case '8': { static const uint8_t g[7]={0x0E,0x11,0x11,0x0E,0x11,0x11,0x0E}; return g; }
        case '9': { static const uint8_t g[7]={0x0E,0x11,0x11,0x0F,0x01,0x02,0x0C}; return g; }
        default: return box;
    }
}

} // namespace

RgbaTile& SparseLayer::ensure_unique_tile(TileCoord coord) {
    auto it = tiles.find(coord);
    if (it == tiles.end()) {
        auto ptr = std::make_shared<RgbaTile>();
        auto [inserted, _] = tiles.emplace(coord, std::move(ptr));
        return *inserted->second;
    }
    if (it->second.use_count() > 1) {
        it->second = std::make_shared<RgbaTile>(*it->second);
    }
    it->second->mark_dirty();
    return *it->second;
}

MaskTile& SparseLayer::ensure_unique_mask_tile(TileCoord coord, uint8_t default_alpha) {
    has_mask = true;
    auto it = mask_tiles.find(coord);
    if (it == mask_tiles.end()) {
        auto ptr = std::make_shared<MaskTile>(default_alpha);
        auto [inserted, _] = mask_tiles.emplace(coord, std::move(ptr));
        return *inserted->second;
    }
    if (it->second.use_count() > 1) {
        it->second = std::make_shared<MaskTile>(*it->second);
    }
    return *it->second;
}

RasterDocument::RasterDocument(uint32_t width, uint32_t height)
    : width_(std::clamp<uint32_t>(width, 16, 8192)),
      height_(std::clamp<uint32_t>(height, 16, 8192)),
      composite_rgba_(static_cast<size_t>(width_) * height_ * 4, 0) {
    add_layer("Background");
    fill_layer_solid(0, 32, 34, 40, 255);
    add_layer("Paint Layer 1");
    current_history_label_ = "Initial Canvas";
    selection_.resize(width_, height_);
    dirty_.include_all(width_, height_);
    (void)composite();
}

void RasterDocument::init_history_if_empty() {}

size_t RasterDocument::allocated_tile_count() const noexcept {
    size_t total = 0;
    for (const auto& layer : layers_) {
        total += layer.tiles.size() + layer.mask_tiles.size();
    }
    return total;
}

uint32_t RasterDocument::add_layer(const std::string& name) {
    uint32_t idx = 0;
    (void)add_layer_ex(name, NLE_RASTER_LAYER_RASTER, 0, idx);
    return idx;
}

NleStatus RasterDocument::add_layer_ex(
    const std::string& name,
    NleRasterLayerKind kind,
    uint32_t parent_id,
    uint32_t& out_index
) {
    SparseLayer layer;
    layer.id = next_layer_id_++;
    layer.parent_id = parent_id;
    layer.kind = kind;
    layer.name = name.empty() ? ("Layer " + std::to_string(layer.id)) : name;
    layers_.push_back(std::move(layer));
    out_index = static_cast<uint32_t>(layers_.size() - 1);
    dirty_.include_all(width_, height_);
    return NLE_OK;
}

NleStatus RasterDocument::remove_layer(uint32_t layer_index) {
    if (layer_index >= layers_.size() || layers_.size() <= 1) {
        return NLE_ERR_INVALID_ARG;
    }
    push_undo_snapshot("Delete Layer");
    layers_.erase(layers_.begin() + static_cast<std::ptrdiff_t>(layer_index));
    dirty_.include_all(width_, height_);
    return NLE_OK;
}

NleStatus RasterDocument::set_layer_props(
    uint32_t layer_index,
    bool visible,
    float opacity,
    NleRasterBlendMode blend_mode
) {
    if (layer_index >= layers_.size() || !std::isfinite(opacity)) {
        return NLE_ERR_INVALID_ARG;
    }
    auto& l = layers_[layer_index];
    l.visible = visible;
    l.opacity = std::clamp(opacity, 0.0f, 1.0f);
    l.blend_mode = blend_mode;
    dirty_.include_all(width_, height_);
    return NLE_OK;
}

NleStatus RasterDocument::set_layer_ext(
    uint32_t layer_index,
    bool visible,
    float opacity,
    float fill_opacity,
    NleRasterBlendMode blend_mode,
    bool clip_to_below,
    bool lock_transparent,
    bool lock_position,
    bool lock_all
) {
    if (layer_index >= layers_.size() || !std::isfinite(opacity) || !std::isfinite(fill_opacity)) {
        return NLE_ERR_INVALID_ARG;
    }
    auto& l = layers_[layer_index];
    l.visible = visible;
    l.opacity = std::clamp(opacity, 0.0f, 1.0f);
    l.fill_opacity = std::clamp(fill_opacity, 0.0f, 1.0f);
    l.blend_mode = blend_mode;
    l.clip_to_below = clip_to_below;
    l.lock_transparent = lock_transparent;
    l.lock_position = lock_position;
    l.lock_all = lock_all;
    dirty_.include_all(width_, height_);
    return NLE_OK;
}

NleStatus RasterDocument::get_layer_info(uint32_t layer_index, NleRasterLayerInfo& out_info) const {
    if (layer_index >= layers_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    const auto& l = layers_[layer_index];
    out_info.id = l.id;
    copy_cstr(out_info.name, sizeof(out_info.name), l.name);
    out_info.visible = l.visible ? 1u : 0u;
    out_info.opacity = l.opacity;
    out_info.blend_mode = l.blend_mode;
    out_info.has_mask = l.has_mask ? 1u : 0u;
    out_info.allocated_tiles = static_cast<uint32_t>(l.tiles.size() + l.mask_tiles.size());
    return NLE_OK;
}

NleStatus RasterDocument::get_layer_ext_info(uint32_t layer_index, NleRasterLayerExtInfo& out_info) const {
    if (layer_index >= layers_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    const auto& l = layers_[layer_index];
    std::memset(&out_info, 0, sizeof(out_info));
    out_info.id = l.id;
    out_info.parent_id = l.parent_id;
    out_info.kind = l.kind;
    copy_cstr(out_info.name, sizeof(out_info.name), l.name);
    out_info.visible = l.visible ? 1u : 0u;
    out_info.opacity = l.opacity;
    out_info.fill_opacity = l.fill_opacity;
    out_info.blend_mode = l.blend_mode;
    out_info.has_mask = l.has_mask ? 1u : 0u;
    out_info.clip_to_below = l.clip_to_below ? 1u : 0u;
    out_info.lock_transparent = l.lock_transparent ? 1u : 0u;
    out_info.lock_position = l.lock_position ? 1u : 0u;
    out_info.lock_all = l.lock_all ? 1u : 0u;
    out_info.allocated_tiles = static_cast<uint32_t>(l.tiles.size() + l.mask_tiles.size());
    out_info.adjustment_kind = l.adjustment_kind;
    return NLE_OK;
}

NleStatus RasterDocument::fill_layer_solid(uint32_t layer_index, uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
    if (layer_index >= layers_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    auto& layer = layers_[layer_index];
    const int32_t tiles_x = static_cast<int32_t>((width_ + kTileSize - 1) / kTileSize);
    const int32_t tiles_y = static_cast<int32_t>((height_ + kTileSize - 1) / kTileSize);
    for (int32_t ty = 0; ty < tiles_y; ++ty) {
        for (int32_t tx = 0; tx < tiles_x; ++tx) {
            auto& tile = layer.ensure_unique_tile(TileCoord{tx, ty});
            for (size_t p = 0; p < kTileRgbaBytes; p += 4) {
                tile.pixels[p + 0] = r;
                tile.pixels[p + 1] = g;
                tile.pixels[p + 2] = b;
                tile.pixels[p + 3] = a;
            }
        }
    }
    dirty_.include_all(width_, height_);
    return NLE_OK;
}

NleStatus RasterDocument::set_adjustment(
    uint32_t layer_index,
    NleRasterAdjustmentKind kind,
    const NleRasterAdjustmentParams& params
) {
    if (layer_index >= layers_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    push_undo_snapshot("Adjustment Layer");
    auto& l = layers_[layer_index];
    l.kind = NLE_RASTER_LAYER_ADJUSTMENT;
    l.has_adjustment = true;
    l.adjustment_kind = kind;
    l.adjustment = params;
    dirty_.include_all(width_, height_);
    return NLE_OK;
}

NleStatus RasterDocument::set_solid_fill(uint32_t layer_index, uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
    if (layer_index >= layers_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    push_undo_snapshot("Solid Fill");
    layers_[layer_index].kind = NLE_RASTER_LAYER_SOLID_FILL;
    layers_[layer_index].solid_rgba = {r, g, b, a};
    return fill_layer_solid(layer_index, r, g, b, a);
}

NleStatus RasterDocument::set_gradient_fill(
    uint32_t layer_index,
    uint8_t r0, uint8_t g0, uint8_t b0, uint8_t a0,
    uint8_t r1, uint8_t g1, uint8_t b1, uint8_t a1,
    bool radial
) {
    if (layer_index >= layers_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    push_undo_snapshot("Gradient Fill");
    auto& layer = layers_[layer_index];
    layer.kind = NLE_RASTER_LAYER_GRADIENT_FILL;
    const int32_t tiles_x = static_cast<int32_t>((width_ + kTileSize - 1) / kTileSize);
    const int32_t tiles_y = static_cast<int32_t>((height_ + kTileSize - 1) / kTileSize);
    const float cx = static_cast<float>(width_) * 0.5f;
    const float cy = static_cast<float>(height_) * 0.5f;
    const float max_r = std::max(1.0f, std::hypot(cx, cy));
    for (int32_t ty = 0; ty < tiles_y; ++ty) {
        for (int32_t tx = 0; tx < tiles_x; ++tx) {
            auto& tile = layer.ensure_unique_tile(TileCoord{tx, ty});
            const uint32_t bx = static_cast<uint32_t>(tx) * kTileSize;
            const uint32_t by = static_cast<uint32_t>(ty) * kTileSize;
            const uint32_t my = std::min<uint32_t>(kTileSize, height_ - by);
            const uint32_t mx = std::min<uint32_t>(kTileSize, width_ - bx);
            for (uint32_t ly = 0; ly < my; ++ly) {
                for (uint32_t lx = 0; lx < mx; ++lx) {
                    const float px = static_cast<float>(bx + lx);
                    const float py = static_cast<float>(by + ly);
                    const float t = radial
                                        ? std::clamp(std::hypot(px - cx, py - cy) / max_r, 0.0f, 1.0f)
                                        : std::clamp(px / static_cast<float>(std::max<uint32_t>(1, width_ - 1)), 0.0f, 1.0f);
                    const size_t idx = (static_cast<size_t>(ly) * kTileSize + lx) * 4;
                    tile.pixels[idx + 0] = static_cast<uint8_t>(std::lrint(r0 + (r1 - r0) * t));
                    tile.pixels[idx + 1] = static_cast<uint8_t>(std::lrint(g0 + (g1 - g0) * t));
                    tile.pixels[idx + 2] = static_cast<uint8_t>(std::lrint(b0 + (b1 - b0) * t));
                    tile.pixels[idx + 3] = static_cast<uint8_t>(std::lrint(a0 + (a1 - a0) * t));
                }
            }
        }
    }
    dirty_.include_all(width_, height_);
    return NLE_OK;
}

NleStatus RasterDocument::set_text_layer(
    uint32_t layer_index,
    const std::string& text_utf8,
    float font_size_px,
    float pos_x,
    float pos_y,
    uint8_t r, uint8_t g, uint8_t b, uint8_t a
) {
    if (layer_index >= layers_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    push_undo_snapshot("Text Layer");
    auto& layer = layers_[layer_index];
    layer.kind = NLE_RASTER_LAYER_TEXT;
    layer.text_utf8 = text_utf8;
    layer.text_font_size = std::clamp(font_size_px, 8.0f, 256.0f);
    layer.text_pos_x = pos_x;
    layer.text_pos_y = pos_y;
    layer.solid_rgba = {r, g, b, a};
    layer.tiles.clear();

    const int scale = std::max(1, static_cast<int>(std::lrint(layer.text_font_size / 7.0f)));
    int32_t pen_x = static_cast<int32_t>(std::lrint(pos_x));
    const int32_t pen_y = static_cast<int32_t>(std::lrint(pos_y));
    for (char ch : text_utf8) {
        const uint8_t* gbits = glyph_5x7(ch);
        for (int row = 0; row < 7; ++row) {
            for (int col = 0; col < 5; ++col) {
                if (((gbits[row] >> (4 - col)) & 1) == 0) continue;
                for (int sy = 0; sy < scale; ++sy) {
                    for (int sx = 0; sx < scale; ++sx) {
                        const int32_t px = pen_x + col * scale + sx;
                        const int32_t py = pen_y + row * scale + sy;
                        if (px < 0 || py < 0 || px >= static_cast<int32_t>(width_) || py >= static_cast<int32_t>(height_)) {
                            continue;
                        }
                        const TileCoord tc{
                            static_cast<int32_t>(static_cast<uint32_t>(px) / kTileSize),
                            static_cast<int32_t>(static_cast<uint32_t>(py) / kTileSize)};
                        auto& tile = layer.ensure_unique_tile(tc);
                        const size_t idx = (static_cast<size_t>(static_cast<uint32_t>(py) % kTileSize) * kTileSize +
                                            (static_cast<uint32_t>(px) % kTileSize)) * 4;
                        tile.pixels[idx + 0] = r;
                        tile.pixels[idx + 1] = g;
                        tile.pixels[idx + 2] = b;
                        tile.pixels[idx + 3] = a;
                    }
                }
            }
        }
        pen_x += 6 * scale;
    }
    dirty_.include_all(width_, height_);
    return NLE_OK;
}

NleStatus RasterDocument::add_mask(uint32_t layer_index, bool default_white) {
    if (layer_index >= layers_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    push_undo_snapshot("Add Layer Mask");
    auto& l = layers_[layer_index];
    l.has_mask = true;
    if (!default_white) {
        const int32_t tiles_x = static_cast<int32_t>((width_ + kTileSize - 1) / kTileSize);
        const int32_t tiles_y = static_cast<int32_t>((height_ + kTileSize - 1) / kTileSize);
        for (int32_t ty = 0; ty < tiles_y; ++ty) {
            for (int32_t tx = 0; tx < tiles_x; ++tx) {
                (void)l.ensure_unique_mask_tile(TileCoord{tx, ty}, 0);
            }
        }
    }
    dirty_.include_all(width_, height_);
    return NLE_OK;
}

NleStatus RasterDocument::remove_mask(uint32_t layer_index) {
    if (layer_index >= layers_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    push_undo_snapshot("Remove Layer Mask");
    layers_[layer_index].has_mask = false;
    layers_[layer_index].mask_tiles.clear();
    dirty_.include_all(width_, height_);
    return NLE_OK;
}

void RasterDocument::push_undo_snapshot(const std::string& label) {
    if (undo_stack_.size() >= 99) {
        undo_stack_.erase(undo_stack_.begin());
    }
    undo_stack_.push_back(HistoryEntry{current_history_label_, width_, height_, layers_});
    redo_stack_.clear();
    current_history_label_ = label.empty() ? "Edit" : label;
}

bool RasterDocument::undo() {
    if (undo_stack_.empty()) {
        return false;
    }
    redo_stack_.push_back(HistoryEntry{current_history_label_, width_, height_, std::move(layers_)});
    auto prev = std::move(undo_stack_.back());
    undo_stack_.pop_back();
    width_ = prev.width;
    height_ = prev.height;
    layers_ = std::move(prev.layers);
    current_history_label_ = std::move(prev.label);
    composite_rgba_.assign(static_cast<size_t>(width_) * height_ * 4, 0);
    dirty_.include_all(width_, height_);
    return true;
}

bool RasterDocument::redo() {
    if (redo_stack_.empty()) {
        return false;
    }
    undo_stack_.push_back(HistoryEntry{current_history_label_, width_, height_, std::move(layers_)});
    auto next = std::move(redo_stack_.back());
    redo_stack_.pop_back();
    width_ = next.width;
    height_ = next.height;
    layers_ = std::move(next.layers);
    current_history_label_ = std::move(next.label);
    composite_rgba_.assign(static_cast<size_t>(width_) * height_ * 4, 0);
    dirty_.include_all(width_, height_);
    return true;
}

std::string RasterDocument::history_label(size_t index) const {
    if (index < undo_stack_.size()) return undo_stack_[index].label;
    if (index == undo_stack_.size()) return current_history_label_;
    return "";
}

NleStatus RasterDocument::jump_to_history(size_t target_index) {
    if (target_index > undo_stack_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    while (undo_stack_.size() > target_index) {
        if (!undo()) break;
    }
    return NLE_OK;
}

NleStatus RasterDocument::paint_stroke(uint32_t layer_index, const NleBrushStroke& stroke) {
    if (layer_index >= layers_.size() || !std::isfinite(stroke.x0) || !std::isfinite(stroke.y0) ||
        !std::isfinite(stroke.x1) || !std::isfinite(stroke.y1) || !std::isfinite(stroke.radius_px)) {
        return NLE_ERR_INVALID_ARG;
    }
    if (layers_[layer_index].lock_all) {
        return NLE_OK;
    }

    push_undo_snapshot(stroke.eraser ? "Eraser" : "Brush Stroke");
    auto& layer = layers_[layer_index];

    const float radius = std::clamp(stroke.radius_px, 1.0f, 256.0f);
    const float hardness = std::clamp(stroke.hardness, 0.0f, 1.0f);
    const float flow = std::clamp(static_cast<float>(stroke.a) / 255.0f, 0.01f, 1.0f);

    const float dx = stroke.x1 - stroke.x0;
    const float dy = stroke.y1 - stroke.y0;
    const float dist = std::hypot(dx, dy);
    const float spacing = std::max(1.0f, radius * 0.25f);
    const int steps = std::max(1, static_cast<int>(std::ceil(dist / spacing)));

    for (int s = 0; s <= steps; ++s) {
        const float t = (steps == 0) ? 0.0f : (static_cast<float>(s) / static_cast<float>(steps));
        const float cx = stroke.x0 + dx * t;
        const float cy = stroke.y0 + dy * t;

        const int32_t min_x = std::max<int32_t>(0, static_cast<int32_t>(std::floor(cx - radius)));
        const int32_t max_x = std::min<int32_t>(static_cast<int32_t>(width_) - 1, static_cast<int32_t>(std::ceil(cx + radius)));
        const int32_t min_y = std::max<int32_t>(0, static_cast<int32_t>(std::floor(cy - radius)));
        const int32_t max_y = std::min<int32_t>(static_cast<int32_t>(height_) - 1, static_cast<int32_t>(std::ceil(cy + radius)));
        if (min_x > max_x || min_y > max_y) continue;
        dirty_.include(min_x, min_y, max_x + 1, max_y + 1);

        const int32_t min_tx = min_x / static_cast<int32_t>(kTileSize);
        const int32_t max_tx = max_x / static_cast<int32_t>(kTileSize);
        const int32_t min_ty = min_y / static_cast<int32_t>(kTileSize);
        const int32_t max_ty = max_y / static_cast<int32_t>(kTileSize);

        for (int32_t ty = min_ty; ty <= max_ty; ++ty) {
            for (int32_t tx = min_tx; tx <= max_tx; ++tx) {
                const int32_t tile_x0 = tx * static_cast<int32_t>(kTileSize);
                const int32_t tile_y0 = ty * static_cast<int32_t>(kTileSize);
                const int32_t x_lo = std::max(min_x, tile_x0);
                const int32_t x_hi = std::min(max_x, tile_x0 + static_cast<int32_t>(kTileSize) - 1);
                const int32_t y_lo = std::max(min_y, tile_y0);
                const int32_t y_hi = std::min(max_y, tile_y0 + static_cast<int32_t>(kTileSize) - 1);

                if (stroke.paint_mask != 0) {
                    auto& mtile = layer.ensure_unique_mask_tile(TileCoord{tx, ty});
                    const float target_m = stroke.eraser != 0 ? 0.0f : 1.0f;
                    for (int32_t y = y_lo; y <= y_hi; ++y) {
                        for (int32_t x = x_lo; x <= x_hi; ++x) {
                            const float d = std::hypot(static_cast<float>(x) - cx, static_cast<float>(y) - cy) / radius;
                            if (d >= 1.0f) continue;
                            const float edge = (d <= hardness) ? 1.0f : (1.0f - (d - hardness) / std::max(0.001f, 1.0f - hardness));
                            const float w = edge * flow;
                            const size_t idx = static_cast<size_t>(y - tile_y0) * kTileSize + static_cast<size_t>(x - tile_x0);
                            const float cur = static_cast<float>(mtile.alpha[idx]) / 255.0f;
                            mtile.alpha[idx] = static_cast<uint8_t>(std::clamp(std::lrint((cur + (target_m - cur) * w) * 255.0f), 0L, 255L));
                        }
                    }
                } else {
                    auto& tile = layer.ensure_unique_tile(TileCoord{tx, ty});
                    const float sr = static_cast<float>(stroke.r) / 255.0f;
                    const float sg = static_cast<float>(stroke.g) / 255.0f;
                    const float sb = static_cast<float>(stroke.b) / 255.0f;

                    for (int32_t y = y_lo; y <= y_hi; ++y) {
                        for (int32_t x = x_lo; x <= x_hi; ++x) {
                            const float d = std::hypot(static_cast<float>(x) - cx, static_cast<float>(y) - cy) / radius;
                            if (d >= 1.0f) continue;
                            const float edge = (d <= hardness) ? 1.0f : (1.0f - (d - hardness) / std::max(0.001f, 1.0f - hardness));
                            const float sa = edge * flow;
                            const size_t idx = (static_cast<size_t>(y - tile_y0) * kTileSize + static_cast<size_t>(x - tile_x0)) * 4;
                            if (stroke.eraser != 0) {
                                const float da = static_cast<float>(tile.pixels[idx + 3]) / 255.0f;
                                tile.pixels[idx + 3] = static_cast<uint8_t>(std::clamp(std::lrint(da * (1.0f - sa) * 255.0f), 0L, 255L));
                            } else {
                                const float da = static_cast<float>(tile.pixels[idx + 3]) / 255.0f;
                                if (layer.lock_transparent && da <= 1e-4f) continue;
                                const float out_a = layer.lock_transparent ? da : (sa + da * (1.0f - sa));
                                if (out_a > 1e-5f) {
                                    const float dr = static_cast<float>(tile.pixels[idx + 0]) / 255.0f;
                                    const float dg = static_cast<float>(tile.pixels[idx + 1]) / 255.0f;
                                    const float db = static_cast<float>(tile.pixels[idx + 2]) / 255.0f;
                                    const float out_r = (sr * sa + dr * da * (1.0f - sa)) / out_a;
                                    const float out_g = (sg * sa + dg * da * (1.0f - sa)) / out_a;
                                    const float out_b = (sb * sa + db * da * (1.0f - sa)) / out_a;
                                    tile.pixels[idx + 0] = static_cast<uint8_t>(std::clamp(std::lrint(out_r * 255.0f), 0L, 255L));
                                    tile.pixels[idx + 1] = static_cast<uint8_t>(std::clamp(std::lrint(out_g * 255.0f), 0L, 255L));
                                    tile.pixels[idx + 2] = static_cast<uint8_t>(std::clamp(std::lrint(out_b * 255.0f), 0L, 255L));
                                    tile.pixels[idx + 3] = static_cast<uint8_t>(std::clamp(std::lrint(out_a * 255.0f), 0L, 255L));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    return NLE_OK;
}

NleDirtyRect RasterDocument::dirty_rect() const noexcept {
    NleDirtyRect r{};
    if (!dirty_.empty) {
        r.x = static_cast<uint32_t>(std::max<int32_t>(0, dirty_.x0));
        r.y = static_cast<uint32_t>(std::max<int32_t>(0, dirty_.y0));
        r.width = static_cast<uint32_t>(std::max<int32_t>(0, dirty_.x1 - dirty_.x0));
        r.height = static_cast<uint32_t>(std::max<int32_t>(0, dirty_.y1 - dirty_.y0));
        r.valid = (r.width > 0 && r.height > 0) ? 1u : 0u;
    }
    return r;
}

NleStatus RasterDocument::composite() {
    dirty_.include_all(width_, height_);
    const NleStatus st = composite_region(0, 0, static_cast<int32_t>(width_), static_cast<int32_t>(height_));
    dirty_.clear();
    return st;
}

NleStatus RasterDocument::composite_dirty(NleDirtyRect* out_composed_rect) {
    dirty_.clamp(width_, height_);
    if (dirty_.empty) {
        if (out_composed_rect) *out_composed_rect = NleDirtyRect{0, 0, 0, 0, 0};
        return NLE_OK;
    }
    const NleDirtyRect out_r = dirty_rect();
    const NleStatus st = composite_region(dirty_.x0, dirty_.y0, dirty_.x1, dirty_.y1);
    dirty_.clear();
    if (out_composed_rect) *out_composed_rect = out_r;
    return st;
}

NleStatus RasterDocument::composite_region(int32_t rx0, int32_t ry0, int32_t rx1, int32_t ry1) {
    rx0 = std::clamp<int32_t>(rx0, 0, static_cast<int32_t>(width_));
    ry0 = std::clamp<int32_t>(ry0, 0, static_cast<int32_t>(height_));
    rx1 = std::clamp<int32_t>(rx1, 0, static_cast<int32_t>(width_));
    ry1 = std::clamp<int32_t>(ry1, 0, static_cast<int32_t>(height_));
    if (rx0 >= rx1 || ry0 >= ry1) return NLE_OK;

    for (int32_t y = ry0; y < ry1; ++y) {
        uint8_t* row = composite_rgba_.data() + static_cast<size_t>(y) * width_ * 4 + static_cast<size_t>(rx0) * 4;
        std::memset(row, 0, static_cast<size_t>(rx1 - rx0) * 4);
    }

    const int32_t min_tx = rx0 / static_cast<int32_t>(kTileSize);
    const int32_t max_tx = (rx1 - 1) / static_cast<int32_t>(kTileSize);
    const int32_t min_ty = ry0 / static_cast<int32_t>(kTileSize);
    const int32_t max_ty = (ry1 - 1) / static_cast<int32_t>(kTileSize);

    for (size_t li = 0; li < layers_.size(); ++li) {
        const auto& layer = layers_[li];
        if (!layer.visible || layer.opacity <= 1e-4f || layer.kind == NLE_RASTER_LAYER_GROUP) {
            continue;
        }

        // Find clipping base layer below if clip_to_below is enabled
        const SparseLayer* clip_base = nullptr;
        if (layer.clip_to_below && li > 0) {
            for (size_t bi = li; bi > 0; --bi) {
                if (!layers_[bi - 1].clip_to_below && layers_[bi - 1].kind != NLE_RASTER_LAYER_GROUP) {
                    clip_base = &layers_[bi - 1];
                    break;
                }
            }
        }

        if (layer.kind == NLE_RASTER_LAYER_ADJUSTMENT) {
            if (!layer.has_adjustment) continue;
            for (int32_t y = ry0; y < ry1; ++y) {
                const int32_t ty = y / static_cast<int32_t>(kTileSize);
                const size_t ly = static_cast<size_t>(y % static_cast<int32_t>(kTileSize));
                for (int32_t x = rx0; x < rx1; ++x) {
                    const size_t didx = (static_cast<size_t>(y) * width_ + static_cast<size_t>(x)) * 4;
                    if (composite_rgba_[didx + 3] == 0) continue;
                    float mask_f = layer.opacity;
                    if (layer.has_mask) {
                        const TileCoord tc{x / static_cast<int32_t>(kTileSize), ty};
                        auto mit = layer.mask_tiles.find(tc);
                        if (mit != layer.mask_tiles.end()) {
                            mask_f *= static_cast<float>(mit->second->alpha[ly * kTileSize + static_cast<size_t>(x % static_cast<int32_t>(kTileSize))]) / 255.0f;
                        }
                    }
                    if (mask_f <= 1e-4f) continue;
                    const float r0 = static_cast<float>(composite_rgba_[didx + 0]) / 255.0f;
                    const float g0 = static_cast<float>(composite_rgba_[didx + 1]) / 255.0f;
                    const float b0 = static_cast<float>(composite_rgba_[didx + 2]) / 255.0f;
                    float r1 = r0, g1 = g0, b1 = b0;
                    apply_adjustment_pixel(layer.adjustment_kind, layer.adjustment, r1, g1, b1);
                    composite_rgba_[didx + 0] = static_cast<uint8_t>(std::clamp(std::lrint((r0 + (r1 - r0) * mask_f) * 255.0f), 0L, 255L));
                    composite_rgba_[didx + 1] = static_cast<uint8_t>(std::clamp(std::lrint((g0 + (g1 - g0) * mask_f) * 255.0f), 0L, 255L));
                    composite_rgba_[didx + 2] = static_cast<uint8_t>(std::clamp(std::lrint((b0 + (b1 - b0) * mask_f) * 255.0f), 0L, 255L));
                }
            }
            continue;
        }

        if (layer.tiles.empty()) continue;

        for (int32_t ty = min_ty; ty <= max_ty; ++ty) {
            for (int32_t tx = min_tx; tx <= max_tx; ++tx) {
                const TileCoord coord{tx, ty};
                auto tit = layer.tiles.find(coord);
                if (tit == layer.tiles.end()) continue;
                const RgbaTile* tile_ptr = tit->second.get();

                const MaskTile* mask_tile = nullptr;
                if (layer.has_mask) {
                    auto mit = layer.mask_tiles.find(coord);
                    if (mit != layer.mask_tiles.end()) mask_tile = mit->second.get();
                }

                const RgbaTile* clip_tile = nullptr;
                if (clip_base) {
                    auto cit = clip_base->tiles.find(coord);
                    if (cit == clip_base->tiles.end()) continue;
                    clip_tile = cit->second.get();
                }

                const int32_t base_x = tx * static_cast<int32_t>(kTileSize);
                const int32_t base_y = ty * static_cast<int32_t>(kTileSize);
                const int32_t x_lo = std::max(rx0, base_x);
                const int32_t x_hi = std::min(rx1, base_x + static_cast<int32_t>(kTileSize));
                const int32_t y_lo = std::max(ry0, base_y);
                const int32_t y_hi = std::min(ry1, base_y + static_cast<int32_t>(kTileSize));

                for (int32_t y = y_lo; y < y_hi; ++y) {
                    const size_t ly = static_cast<size_t>(y - base_y);
                    const size_t dst_row = static_cast<size_t>(y) * width_;
                    const size_t src_row = ly * kTileSize;
                    for (int32_t x = x_lo; x < x_hi; ++x) {
                        const size_t lx = static_cast<size_t>(x - base_x);
                        const size_t sidx = (src_row + lx) * 4;
                        const uint8_t sa_u8 = tile_ptr->pixels[sidx + 3];
                        if (sa_u8 == 0) continue;

                        float sa = (static_cast<float>(sa_u8) / 255.0f) * layer.opacity * layer.fill_opacity;
                        if (mask_tile) {
                            sa *= static_cast<float>(mask_tile->alpha[src_row + lx]) / 255.0f;
                        }
                        if (clip_tile) {
                            sa *= static_cast<float>(clip_tile->pixels[sidx + 3]) / 255.0f;
                        }
                        if (sa <= 1e-4f) continue;

                        const size_t didx = (dst_row + static_cast<size_t>(x)) * 4;
                        const float sr = static_cast<float>(tile_ptr->pixels[sidx + 0]) / 255.0f;
                        const float sg = static_cast<float>(tile_ptr->pixels[sidx + 1]) / 255.0f;
                        const float sb = static_cast<float>(tile_ptr->pixels[sidx + 2]) / 255.0f;

                        const float dr = static_cast<float>(composite_rgba_[didx + 0]) / 255.0f;
                        const float dg = static_cast<float>(composite_rgba_[didx + 1]) / 255.0f;
                        const float db = static_cast<float>(composite_rgba_[didx + 2]) / 255.0f;
                        const float da = static_cast<float>(composite_rgba_[didx + 3]) / 255.0f;

                        const float br = blend_channel(dr, sr, layer.blend_mode);
                        const float bg = blend_channel(dg, sg, layer.blend_mode);
                        const float bb = blend_channel(db, sb, layer.blend_mode);

                        const float mix_r = (da > 1e-4f) ? (dr * (1.0f - sa) + br * sa) : sr;
                        const float mix_g = (da > 1e-4f) ? (dg * (1.0f - sa) + bg * sa) : sg;
                        const float mix_b = (da > 1e-4f) ? (db * (1.0f - sa) + bb * sa) : sb;
                        const float out_a = sa + da * (1.0f - sa);

                        composite_rgba_[didx + 0] = static_cast<uint8_t>(std::clamp(std::lrint(mix_r * 255.0f), 0L, 255L));
                        composite_rgba_[didx + 1] = static_cast<uint8_t>(std::clamp(std::lrint(mix_g * 255.0f), 0L, 255L));
                        composite_rgba_[didx + 2] = static_cast<uint8_t>(std::clamp(std::lrint(mix_b * 255.0f), 0L, 255L));
                        composite_rgba_[didx + 3] = static_cast<uint8_t>(std::clamp(std::lrint(out_a * 255.0f), 0L, 255L));
                    }
                }
            }
        }
    }
    return NLE_OK;
}

NleStatus RasterDocument::compute_histogram(NleRasterHistogram& out_hist) const {
    std::memset(&out_hist, 0, sizeof(out_hist));
    const size_t px_count = static_cast<size_t>(width_) * height_;
    if (composite_rgba_.size() < px_count * 4) return NLE_ERR_INTERNAL;
    for (size_t i = 0; i < px_count; ++i) {
        if (composite_rgba_[i * 4 + 3] == 0) continue;
        const uint8_t r = composite_rgba_[i * 4 + 0];
        const uint8_t g = composite_rgba_[i * 4 + 1];
        const uint8_t b = composite_rgba_[i * 4 + 2];
        const uint8_t l = static_cast<uint8_t>(std::clamp<int>(
            static_cast<int>(0.2126f * r + 0.7152f * g + 0.0722f * b + 0.5f), 0, 255));
        out_hist.r[r] += 1;
        out_hist.g[g] += 1;
        out_hist.b[b] += 1;
        out_hist.luma[l] += 1;
    }
    return NLE_OK;
}

NleStatus RasterDocument::export_png(const char* output_png_path_utf8) {
    if (!output_png_path_utf8 || output_png_path_utf8[0] == '\0') {
        return NLE_ERR_INVALID_ARG;
    }
    (void)composite();
    std::vector<uint8_t> png;
    const NleStatus st = nle::processing::encode_rgba8_to_png(composite_rgba_.data(), width_, height_, png);
    if (st != NLE_OK) return st;
    std::ofstream out(output_png_path_utf8, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) return NLE_ERR_IO;
    out.write(reinterpret_cast<const char*>(png.data()), static_cast<std::streamsize>(png.size()));
    return out.good() ? NLE_OK : NLE_ERR_IO;
}

NleStatus RasterDocument::export_psd(const char* output_psd_path_utf8) {
    nle::interop::InteropReport report;
    return nle::interop::export_psd_file(*this, output_psd_path_utf8, report);
}

NleStatus RasterDocument::import_psd(const char* input_psd_path_utf8, std::unique_ptr<RasterDocument>& out_doc) {
    nle::interop::InteropReport report;
    return nle::interop::import_psd_file(input_psd_path_utf8, out_doc, report);
}

bool RasterDocument::has_stb_image() noexcept {
#ifdef NLE_HAS_STB_IMAGE
    return true;
#else
    return false;
#endif
}

NleStatus RasterDocument::import_image(const char* input_path_utf8, std::unique_ptr<RasterDocument>& out_doc) {
    out_doc.reset();
    if (!input_path_utf8 || input_path_utf8[0] == '\0') {
        return NLE_ERR_INVALID_ARG;
    }

    uint32_t width = 0;
    uint32_t height = 0;
    std::vector<uint8_t> rgba;

#ifdef NLE_HAS_STB_IMAGE
    int w = 0, h = 0, comp = 0;
    stbi_uc* decoded = stbi_load(input_path_utf8, &w, &h, &comp, 4);
    if (decoded && w > 0 && h > 0 && w <= 8192 && h <= 8192) {
        width = static_cast<uint32_t>(w);
        height = static_cast<uint32_t>(h);
        const size_t bytes = static_cast<size_t>(width) * height * 4;
        rgba.assign(decoded, decoded + bytes);
        stbi_image_free(decoded);
    } else if (decoded) {
        stbi_image_free(decoded);
        return NLE_ERR_UNSUPPORTED;
    }
#endif

    if (rgba.empty()) {
        std::ifstream in(input_path_utf8, std::ios::binary);
        if (!in.is_open()) return NLE_ERR_IO;
        std::string magic;
        in >> magic;
        if (magic != "P6") return NLE_ERR_UNSUPPORTED;
        uint32_t pw = 0, ph = 0, maxval = 0;
        in >> pw >> ph >> maxval;
        in.get();
        if (!in.good() || pw == 0 || ph == 0 || pw > 8192 || ph > 8192 || maxval != 255) return NLE_ERR_PARSE;
        std::vector<uint8_t> rgb(static_cast<size_t>(pw) * ph * 3);
        in.read(reinterpret_cast<char*>(rgb.data()), static_cast<std::streamsize>(rgb.size()));
        if (static_cast<size_t>(in.gcount()) != rgb.size()) return NLE_ERR_PARSE;
        width = pw;
        height = ph;
        rgba.resize(static_cast<size_t>(width) * height * 4);
        for (size_t i = 0; i < static_cast<size_t>(width) * height; ++i) {
            rgba[i * 4 + 0] = rgb[i * 3 + 0];
            rgba[i * 4 + 1] = rgb[i * 3 + 1];
            rgba[i * 4 + 2] = rgb[i * 3 + 2];
            rgba[i * 4 + 3] = 255;
        }
    }

    auto doc = std::make_unique<RasterDocument>(width, height);
    doc->reset_layers_for_import();
    const uint32_t lidx = doc->add_layer("Imported Image");
    auto& layer = doc->layers_[lidx];
    for (uint32_t y = 0; y < height; ++y) {
        for (uint32_t x = 0; x < width; ++x) {
            const size_t sidx = (static_cast<size_t>(y) * width + x) * 4;
            if (rgba[sidx + 3] == 0) continue;
            const TileCoord tc{static_cast<int32_t>(x / kTileSize), static_cast<int32_t>(y / kTileSize)};
            auto& tile = layer.ensure_unique_tile(tc);
            const size_t didx = (static_cast<size_t>(y % kTileSize) * kTileSize + (x % kTileSize)) * 4;
            tile.pixels[didx + 0] = rgba[sidx + 0];
            tile.pixels[didx + 1] = rgba[sidx + 1];
            tile.pixels[didx + 2] = rgba[sidx + 2];
            tile.pixels[didx + 3] = rgba[sidx + 3];
        }
    }
    doc->current_history_label_ = "Imported Image";
    (void)doc->composite();
    out_doc = std::move(doc);
    return NLE_OK;
}

NleStatus RasterDocument::adjust_layer_color(
    uint32_t layer_index,
    float brightness,
    float contrast,
    float saturation
) {
    if (layer_index >= layers_.size() || !std::isfinite(brightness) ||
        !std::isfinite(contrast) || !std::isfinite(saturation)) {
        return NLE_ERR_INVALID_ARG;
    }
    push_undo_snapshot("Color Adjust");
    auto& layer = layers_[layer_index];
    const float br = std::clamp(brightness, -1.0f, 1.0f);
    const float ct = std::clamp(contrast, -0.95f, 2.0f) + 1.0f;
    const float sat = std::clamp(saturation, 0.0f, 3.0f);

    std::vector<TileCoord> coords;
    coords.reserve(layer.tiles.size());
    for (const auto& kv : layer.tiles) coords.push_back(kv.first);

    for (const TileCoord tc : coords) {
        auto& tile = layer.ensure_unique_tile(tc);
        for (size_t i = 0; i < kTileRgbaBytes; i += 4) {
            if (tile.pixels[i + 3] == 0) continue;
            float r = static_cast<float>(tile.pixels[i + 0]) / 255.0f;
            float g = static_cast<float>(tile.pixels[i + 1]) / 255.0f;
            float b = static_cast<float>(tile.pixels[i + 2]) / 255.0f;
            r = std::clamp((r - 0.5f) * ct + 0.5f + br, 0.0f, 1.0f);
            g = std::clamp((g - 0.5f) * ct + 0.5f + br, 0.0f, 1.0f);
            b = std::clamp((b - 0.5f) * ct + 0.5f + br, 0.0f, 1.0f);
            const float luma = 0.2126f * r + 0.7152f * g + 0.0722f * b;
            r = std::clamp(luma + (r - luma) * sat, 0.0f, 1.0f);
            g = std::clamp(luma + (g - luma) * sat, 0.0f, 1.0f);
            b = std::clamp(luma + (b - luma) * sat, 0.0f, 1.0f);
            tile.pixels[i + 0] = static_cast<uint8_t>(std::lrint(r * 255.0f));
            tile.pixels[i + 1] = static_cast<uint8_t>(std::lrint(g * 255.0f));
            tile.pixels[i + 2] = static_cast<uint8_t>(std::lrint(b * 255.0f));
        }
    }
    dirty_.include_all(width_, height_);
    return NLE_OK;
}

NleStatus RasterDocument::move_layer(uint32_t from_index, uint32_t to_index) {
    if (from_index >= layers_.size() || to_index >= layers_.size()) return NLE_ERR_INVALID_ARG;
    if (from_index == to_index) return NLE_OK;
    push_undo_snapshot("Reorder Layer");
    SparseLayer moving = std::move(layers_[from_index]);
    layers_.erase(layers_.begin() + static_cast<std::ptrdiff_t>(from_index));
    layers_.insert(layers_.begin() + static_cast<std::ptrdiff_t>(to_index), std::move(moving));
    dirty_.include_all(width_, height_);
    return NLE_OK;
}

NleStatus RasterDocument::duplicate_layer(uint32_t layer_index, uint32_t& out_new_index) {
    if (layer_index >= layers_.size()) return NLE_ERR_INVALID_ARG;
    push_undo_snapshot("Duplicate Layer");
    SparseLayer copy = layers_[layer_index];
    copy.id = next_layer_id_++;
    copy.name += " Copy";
    const uint32_t insert_at = layer_index + 1;
    layers_.insert(layers_.begin() + static_cast<std::ptrdiff_t>(insert_at), std::move(copy));
    out_new_index = insert_at;
    dirty_.include_all(width_, height_);
    return NLE_OK;
}

NleStatus RasterDocument::fill_rect(
    uint32_t layer_index,
    uint32_t x, uint32_t y, uint32_t width, uint32_t height,
    uint8_t r, uint8_t g, uint8_t b, uint8_t a
) {
    if (layer_index >= layers_.size() || width == 0 || height == 0) return NLE_ERR_INVALID_ARG;
    const uint32_t x0 = std::min(x, width_);
    const uint32_t y0 = std::min(y, height_);
    const uint32_t x1 = std::min(width_, x0 + std::min(width, width_ - x0));
    const uint32_t y1 = std::min(height_, y0 + std::min(height, height_ - y0));
    if (x0 >= x1 || y0 >= y1) return NLE_OK;

    push_undo_snapshot(a == 0 ? "Clear Rect" : "Fill Rect");
    auto& layer = layers_[layer_index];
    const int32_t min_tx = static_cast<int32_t>(x0 / kTileSize);
    const int32_t max_tx = static_cast<int32_t>((x1 - 1) / kTileSize);
    const int32_t min_ty = static_cast<int32_t>(y0 / kTileSize);
    const int32_t max_ty = static_cast<int32_t>((y1 - 1) / kTileSize);

    for (int32_t ty = min_ty; ty <= max_ty; ++ty) {
        for (int32_t tx = min_tx; tx <= max_tx; ++tx) {
            const TileCoord tc{tx, ty};
            if (a == 0 && layer.tiles.find(tc) == layer.tiles.end()) continue;
            auto& tile = layer.ensure_unique_tile(tc);
            const uint32_t bx = static_cast<uint32_t>(tx) * kTileSize;
            const uint32_t by = static_cast<uint32_t>(ty) * kTileSize;
            const uint32_t lx0 = std::max(x0, bx) - bx;
            const uint32_t lx1 = std::min(x1, bx + kTileSize) - bx;
            const uint32_t ly0 = std::max(y0, by) - by;
            const uint32_t ly1 = std::min(y1, by + kTileSize) - by;
            for (uint32_t ly = ly0; ly < ly1; ++ly) {
                for (uint32_t lx = lx0; lx < lx1; ++lx) {
                    const size_t idx = (static_cast<size_t>(ly) * kTileSize + lx) * 4;
                    tile.pixels[idx + 0] = r;
                    tile.pixels[idx + 1] = g;
                    tile.pixels[idx + 2] = b;
                    tile.pixels[idx + 3] = a;
                }
            }
        }
    }
    dirty_.include(static_cast<int32_t>(x0), static_cast<int32_t>(y0), static_cast<int32_t>(x1), static_cast<int32_t>(y1));
    return NLE_OK;
}

void RasterDocument::resize_storage(uint32_t new_w, uint32_t new_h) {
    width_ = std::clamp<uint32_t>(new_w, 16, 8192);
    height_ = std::clamp<uint32_t>(new_h, 16, 8192);
    composite_rgba_.assign(static_cast<size_t>(width_) * height_ * 4, 0);
    dirty_.include_all(width_, height_);
}

} // namespace nle::raster
