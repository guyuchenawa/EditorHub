#include "raster/raster_filters.hpp"
#include "raster/raster_engine.hpp"
#include "processing/matting_engine.hpp"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <vector>

namespace nle::raster {

namespace {

std::vector<uint8_t> flatten_layer_rgba(const SparseLayer& layer, uint32_t w, uint32_t h) {
    std::vector<uint8_t> buf(static_cast<size_t>(w) * h * 4, 0);
    for (const auto& [coord, tile_ptr] : layer.tiles) {
        if (!tile_ptr || coord.tx < 0 || coord.ty < 0) continue;
        const uint32_t bx = static_cast<uint32_t>(coord.tx) * kTileSize;
        const uint32_t by = static_cast<uint32_t>(coord.ty) * kTileSize;
        if (bx >= w || by >= h) continue;
        const uint32_t my = std::min<uint32_t>(kTileSize, h - by);
        const uint32_t mx = std::min<uint32_t>(kTileSize, w - bx);
        for (uint32_t ly = 0; ly < my; ++ly) {
            std::memcpy(
                buf.data() + (static_cast<size_t>(by + ly) * w + bx) * 4,
                tile_ptr->pixels.data() + static_cast<size_t>(ly) * kTileSize * 4,
                static_cast<size_t>(mx) * 4
            );
        }
    }
    return buf;
}

void write_layer_rgba_clipped(
    RasterDocument& doc,
    uint32_t layer_index,
    const std::vector<uint8_t>& buf
) {
    const uint32_t w = doc.width();
    const uint32_t h = doc.height();
    auto& layer = doc.mutable_layers()[layer_index];
    const auto& sel = doc.selection();
    if (!sel.is_active()) {
        layer.tiles.clear();
    }
    for (uint32_t y = 0; y < h; ++y) {
        for (uint32_t x = 0; x < w; ++x) {
            if (sel.sample(static_cast<int32_t>(x), static_cast<int32_t>(y)) < 128) continue;
            const size_t si = (static_cast<size_t>(y) * w + x) * 4;
            if (buf[si + 3] == 0 && !sel.is_active()) continue;
            const TileCoord tc{static_cast<int32_t>(x / kTileSize), static_cast<int32_t>(y / kTileSize)};
            auto& tile = layer.ensure_unique_tile(tc);
            const size_t di = (static_cast<size_t>(y % kTileSize) * kTileSize + (x % kTileSize)) * 4;
            tile.pixels[di + 0] = buf[si + 0];
            tile.pixels[di + 1] = buf[si + 1];
            tile.pixels[di + 2] = buf[si + 2];
            tile.pixels[di + 3] = buf[si + 3];
        }
    }
    doc.mark_all_dirty();
}

void sample_bilinear(const std::vector<uint8_t>& src, uint32_t w, uint32_t h, float fx, float fy, uint8_t out[4]) {
    if (fx < 0.0f || fy < 0.0f || fx >= static_cast<float>(w) || fy >= static_cast<float>(h)) {
        out[0] = out[1] = out[2] = out[3] = 0;
        return;
    }
    const int32_t x0 = static_cast<int32_t>(std::floor(fx));
    const int32_t y0 = static_cast<int32_t>(std::floor(fy));
    const int32_t x1 = std::min<int32_t>(x0 + 1, static_cast<int32_t>(w) - 1);
    const int32_t y1 = std::min<int32_t>(y0 + 1, static_cast<int32_t>(h) - 1);
    const float tx = fx - static_cast<float>(x0);
    const float ty = fy - static_cast<float>(y0);
    const size_t i00 = (static_cast<size_t>(y0) * w + static_cast<size_t>(x0)) * 4;
    const size_t i10 = (static_cast<size_t>(y0) * w + static_cast<size_t>(x1)) * 4;
    const size_t i01 = (static_cast<size_t>(y1) * w + static_cast<size_t>(x0)) * 4;
    const size_t i11 = (static_cast<size_t>(y1) * w + static_cast<size_t>(x1)) * 4;
    for (int c = 0; c < 4; ++c) {
        const float top = src[i00 + c] + (src[i10 + c] - src[i00 + c]) * tx;
        const float bot = src[i01 + c] + (src[i11 + c] - src[i01 + c]) * tx;
        out[c] = static_cast<uint8_t>(std::clamp(std::lrint(top + (bot - top) * ty), 0L, 255L));
    }
}

std::vector<uint8_t> gaussian_blur_rgba(const std::vector<uint8_t>& src, uint32_t w, uint32_t h, float radius_px) {
    const int r = std::clamp(static_cast<int>(std::ceil(radius_px)), 1, 32);
    const float sigma = std::max(0.5f, radius_px * 0.5f);
    std::vector<float> kernel(static_cast<size_t>(2 * r + 1));
    float ksum = 0.0f;
    for (int i = -r; i <= r; ++i) {
        const float v = std::exp(-static_cast<float>(i * i) / (2.0f * sigma * sigma));
        kernel[static_cast<size_t>(i + r)] = v;
        ksum += v;
    }
    for (float& k : kernel) k /= ksum;

    std::vector<uint8_t> tmp(src.size(), 0);
    std::vector<uint8_t> dst(src.size(), 0);
    // Horizontal
    for (uint32_t y = 0; y < h; ++y) {
        for (uint32_t x = 0; x < w; ++x) {
            float acc[4]{0, 0, 0, 0};
            for (int i = -r; i <= r; ++i) {
                const uint32_t sx = static_cast<uint32_t>(std::clamp<int>(static_cast<int>(x) + i, 0, static_cast<int>(w) - 1));
                const float kw = kernel[static_cast<size_t>(i + r)];
                const size_t si = (static_cast<size_t>(y) * w + sx) * 4;
                for (int c = 0; c < 4; ++c) acc[c] += static_cast<float>(src[si + c]) * kw;
            }
            const size_t di = (static_cast<size_t>(y) * w + x) * 4;
            for (int c = 0; c < 4; ++c) tmp[di + c] = static_cast<uint8_t>(std::clamp(std::lrint(acc[c]), 0L, 255L));
        }
    }
    // Vertical
    for (uint32_t y = 0; y < h; ++y) {
        for (uint32_t x = 0; x < w; ++x) {
            float acc[4]{0, 0, 0, 0};
            for (int i = -r; i <= r; ++i) {
                const uint32_t sy = static_cast<uint32_t>(std::clamp<int>(static_cast<int>(y) + i, 0, static_cast<int>(h) - 1));
                const float kw = kernel[static_cast<size_t>(i + r)];
                const size_t si = (static_cast<size_t>(sy) * w + x) * 4;
                for (int c = 0; c < 4; ++c) acc[c] += static_cast<float>(tmp[si + c]) * kw;
            }
            const size_t di = (static_cast<size_t>(y) * w + x) * 4;
            for (int c = 0; c < 4; ++c) dst[di + c] = static_cast<uint8_t>(std::clamp(std::lrint(acc[c]), 0L, 255L));
        }
    }
    return dst;
}

} // namespace

NleStatus crop_document(RasterDocument& doc, uint32_t x, uint32_t y, uint32_t w, uint32_t h) {
    const uint32_t ow = doc.width();
    const uint32_t oh = doc.height();
    if (x >= ow || y >= oh || w < 16 || h < 16) return NLE_ERR_INVALID_ARG;
    const uint32_t cw = std::min(w, ow - x);
    const uint32_t ch = std::min(h, oh - y);
    if (cw < 16 || ch < 16) return NLE_ERR_INVALID_ARG;

    doc.push_undo_snapshot("Crop Canvas");
    for (auto& layer : doc.mutable_layers()) {
        auto old_rgba = flatten_layer_rgba(layer, ow, oh);
        layer.tiles.clear();
        for (uint32_t ny = 0; ny < ch; ++ny) {
            for (uint32_t nx = 0; nx < cw; ++nx) {
                const size_t si = (static_cast<size_t>(y + ny) * ow + (x + nx)) * 4;
                if (old_rgba[si + 3] == 0) continue;
                const TileCoord tc{static_cast<int32_t>(nx / kTileSize), static_cast<int32_t>(ny / kTileSize)};
                auto& tile = layer.ensure_unique_tile(tc);
                const size_t di = (static_cast<size_t>(ny % kTileSize) * kTileSize + (nx % kTileSize)) * 4;
                std::memcpy(&tile.pixels[di], &old_rgba[si], 4);
            }
        }
        layer.has_mask = false;
        layer.mask_tiles.clear();
    }
    doc.resize_storage(cw, ch);
    doc.mutable_selection().resize(cw, ch);
    return NLE_OK;
}

NleStatus resize_image(RasterDocument& doc, uint32_t new_w, uint32_t new_h, ResizeInterp interp) {
    (void)interp;
    if (new_w < 16 || new_h < 16 || new_w > 8192 || new_h > 8192) return NLE_ERR_INVALID_ARG;
    const uint32_t ow = doc.width();
    const uint32_t oh = doc.height();
    doc.push_undo_snapshot("Resize Image");
    const float sx = static_cast<float>(ow) / static_cast<float>(new_w);
    const float sy = static_cast<float>(oh) / static_cast<float>(new_h);

    for (auto& layer : doc.mutable_layers()) {
        auto old_rgba = flatten_layer_rgba(layer, ow, oh);
        layer.tiles.clear();
        for (uint32_t ny = 0; ny < new_h; ++ny) {
            for (uint32_t nx = 0; nx < new_w; ++nx) {
                uint8_t px[4]{};
                sample_bilinear(old_rgba, ow, oh, (static_cast<float>(nx) + 0.5f) * sx - 0.5f, (static_cast<float>(ny) + 0.5f) * sy - 0.5f, px);
                if (px[3] == 0) continue;
                const TileCoord tc{static_cast<int32_t>(nx / kTileSize), static_cast<int32_t>(ny / kTileSize)};
                auto& tile = layer.ensure_unique_tile(tc);
                const size_t di = (static_cast<size_t>(ny % kTileSize) * kTileSize + (nx % kTileSize)) * 4;
                std::memcpy(&tile.pixels[di], px, 4);
            }
        }
    }
    doc.resize_storage(new_w, new_h);
    doc.mutable_selection().resize(new_w, new_h);
    return NLE_OK;
}

NleStatus resize_canvas(RasterDocument& doc, uint32_t new_w, uint32_t new_h, uint32_t anchor_x, uint32_t anchor_y) {
    if (new_w < 16 || new_h < 16 || new_w > 8192 || new_h > 8192) return NLE_ERR_INVALID_ARG;
    const uint32_t ow = doc.width();
    const uint32_t oh = doc.height();
    const int32_t off_x = (anchor_x == 0) ? 0 : ((anchor_x == 1) ? static_cast<int32_t>(new_w - ow) / 2 : static_cast<int32_t>(new_w - ow));
    const int32_t off_y = (anchor_y == 0) ? 0 : ((anchor_y == 1) ? static_cast<int32_t>(new_h - oh) / 2 : static_cast<int32_t>(new_h - oh));

    doc.push_undo_snapshot("Resize Canvas");
    for (auto& layer : doc.mutable_layers()) {
        auto old_rgba = flatten_layer_rgba(layer, ow, oh);
        layer.tiles.clear();
        for (uint32_t oy = 0; oy < oh; ++oy) {
            const int32_t ny = static_cast<int32_t>(oy) + off_y;
            if (ny < 0 || static_cast<uint32_t>(ny) >= new_h) continue;
            for (uint32_t ox = 0; ox < ow; ++ox) {
                const int32_t nx = static_cast<int32_t>(ox) + off_x;
                if (nx < 0 || static_cast<uint32_t>(nx) >= new_w) continue;
                const size_t si = (static_cast<size_t>(oy) * ow + ox) * 4;
                if (old_rgba[si + 3] == 0) continue;
                const TileCoord tc{nx / static_cast<int32_t>(kTileSize), ny / static_cast<int32_t>(kTileSize)};
                auto& tile = layer.ensure_unique_tile(tc);
                const size_t di = (static_cast<size_t>(static_cast<uint32_t>(ny) % kTileSize) * kTileSize +
                                   (static_cast<uint32_t>(nx) % kTileSize)) * 4;
                std::memcpy(&tile.pixels[di], &old_rgba[si], 4);
            }
        }
    }
    doc.resize_storage(new_w, new_h);
    doc.mutable_selection().resize(new_w, new_h);
    return NLE_OK;
}

NleStatus transform_layer(
    RasterDocument& doc,
    uint32_t layer_index,
    float dx, float dy,
    float scale_x, float scale_y,
    float angle_deg,
    bool flip_h, bool flip_v
) {
    if (layer_index >= doc.layer_count() || std::abs(scale_x) < 0.05f || std::abs(scale_y) < 0.05f) {
        return NLE_ERR_INVALID_ARG;
    }
    if (doc.layers()[layer_index].lock_all || doc.layers()[layer_index].lock_position) return NLE_OK;

    doc.push_undo_snapshot("Free Transform");
    const uint32_t w = doc.width();
    const uint32_t h = doc.height();
    auto src = flatten_layer_rgba(doc.layers()[layer_index], w, h);
    std::vector<uint8_t> dst(src.size(), 0);

    const float cx = static_cast<float>(w) * 0.5f;
    const float cy = static_cast<float>(h) * 0.5f;
    const float rad = -angle_deg * 0.0174532925f;
    const float cs = std::cos(rad);
    const float sn = std::sin(rad);

    for (uint32_t y = 0; y < h; ++y) {
        for (uint32_t x = 0; x < w; ++x) {
            const float px = static_cast<float>(x) - cx - dx;
            const float py = static_cast<float>(y) - cy - dy;
            const float rx = (px * cs - py * sn) / scale_x;
            const float ry = (px * sn + py * cs) / scale_y;
            float sx = rx + cx;
            float sy = ry + cy;
            if (flip_h) sx = static_cast<float>(w - 1) - sx;
            if (flip_v) sy = static_cast<float>(h - 1) - sy;
            uint8_t out[4]{};
            sample_bilinear(src, w, h, sx, sy, out);
            std::memcpy(&dst[(static_cast<size_t>(y) * w + x) * 4], out, 4);
        }
    }
    write_layer_rgba_clipped(doc, layer_index, dst);
    return NLE_OK;
}

NleStatus filter_gaussian_blur(RasterDocument& doc, uint32_t layer_index, float radius_px) {
    if (layer_index >= doc.layer_count() || radius_px < 0.1f) return NLE_ERR_INVALID_ARG;
    doc.push_undo_snapshot("Gaussian Blur");
    auto src = flatten_layer_rgba(doc.layers()[layer_index], doc.width(), doc.height());
    auto dst = gaussian_blur_rgba(src, doc.width(), doc.height(), radius_px);
    write_layer_rgba_clipped(doc, layer_index, dst);
    return NLE_OK;
}

NleStatus filter_motion_blur(RasterDocument& doc, uint32_t layer_index, float angle_deg, float distance_px) {
    if (layer_index >= doc.layer_count() || distance_px < 1.0f) return NLE_ERR_INVALID_ARG;
    doc.push_undo_snapshot("Motion Blur");
    const uint32_t w = doc.width();
    const uint32_t h = doc.height();
    auto src = flatten_layer_rgba(doc.layers()[layer_index], w, h);
    std::vector<uint8_t> dst(src.size(), 0);
    const int steps = std::clamp(static_cast<int>(std::ceil(distance_px)), 1, 32);
    const float rad = angle_deg * 0.0174532925f;
    const float vx = std::cos(rad);
    const float vy = std::sin(rad);
    for (uint32_t y = 0; y < h; ++y) {
        for (uint32_t x = 0; x < w; ++x) {
            float acc[4]{0, 0, 0, 0};
            for (int s = -steps / 2; s <= steps / 2; ++s) {
                const uint32_t sx = static_cast<uint32_t>(std::clamp<int>(static_cast<int>(std::lrint(x + vx * s)), 0, static_cast<int>(w) - 1));
                const uint32_t sy = static_cast<uint32_t>(std::clamp<int>(static_cast<int>(std::lrint(y + vy * s)), 0, static_cast<int>(h) - 1));
                const size_t si = (static_cast<size_t>(sy) * w + sx) * 4;
                for (int c = 0; c < 4; ++c) acc[c] += src[si + c];
            }
            const float inv = 1.0f / static_cast<float>((steps / 2) * 2 + 1);
            const size_t di = (static_cast<size_t>(y) * w + x) * 4;
            for (int c = 0; c < 4; ++c) dst[di + c] = static_cast<uint8_t>(std::clamp(std::lrint(acc[c] * inv), 0L, 255L));
        }
    }
    write_layer_rgba_clipped(doc, layer_index, dst);
    return NLE_OK;
}

NleStatus filter_usm_sharpen(RasterDocument& doc, uint32_t layer_index, float amount, float radius_px, float threshold) {
    if (layer_index >= doc.layer_count()) return NLE_ERR_INVALID_ARG;
    doc.push_undo_snapshot("Unsharp Mask");
    auto src = flatten_layer_rgba(doc.layers()[layer_index], doc.width(), doc.height());
    auto blurred = gaussian_blur_rgba(src, doc.width(), doc.height(), std::max(0.5f, radius_px));
    std::vector<uint8_t> dst = src;
    for (size_t i = 0; i < src.size(); i += 4) {
        for (int c = 0; c < 3; ++c) {
            const float diff = static_cast<float>(src[i + c]) - static_cast<float>(blurred[i + c]);
            if (std::abs(diff) >= threshold) {
                dst[i + c] = static_cast<uint8_t>(std::clamp(std::lrint(src[i + c] + diff * amount), 0L, 255L));
            }
        }
    }
    write_layer_rgba_clipped(doc, layer_index, dst);
    return NLE_OK;
}

NleStatus filter_high_pass(RasterDocument& doc, uint32_t layer_index, float radius_px) {
    if (layer_index >= doc.layer_count()) return NLE_ERR_INVALID_ARG;
    doc.push_undo_snapshot("High Pass");
    auto src = flatten_layer_rgba(doc.layers()[layer_index], doc.width(), doc.height());
    auto blurred = gaussian_blur_rgba(src, doc.width(), doc.height(), std::max(0.5f, radius_px));
    std::vector<uint8_t> dst = src;
    for (size_t i = 0; i < src.size(); i += 4) {
        for (int c = 0; c < 3; ++c) {
            const int hp = 128 + static_cast<int>(src[i + c]) - static_cast<int>(blurred[i + c]);
            dst[i + c] = static_cast<uint8_t>(std::clamp(hp, 0, 255));
        }
    }
    write_layer_rgba_clipped(doc, layer_index, dst);
    return NLE_OK;
}

NleStatus filter_denoise(RasterDocument& doc, uint32_t layer_index, float strength) {
    if (layer_index >= doc.layer_count()) return NLE_ERR_INVALID_ARG;
    doc.push_undo_snapshot("Denoise");
    auto src = flatten_layer_rgba(doc.layers()[layer_index], doc.width(), doc.height());
    auto blurred = gaussian_blur_rgba(src, doc.width(), doc.height(), 1.5f);
    const float k = std::clamp(strength, 0.0f, 1.0f);
    std::vector<uint8_t> dst = src;
    for (size_t i = 0; i < src.size(); i += 4) {
        for (int c = 0; c < 3; ++c) {
            dst[i + c] = static_cast<uint8_t>(std::lrint(src[i + c] * (1.0f - k) + blurred[i + c] * k));
        }
    }
    write_layer_rgba_clipped(doc, layer_index, dst);
    return NLE_OK;
}

NleStatus filter_vignette(RasterDocument& doc, uint32_t layer_index, float amount, float midpoint) {
    if (layer_index >= doc.layer_count()) return NLE_ERR_INVALID_ARG;
    doc.push_undo_snapshot("Vignette");
    const uint32_t w = doc.width();
    const uint32_t h = doc.height();
    auto dst = flatten_layer_rgba(doc.layers()[layer_index], w, h);
    const float cx = static_cast<float>(w) * 0.5f;
    const float cy = static_cast<float>(h) * 0.5f;
    const float max_r = std::max(1.0f, std::hypot(cx, cy));
    const float mp = std::clamp(midpoint, 0.1f, 0.95f);
    const float amt = std::clamp(amount, -1.0f, 1.0f);
    for (uint32_t y = 0; y < h; ++y) {
        for (uint32_t x = 0; x < w; ++x) {
            const float d = std::hypot(static_cast<float>(x) - cx, static_cast<float>(y) - cy) / max_r;
            const float f = std::max(0.0f, (d - mp) / std::max(0.05f, 1.0f - mp));
            const float mul = std::clamp(1.0f - amt * f * f, 0.0f, 2.0f);
            const size_t i = (static_cast<size_t>(y) * w + x) * 4;
            for (int c = 0; c < 3; ++c) {
                dst[i + c] = static_cast<uint8_t>(std::clamp(std::lrint(dst[i + c] * mul), 0L, 255L));
            }
        }
    }
    write_layer_rgba_clipped(doc, layer_index, dst);
    return NLE_OK;
}

NleStatus auto_subject_mask(RasterDocument& doc, uint32_t layer_index, float tolerance, float feather_px) {
    if (layer_index >= doc.layer_count()) return NLE_ERR_INVALID_ARG;
    doc.push_undo_snapshot("Subject Cutout Mask");
    const uint32_t w = doc.width();
    const uint32_t h = doc.height();
    auto rgba = flatten_layer_rgba(doc.layers()[layer_index], w, h);
    std::vector<uint8_t> mask(static_cast<size_t>(w) * h, 255);
    NleSmartMatteParams params{};
    params.threshold = std::clamp(tolerance, 0.05f, 1.0f);
    params.softness = std::clamp(feather_px, 0.0f, 16.0f);
    const NleStatus st = nle::processing::compute_smart_matte_rgba8(rgba.data(), w, h, nullptr, params, mask.data());
    if (st != NLE_OK) return st;

    auto& layer = doc.mutable_layers()[layer_index];
    layer.has_mask = true;
    layer.mask_tiles.clear();
    for (uint32_t y = 0; y < h; ++y) {
        for (uint32_t x = 0; x < w; ++x) {
            const uint8_t m = mask[static_cast<size_t>(y) * w + x];
            if (m == 255) continue;
            const TileCoord tc{static_cast<int32_t>(x / kTileSize), static_cast<int32_t>(y / kTileSize)};
            auto& mtile = layer.ensure_unique_mask_tile(tc, 255);
            mtile.alpha[static_cast<size_t>(y % kTileSize) * kTileSize + (x % kTileSize)] = m;
        }
    }
    doc.mark_all_dirty();
    return NLE_OK;
}

} // namespace nle::raster
