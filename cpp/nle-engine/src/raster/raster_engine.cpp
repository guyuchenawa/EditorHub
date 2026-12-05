#include "raster/raster_engine.hpp"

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
    if (!dst || cap == 0) {
        return;
    }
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
        case NLE_RASTER_BLEND_NORMAL:
        default:
            return src;
    }
}

void write_be16(std::vector<uint8_t>& out, uint16_t v) {
    out.push_back(static_cast<uint8_t>((v >> 8) & 0xFFu));
    out.push_back(static_cast<uint8_t>(v & 0xFFu));
}

void write_be32(std::vector<uint8_t>& out, uint32_t v) {
    out.push_back(static_cast<uint8_t>((v >> 24) & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 16) & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 8) & 0xFFu));
    out.push_back(static_cast<uint8_t>(v & 0xFFu));
}

uint16_t read_be16(const uint8_t* p) noexcept {
    return static_cast<uint16_t>((static_cast<uint16_t>(p[0]) << 8) | p[1]);
}

uint32_t read_be32(const uint8_t* p) noexcept {
    return (static_cast<uint32_t>(p[0]) << 24) |
           (static_cast<uint32_t>(p[1]) << 16) |
           (static_cast<uint32_t>(p[2]) << 8) |
           static_cast<uint32_t>(p[3]);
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
        // Copy-on-Write: clone ONLY this touched 256x256 tile
        it->second = std::make_shared<RgbaTile>(*it->second);
    }
    return *it->second;
}

MaskTile& SparseLayer::ensure_unique_mask_tile(TileCoord coord) {
    has_mask = true;
    auto it = mask_tiles.find(coord);
    if (it == mask_tiles.end()) {
        auto ptr = std::make_shared<MaskTile>();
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
    (void)composite();
}

size_t RasterDocument::allocated_tile_count() const noexcept {
    size_t total = 0;
    for (const auto& layer : layers_) {
        total += layer.tiles.size() + layer.mask_tiles.size();
    }
    return total;
}

uint32_t RasterDocument::add_layer(const std::string& name) {
    SparseLayer layer;
    layer.id = next_layer_id_++;
    layer.name = name.empty() ? ("Layer " + std::to_string(layer.id)) : name;
    layers_.push_back(std::move(layer));
    return static_cast<uint32_t>(layers_.size() - 1);
}

NleStatus RasterDocument::remove_layer(uint32_t layer_index) {
    if (layer_index >= layers_.size() || layers_.size() <= 1) {
        return NLE_ERR_INVALID_ARG;
    }
    push_undo_snapshot();
    layers_.erase(layers_.begin() + static_cast<std::ptrdiff_t>(layer_index));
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
    return NLE_OK;
}

void RasterDocument::push_undo_snapshot() {
    if (undo_stack_.size() >= 32) {
        undo_stack_.erase(undo_stack_.begin());
    }
    undo_stack_.push_back(layers_); // O(tiles) shallow shared_ptr CoW snapshot
    redo_stack_.clear();
}

bool RasterDocument::undo() {
    if (undo_stack_.empty()) {
        return false;
    }
    redo_stack_.push_back(std::move(layers_));
    layers_ = std::move(undo_stack_.back());
    undo_stack_.pop_back();
    return true;
}

bool RasterDocument::redo() {
    if (redo_stack_.empty()) {
        return false;
    }
    undo_stack_.push_back(std::move(layers_));
    layers_ = std::move(redo_stack_.back());
    redo_stack_.pop_back();
    return true;
}

NleStatus RasterDocument::paint_stroke(uint32_t layer_index, const NleBrushStroke& stroke) {
    if (layer_index >= layers_.size() || !std::isfinite(stroke.x0) || !std::isfinite(stroke.y0) ||
        !std::isfinite(stroke.x1) || !std::isfinite(stroke.y1) || !std::isfinite(stroke.radius_px)) {
        return NLE_ERR_INVALID_ARG;
    }

    push_undo_snapshot();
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

        if (min_x > max_x || min_y > max_y) {
            continue;
        }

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
                            const float next = cur + (target_m - cur) * w;
                            mtile.alpha[idx] = static_cast<uint8_t>(std::clamp(std::lrint(next * 255.0f), 0L, 255L));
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
                                const float out_a = sa + da * (1.0f - sa);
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

NleStatus RasterDocument::composite() {
    std::memset(composite_rgba_.data(), 0, composite_rgba_.size());

    for (const auto& layer : layers_) {
        if (!layer.visible || layer.opacity <= 1e-4f || layer.tiles.empty()) {
            continue;
        }
        for (const auto& [coord, tile_ptr] : layer.tiles) {
            const int32_t base_x = coord.tx * static_cast<int32_t>(kTileSize);
            const int32_t base_y = coord.ty * static_cast<int32_t>(kTileSize);
            if (base_x >= static_cast<int32_t>(width_) || base_y >= static_cast<int32_t>(height_)) {
                continue;
            }
            const auto mask_it = layer.has_mask ? layer.mask_tiles.find(coord) : layer.mask_tiles.end();
            const MaskTile* mask_tile = (mask_it != layer.mask_tiles.end()) ? mask_it->second.get() : nullptr;

            const uint32_t max_ly = std::min<uint32_t>(kTileSize, height_ - static_cast<uint32_t>(base_y));
            const uint32_t max_lx = std::min<uint32_t>(kTileSize, width_ - static_cast<uint32_t>(base_x));

            for (uint32_t ly = 0; ly < max_ly; ++ly) {
                const size_t dst_row = static_cast<size_t>(base_y + static_cast<int32_t>(ly)) * width_;
                const size_t src_row = static_cast<size_t>(ly) * kTileSize;
                for (uint32_t lx = 0; lx < max_lx; ++lx) {
                    const size_t sidx = (src_row + lx) * 4;
                    uint8_t sa_u8 = tile_ptr->pixels[sidx + 3];
                    if (sa_u8 == 0) {
                        continue;
                    }
                    float sa = (static_cast<float>(sa_u8) / 255.0f) * layer.opacity;
                    if (mask_tile) {
                        sa *= static_cast<float>(mask_tile->alpha[src_row + lx]) / 255.0f;
                    }
                    if (sa <= 1e-4f) {
                        continue;
                    }

                    const size_t didx = (dst_row + static_cast<size_t>(base_x) + lx) * 4;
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

                    const float out_a = sa + da * (1.0f - sa);
                    if (out_a > 1e-5f) {
                        const float out_r = (br * sa + dr * da * (1.0f - sa)) / out_a;
                        const float out_g = (bg * sa + dg * da * (1.0f - sa)) / out_a;
                        const float out_b = (bb * sa + db * da * (1.0f - sa)) / out_a;
                        composite_rgba_[didx + 0] = static_cast<uint8_t>(std::clamp(std::lrint(out_r * 255.0f), 0L, 255L));
                        composite_rgba_[didx + 1] = static_cast<uint8_t>(std::clamp(std::lrint(out_g * 255.0f), 0L, 255L));
                        composite_rgba_[didx + 2] = static_cast<uint8_t>(std::clamp(std::lrint(out_b * 255.0f), 0L, 255L));
                        composite_rgba_[didx + 3] = static_cast<uint8_t>(std::clamp(std::lrint(out_a * 255.0f), 0L, 255L));
                    }
                }
            }
        }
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
    if (st != NLE_OK) {
        return st;
    }
    std::ofstream out(output_png_path_utf8, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) {
        return NLE_ERR_IO;
    }
    out.write(reinterpret_cast<const char*>(png.data()), static_cast<std::streamsize>(png.size()));
    return out.good() ? NLE_OK : NLE_ERR_IO;
}

NleStatus RasterDocument::export_psd(const char* output_psd_path_utf8) {
    if (!output_psd_path_utf8 || output_psd_path_utf8[0] == '\0') {
        return NLE_ERR_INVALID_ARG;
    }
    (void)composite();

    std::vector<uint8_t> psd;
    const size_t pixel_count = static_cast<size_t>(width_) * height_;
    psd.reserve(26 + 12 + pixel_count * 4 + 64);

    // 1. Adobe PSD File Header Section (26 bytes): "8BPS", version=1, 4 channels RGBA, 8-bit RGB
    psd.insert(psd.end(), {'8', 'B', 'P', 'S'});
    write_be16(psd, 1); // version 1
    for (int i = 0; i < 6; ++i) psd.push_back(0); // reserved
    write_be16(psd, 4); // RGBA channels
    write_be32(psd, height_);
    write_be32(psd, width_);
    write_be16(psd, 8); // 8 bits per channel
    write_be16(psd, 3); // RGB color mode

    // 2. Color Mode Data Section (0 bytes)
    write_be32(psd, 0);
    // 3. Image Resources Section (0 bytes)
    write_be32(psd, 0);

    // 4. Layer and Mask Information Section (uncompressed 4-channel RGBA layers)
    std::vector<uint8_t> layer_info;
    write_be16(layer_info, static_cast<uint16_t>(layers_.size()));
    std::vector<std::vector<uint8_t>> layer_channel_blobs;
    layer_channel_blobs.reserve(layers_.size());

    for (const auto& layer : layers_) {
        write_be32(layer_info, 0);        // top
        write_be32(layer_info, 0);        // left
        write_be32(layer_info, height_);  // bottom
        write_be32(layer_info, width_);   // right
        write_be16(layer_info, 4);        // 4 channels: R(0), G(1), B(2), A(-1)

        const uint32_t ch_byte_len = 2u + static_cast<uint32_t>(pixel_count); // 2-byte compression=0 + planar bytes
        const int16_t ch_ids[4] = {0, 1, 2, -1};
        for (int16_t cid : ch_ids) {
            write_be16(layer_info, static_cast<uint16_t>(cid));
            write_be32(layer_info, ch_byte_len);
        }

        layer_info.insert(layer_info.end(), {'8', 'B', 'I', 'M'});
        const char* bkey = "norm";
        switch (layer.blend_mode) {
            case NLE_RASTER_BLEND_MULTIPLY: bkey = "mul "; break;
            case NLE_RASTER_BLEND_SCREEN: bkey = "scrn"; break;
            case NLE_RASTER_BLEND_OVERLAY: bkey = "over"; break;
            case NLE_RASTER_BLEND_ADD: bkey = "lddg"; break;
            default: bkey = "norm"; break;
        }
        layer_info.insert(layer_info.end(), bkey, bkey + 4);
        layer_info.push_back(static_cast<uint8_t>(std::clamp(std::lrint(layer.opacity * 255.0f), 0L, 255L)));
        layer_info.push_back(0); // clipping
        layer_info.push_back(layer.visible ? 0u : 2u); // bit 1 = hidden
        layer_info.push_back(0); // filler

        // Extra data: mask(4)=0, blending ranges(4)=0, Pascal layer name (padded to multiple of 4)
        const uint8_t name_len = static_cast<uint8_t>(std::min<size_t>(layer.name.size(), 255));
        const size_t pascal_total = ((1 + name_len + 3) / 4) * 4;
        write_be32(layer_info, static_cast<uint32_t>(8 + pascal_total));
        write_be32(layer_info, 0);
        write_be32(layer_info, 0);
        layer_info.push_back(name_len);
        layer_info.insert(layer_info.end(), layer.name.begin(), layer.name.begin() + name_len);
        for (size_t pad = 1 + name_len; pad < pascal_total; ++pad) {
            layer_info.push_back(0);
        }

        // Flatten this single sparse layer into 4 planar channels (R, G, B, A)
        std::vector<uint8_t> ch_blob(4 * ch_byte_len, 0);
        for (const auto& [coord, tile_ptr] : layer.tiles) {
            const uint32_t bx = static_cast<uint32_t>(coord.tx) * kTileSize;
            const uint32_t by = static_cast<uint32_t>(coord.ty) * kTileSize;
            if (bx >= width_ || by >= height_) continue;
            const uint32_t max_ly = std::min<uint32_t>(kTileSize, height_ - by);
            const uint32_t max_lx = std::min<uint32_t>(kTileSize, width_ - bx);
            for (uint32_t ly = 0; ly < max_ly; ++ly) {
                for (uint32_t lx = 0; lx < max_lx; ++lx) {
                    const size_t dst_p = static_cast<size_t>(by + ly) * width_ + (bx + lx);
                    const size_t src_p = (static_cast<size_t>(ly) * kTileSize + lx) * 4;
                    ch_blob[0 * ch_byte_len + 2 + dst_p] = tile_ptr->pixels[src_p + 0];
                    ch_blob[1 * ch_byte_len + 2 + dst_p] = tile_ptr->pixels[src_p + 1];
                    ch_blob[2 * ch_byte_len + 2 + dst_p] = tile_ptr->pixels[src_p + 2];
                    ch_blob[3 * ch_byte_len + 2 + dst_p] = tile_ptr->pixels[src_p + 3];
                }
            }
        }
        layer_channel_blobs.push_back(std::move(ch_blob));
    }
    for (const auto& blob : layer_channel_blobs) {
        layer_info.insert(layer_info.end(), blob.begin(), blob.end());
    }
    if ((layer_info.size() & 1u) != 0) {
        layer_info.push_back(0);
    }

    // Layer and Mask section length = 4 (layer_info_len) + layer_info.size() + 4 (global mask len = 0)
    write_be32(psd, static_cast<uint32_t>(4 + layer_info.size() + 4));
    write_be32(psd, static_cast<uint32_t>(layer_info.size()));
    psd.insert(psd.end(), layer_info.begin(), layer_info.end());
    write_be32(psd, 0); // Global layer mask info length

    // 5. Image Data Section (flattened RGBA planar raw, compression = 0)
    write_be16(psd, 0);
    for (int ch = 0; ch < 4; ++ch) {
        for (size_t p = 0; p < pixel_count; ++p) {
            psd.push_back(composite_rgba_[p * 4 + static_cast<size_t>(ch)]);
        }
    }

    std::ofstream out(output_psd_path_utf8, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) {
        return NLE_ERR_IO;
    }
    out.write(reinterpret_cast<const char*>(psd.data()), static_cast<std::streamsize>(psd.size()));
    return out.good() ? NLE_OK : NLE_ERR_IO;
}

NleStatus RasterDocument::import_psd(const char* input_psd_path_utf8, std::unique_ptr<RasterDocument>& out_doc) {
    out_doc.reset();
    if (!input_psd_path_utf8 || input_psd_path_utf8[0] == '\0') {
        return NLE_ERR_INVALID_ARG;
    }
    std::ifstream in(input_psd_path_utf8, std::ios::binary | std::ios::ate);
    if (!in.is_open()) {
        return NLE_ERR_IO;
    }
    const std::streamoff sz = in.tellg();
    if (sz < 26) {
        return NLE_ERR_PARSE;
    }
    std::vector<uint8_t> data(static_cast<size_t>(sz));
    in.seekg(0, std::ios::beg);
    in.read(reinterpret_cast<char*>(data.data()), sz);
    if (!in || std::memcmp(data.data(), "8BPS", 4) != 0) {
        return NLE_ERR_PARSE;
    }

    const uint16_t version = read_be16(data.data() + 4);
    const uint16_t channels = read_be16(data.data() + 12);
    const uint32_t height = read_be32(data.data() + 14);
    const uint32_t width = read_be32(data.data() + 18);
    const uint16_t depth = read_be16(data.data() + 22);
    const uint16_t color_mode = read_be16(data.data() + 24);
    if (version != 1 || depth != 8 || color_mode != 3 || channels < 3 || width == 0 || height == 0 || width > 8192 || height > 8192) {
        return NLE_ERR_UNSUPPORTED;
    }

    size_t pos = 26;
    if (pos + 4 > data.size()) return NLE_ERR_PARSE;
    const uint32_t color_mode_len = read_be32(data.data() + pos);
    pos += 4 + color_mode_len;

    if (pos + 4 > data.size()) return NLE_ERR_PARSE;
    const uint32_t img_res_len = read_be32(data.data() + pos);
    pos += 4 + img_res_len;

    if (pos + 4 > data.size()) return NLE_ERR_PARSE;
    const uint32_t layer_mask_len = read_be32(data.data() + pos);
    pos += 4;
    if (pos + layer_mask_len > data.size()) return NLE_ERR_PARSE;
    const size_t img_data_pos = pos + layer_mask_len;

    auto doc = std::make_unique<RasterDocument>(width, height);
    doc->layers_.clear();
    doc->next_layer_id_ = 1;

    // Parse flattened uncompressed Image Data section into base layer
    if (img_data_pos + 2 <= data.size()) {
        const uint16_t comp = read_be16(data.data() + img_data_pos);
        const size_t px_count = static_cast<size_t>(width) * height;
        const size_t raw_start = img_data_pos + 2;
        if (comp == 0 && raw_start + px_count * std::min<uint16_t>(channels, 4) <= data.size()) {
            const uint32_t lidx = doc->add_layer("PSD Layer");
            auto& layer = doc->layers_[lidx];
            for (uint32_t y = 0; y < height; ++y) {
                for (uint32_t x = 0; x < width; ++x) {
                    const size_t p = static_cast<size_t>(y) * width + x;
                    const uint8_t r = data[raw_start + 0 * px_count + p];
                    const uint8_t g = data[raw_start + 1 * px_count + p];
                    const uint8_t b = data[raw_start + 2 * px_count + p];
                    const uint8_t a = (channels >= 4) ? data[raw_start + 3 * px_count + p] : 255;
                    if (a == 0) continue;
                    const TileCoord tc{static_cast<int32_t>(x / kTileSize), static_cast<int32_t>(y / kTileSize)};
                    auto& tile = layer.ensure_unique_tile(tc);
                    const size_t idx = (static_cast<size_t>(y % kTileSize) * kTileSize + (x % kTileSize)) * 4;
                    tile.pixels[idx + 0] = r;
                    tile.pixels[idx + 1] = g;
                    tile.pixels[idx + 2] = b;
                    tile.pixels[idx + 3] = a;
                }
            }
        }
    }

    if (doc->layers_.empty()) {
        doc->add_layer("Imported PSD");
    }
    (void)doc->composite();
    out_doc = std::move(doc);
    return NLE_OK;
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

    // Pure C++20 binary PPM (P6) fallback when stb_image is disabled or file is PPM
    if (rgba.empty()) {
        std::ifstream in(input_path_utf8, std::ios::binary);
        if (!in.is_open()) {
            return NLE_ERR_IO;
        }
        std::string magic;
        in >> magic;
        if (magic != "P6") {
            return NLE_ERR_UNSUPPORTED;
        }
        uint32_t pw = 0, ph = 0, maxval = 0;
        in >> pw >> ph >> maxval;
        in.get(); // single whitespace separator
        if (!in.good() || pw == 0 || ph == 0 || pw > 8192 || ph > 8192 || maxval != 255) {
            return NLE_ERR_PARSE;
        }
        std::vector<uint8_t> rgb(static_cast<size_t>(pw) * ph * 3);
        in.read(reinterpret_cast<char*>(rgb.data()), static_cast<std::streamsize>(rgb.size()));
        if (static_cast<size_t>(in.gcount()) != rgb.size()) {
            return NLE_ERR_PARSE;
        }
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
    doc->layers_.clear();
    doc->next_layer_id_ = 1;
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
    doc->add_layer("Retouch Layer");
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
    if (layer_index >= layers_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    const float br = std::clamp(brightness, -1.0f, 1.0f);
    const float ct = std::clamp(contrast, -1.0f, 1.0f);
    const float sat = std::clamp(saturation, 0.0f, 2.0f);
    const float c_factor = (ct >= 0.0f) ? (1.0f + ct * 1.5f) : (1.0f + ct * 0.85f);

    push_undo_snapshot();
    auto& layer = layers_[layer_index];
    std::vector<TileCoord> coords;
    coords.reserve(layer.tiles.size());
    for (const auto& kv : layer.tiles) {
        coords.push_back(kv.first);
    }

    for (const TileCoord tc : coords) {
        auto& tile = layer.ensure_unique_tile(tc);
        for (size_t i = 0; i < kTileRgbaBytes; i += 4) {
            if (tile.pixels[i + 3] == 0) continue;
            float r = static_cast<float>(tile.pixels[i + 0]) / 255.0f;
            float g = static_cast<float>(tile.pixels[i + 1]) / 255.0f;
            float b = static_cast<float>(tile.pixels[i + 2]) / 255.0f;

            r = (r - 0.5f) * c_factor + 0.5f + br;
            g = (g - 0.5f) * c_factor + 0.5f + br;
            b = (b - 0.5f) * c_factor + 0.5f + br;

            const float luma = r * 0.2126f + g * 0.7152f + b * 0.0722f;
            r = luma + (r - luma) * sat;
            g = luma + (g - luma) * sat;
            b = luma + (b - luma) * sat;

            tile.pixels[i + 0] = static_cast<uint8_t>(std::lround(std::clamp(r, 0.0f, 1.0f) * 255.0f));
            tile.pixels[i + 1] = static_cast<uint8_t>(std::lround(std::clamp(g, 0.0f, 1.0f) * 255.0f));
            tile.pixels[i + 2] = static_cast<uint8_t>(std::lround(std::clamp(b, 0.0f, 1.0f) * 255.0f));
        }
    }
    return NLE_OK;
}

NleStatus RasterDocument::move_layer(uint32_t from_index, uint32_t to_index) {
    if (from_index >= layers_.size() || to_index >= layers_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    if (from_index == to_index) {
        return NLE_OK;
    }
    push_undo_snapshot();
    SparseLayer moved = std::move(layers_[from_index]);
    layers_.erase(layers_.begin() + static_cast<ptrdiff_t>(from_index));
    layers_.insert(layers_.begin() + static_cast<ptrdiff_t>(to_index), std::move(moved));
    return NLE_OK;
}

NleStatus RasterDocument::duplicate_layer(uint32_t layer_index, uint32_t& out_new_index) {
    if (layer_index >= layers_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    push_undo_snapshot();
    // O(tile_ptrs) shallow CoW copy: shared_ptr<RgbaTile> & shared_ptr<MaskTile> share memory until modified.
    SparseLayer copy = layers_[layer_index];
    copy.id = next_layer_id_++;
    copy.name = layers_[layer_index].name + " Copy";
    const uint32_t insert_at = layer_index + 1;
    layers_.insert(layers_.begin() + static_cast<ptrdiff_t>(insert_at), std::move(copy));
    out_new_index = insert_at;
    return NLE_OK;
}

NleStatus RasterDocument::fill_rect(
    uint32_t layer_index,
    uint32_t x,
    uint32_t y,
    uint32_t width,
    uint32_t height,
    uint8_t r,
    uint8_t g,
    uint8_t b,
    uint8_t a
) {
    if (layer_index >= layers_.size() || width == 0 || height == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    if (x >= width_ || y >= height_) {
        return NLE_OK;
    }
    const uint32_t x_end = static_cast<uint32_t>(std::min<uint64_t>(width_, static_cast<uint64_t>(x) + width));
    const uint32_t y_end = static_cast<uint32_t>(std::min<uint64_t>(height_, static_cast<uint64_t>(y) + height));
    if (x_end <= x || y_end <= y) {
        return NLE_OK;
    }

    push_undo_snapshot();
    auto& layer = layers_[layer_index];

    const uint32_t tx0 = x / kTileSize;
    const uint32_t ty0 = y / kTileSize;
    const uint32_t tx1 = (x_end - 1) / kTileSize;
    const uint32_t ty1 = (y_end - 1) / kTileSize;

    for (uint32_t ty = ty0; ty <= ty1; ++ty) {
        const uint32_t py0 = std::max(y, ty * kTileSize);
        const uint32_t py1 = std::min(y_end, (ty + 1) * kTileSize);
        for (uint32_t tx = tx0; tx <= tx1; ++tx) {
            const TileCoord tc{static_cast<int32_t>(tx), static_cast<int32_t>(ty)};
            // When clearing (a == 0), skip unallocated tiles to preserve sparsity.
            if (a == 0 && layer.tiles.find(tc) == layer.tiles.end()) {
                continue;
            }
            const uint32_t px0 = std::max(x, tx * kTileSize);
            const uint32_t px1 = std::min(x_end, (tx + 1) * kTileSize);
            auto& tile = layer.ensure_unique_tile(tc);
            for (uint32_t py = py0; py < py1; ++py) {
                const uint32_t ly = py - ty * kTileSize;
                for (uint32_t px = px0; px < px1; ++px) {
                    const uint32_t lx = px - tx * kTileSize;
                    const size_t off = (static_cast<size_t>(ly) * kTileSize + lx) * 4;
                    if (a == 0) {
                        tile.pixels[off + 0] = 0;
                        tile.pixels[off + 1] = 0;
                        tile.pixels[off + 2] = 0;
                        tile.pixels[off + 3] = 0;
                    } else {
                        tile.pixels[off + 0] = r;
                        tile.pixels[off + 1] = g;
                        tile.pixels[off + 2] = b;
                        tile.pixels[off + 3] = a;
                    }
                }
            }
        }
    }
    return NLE_OK;
}

} // namespace nle::raster
