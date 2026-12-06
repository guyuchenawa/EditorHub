#include "raster/brush_engine.hpp"
#include "raster/raster_engine.hpp"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <queue>

namespace nle::raster {

namespace {

inline float catmull_rom(float p0, float p1, float p2, float p3, float t) noexcept {
    const float t2 = t * t;
    const float t3 = t2 * t;
    return 0.5f * ((2.0f * p1) +
                   (-p0 + p2) * t +
                   (2.0f * p0 - 5.0f * p1 + 4.0f * p2 - p3) * t2 +
                   (-p0 + 3.0f * p1 - 3.0f * p2 + p3) * t3);
}

inline void read_layer_pixel(
    const SparseLayer& layer,
    int32_t x,
    int32_t y,
    uint32_t doc_w,
    uint32_t doc_h,
    uint8_t out_rgba[4]
) noexcept {
    if (x < 0 || y < 0 || static_cast<uint32_t>(x) >= doc_w || static_cast<uint32_t>(y) >= doc_h) {
        out_rgba[0] = out_rgba[1] = out_rgba[2] = out_rgba[3] = 0;
        return;
    }
    const TileCoord tc{x / static_cast<int32_t>(kTileSize), y / static_cast<int32_t>(kTileSize)};
    auto it = layer.tiles.find(tc);
    if (it == layer.tiles.end()) {
        out_rgba[0] = out_rgba[1] = out_rgba[2] = out_rgba[3] = 0;
        return;
    }
    const size_t idx = (static_cast<size_t>(y % static_cast<int32_t>(kTileSize)) * kTileSize +
                        static_cast<size_t>(x % static_cast<int32_t>(kTileSize))) * 4;
    out_rgba[0] = it->second->pixels[idx + 0];
    out_rgba[1] = it->second->pixels[idx + 1];
    out_rgba[2] = it->second->pixels[idx + 2];
    out_rgba[3] = it->second->pixels[idx + 3];
}

void stamp_dab(
    RasterDocument& doc,
    StrokeSession& sess,
    float cx,
    float cy,
    float pressure
) {
    if (sess.layer_index >= doc.layer_count()) return;
    auto& layer = doc.mutable_layers()[sess.layer_index];
    if (layer.lock_all) return;

    const auto& p = sess.params;
    const float radius = std::clamp(p.size_px * 0.5f * std::clamp(pressure, 0.1f, 1.5f), 0.5f, 256.0f);
    const float inv_round = 1.0f / std::clamp(p.roundness, 0.1f, 1.0f);
    const float hardness = (p.tool == RasterToolKind::Pencil) ? 1.0f : std::clamp(p.hardness, 0.0f, 1.0f);
    const float strength = std::clamp(p.flow, 0.01f, 1.0f) * std::clamp(p.opacity, 0.01f, 1.0f) *
                           (static_cast<float>(p.a) / 255.0f);

    const uint32_t w = doc.width();
    const uint32_t h = doc.height();
    const int32_t min_x = std::max<int32_t>(0, static_cast<int32_t>(std::floor(cx - radius)));
    const int32_t max_x = std::min<int32_t>(static_cast<int32_t>(w) - 1, static_cast<int32_t>(std::ceil(cx + radius)));
    const int32_t min_y = std::max<int32_t>(0, static_cast<int32_t>(std::floor(cy - radius)));
    const int32_t max_y = std::min<int32_t>(static_cast<int32_t>(h) - 1, static_cast<int32_t>(std::ceil(cy + radius)));
    if (min_x > max_x || min_y > max_y) return;

    doc.mark_dirty(min_x, min_y, max_x + 1, max_y + 1);
    const auto& sel = doc.selection();

    // For Spot Healing, compute average clean ring color around (1.15*r .. 1.6*r)
    float heal_r = 0.0f, heal_g = 0.0f, heal_b = 0.0f;
    if (p.tool == RasterToolKind::SpotHealing && !p.paint_mask) {
        float wsum = 0.0f;
        const float r_in = radius * 1.15f;
        const float r_out = radius * 1.65f;
        for (int a = 0; a < 16; ++a) {
            const float ang = static_cast<float>(a) * 0.392699f;
            const int32_t sx = static_cast<int32_t>(std::lrint(cx + std::cos(ang) * ((r_in + r_out) * 0.5f)));
            const int32_t sy = static_cast<int32_t>(std::lrint(cy + std::sin(ang) * ((r_in + r_out) * 0.5f)));
            uint8_t px[4]{};
            read_layer_pixel(layer, sx, sy, w, h, px);
            if (px[3] > 0) {
                heal_r += static_cast<float>(px[0]) / 255.0f;
                heal_g += static_cast<float>(px[1]) / 255.0f;
                heal_b += static_cast<float>(px[2]) / 255.0f;
                wsum += 1.0f;
            }
        }
        if (wsum > 0.0f) {
            heal_r /= wsum;
            heal_g /= wsum;
            heal_b /= wsum;
        }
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

            if (p.paint_mask) {
                auto& mtile = layer.ensure_unique_mask_tile(TileCoord{tx, ty});
                const float target_m = (p.tool == RasterToolKind::Eraser) ? 0.0f : 1.0f;
                for (int32_t y = y_lo; y <= y_hi; ++y) {
                    for (int32_t x = x_lo; x <= x_hi; ++x) {
                        const float sel_w = static_cast<float>(sel.sample(x, y)) / 255.0f;
                        if (sel_w <= 1e-4f) continue;
                        const float d = std::hypot(static_cast<float>(x) - cx, (static_cast<float>(y) - cy) * inv_round) / radius;
                        if (d >= 1.0f) continue;
                        const float edge = (d <= hardness) ? 1.0f : (1.0f - (d - hardness) / std::max(0.001f, 1.0f - hardness));
                        const float w_dab = edge * strength * sel_w;
                        const size_t idx = static_cast<size_t>(y - tile_y0) * kTileSize + static_cast<size_t>(x - tile_x0);
                        const float cur = static_cast<float>(mtile.alpha[idx]) / 255.0f;
                        mtile.alpha[idx] = static_cast<uint8_t>(std::clamp(std::lrint((cur + (target_m - cur) * w_dab) * 255.0f), 0L, 255L));
                    }
                }
                continue;
            }

            auto& tile = layer.ensure_unique_tile(TileCoord{tx, ty});
            for (int32_t y = y_lo; y <= y_hi; ++y) {
                for (int32_t x = x_lo; x <= x_hi; ++x) {
                    const float sel_w = static_cast<float>(sel.sample(x, y)) / 255.0f;
                    if (sel_w <= 1e-4f) continue;
                    const float d = std::hypot(static_cast<float>(x) - cx, (static_cast<float>(y) - cy) * inv_round) / radius;
                    if (d >= 1.0f) continue;

                    const float edge = (p.tool == RasterToolKind::Pencil)
                                           ? 1.0f
                                           : ((d <= hardness) ? 1.0f : (1.0f - (d - hardness) / std::max(0.001f, 1.0f - hardness)));
                    const float sa = edge * strength * sel_w;
                    const size_t idx = (static_cast<size_t>(y - tile_y0) * kTileSize + static_cast<size_t>(x - tile_x0)) * 4;

                    if (p.tool == RasterToolKind::Eraser) {
                        const float da = static_cast<float>(tile.pixels[idx + 3]) / 255.0f;
                        tile.pixels[idx + 3] = static_cast<uint8_t>(std::clamp(std::lrint(da * (1.0f - sa) * 255.0f), 0L, 255L));
                        continue;
                    }

                    float sr = static_cast<float>(p.r) / 255.0f;
                    float sg = static_cast<float>(p.g) / 255.0f;
                    float sb = static_cast<float>(p.b) / 255.0f;
                    float src_a = sa;

                    if (p.tool == RasterToolKind::CloneStamp) {
                        const int32_t sx = p.clone_aligned
                                               ? static_cast<int32_t>(std::lrint(static_cast<float>(x) - sess.start_x + p.clone_src_x))
                                               : static_cast<int32_t>(std::lrint(p.clone_src_x));
                        const int32_t sy = p.clone_aligned
                                               ? static_cast<int32_t>(std::lrint(static_cast<float>(y) - sess.start_y + p.clone_src_y))
                                               : static_cast<int32_t>(std::lrint(p.clone_src_y));
                        if (sx < 0 || sy < 0 || static_cast<uint32_t>(sx) >= w || static_cast<uint32_t>(sy) >= h) {
                            continue;
                        }
                        if (!sess.clone_snapshot.empty()) {
                            const size_t cidx = (static_cast<size_t>(sy) * w + static_cast<size_t>(sx)) * 4;
                            if (sess.clone_snapshot[cidx + 3] == 0) continue;
                            sr = static_cast<float>(sess.clone_snapshot[cidx + 0]) / 255.0f;
                            sg = static_cast<float>(sess.clone_snapshot[cidx + 1]) / 255.0f;
                            sb = static_cast<float>(sess.clone_snapshot[cidx + 2]) / 255.0f;
                            src_a *= static_cast<float>(sess.clone_snapshot[cidx + 3]) / 255.0f;
                        }
                    } else if (p.tool == RasterToolKind::SpotHealing) {
                        sr = heal_r;
                        sg = heal_g;
                        sb = heal_b;
                    }

                    const float da = static_cast<float>(tile.pixels[idx + 3]) / 255.0f;
                    if (layer.lock_transparent && da <= 1e-4f) continue;
                    const float out_a = layer.lock_transparent ? da : (src_a + da * (1.0f - src_a));
                    if (out_a > 1e-5f) {
                        const float dr = static_cast<float>(tile.pixels[idx + 0]) / 255.0f;
                        const float dg = static_cast<float>(tile.pixels[idx + 1]) / 255.0f;
                        const float db = static_cast<float>(tile.pixels[idx + 2]) / 255.0f;
                        const float out_r = (sr * src_a + dr * da * (1.0f - src_a)) / out_a;
                        const float out_g = (sg * src_a + dg * da * (1.0f - src_a)) / out_a;
                        const float out_b = (sb * src_a + db * da * (1.0f - src_a)) / out_a;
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

void stamp_curve_segment(
    RasterDocument& doc,
    StrokeSession& sess,
    const StrokePoint& p0,
    const StrokePoint& p1,
    const StrokePoint& p2,
    const StrokePoint& p3
) {
    const float dist = std::hypot(p2.x - p1.x, p2.y - p1.y);
    const float spacing_px = std::max(1.0f, (sess.params.size_px * 0.5f) * std::clamp(sess.params.spacing, 0.05f, 1.0f));
    const int steps = std::max(1, static_cast<int>(std::ceil(dist / spacing_px)));
    for (int i = 1; i <= steps; ++i) {
        const float t = static_cast<float>(i) / static_cast<float>(steps);
        const float x = catmull_rom(p0.x, p1.x, p2.x, p3.x, t);
        const float y = catmull_rom(p0.y, p1.y, p2.y, p3.y, t);
        const float pr = p1.pressure + (p2.pressure - p1.pressure) * t;
        stamp_dab(doc, sess, x, y, pr);
    }
}

} // namespace

NleStatus stroke_begin(
    RasterDocument& doc,
    uint32_t layer_index,
    float x,
    float y,
    const ToolParams& params
) {
    if (layer_index >= doc.layer_count() || !std::isfinite(x) || !std::isfinite(y)) {
        return NLE_ERR_INVALID_ARG;
    }

    const char* label = "Brush Stroke";
    switch (params.tool) {
        case RasterToolKind::Pencil: label = "Pencil Stroke"; break;
        case RasterToolKind::Eraser: label = "Eraser"; break;
        case RasterToolKind::CloneStamp: label = "Clone Stamp"; break;
        case RasterToolKind::SpotHealing: label = "Spot Healing"; break;
        default: break;
    }
    doc.push_undo_snapshot(label);

    auto& sess = doc.mutable_stroke_session();
    sess = StrokeSession{};
    sess.active = true;
    sess.layer_index = layer_index;
    sess.params = params;
    sess.start_x = x;
    sess.start_y = y;
    sess.pts.push_back(StrokePoint{x, y, params.pressure});

    if (params.tool == RasterToolKind::CloneStamp) {
        (void)doc.composite();
        const uint8_t* comp = doc.composite_rgba_data();
        const size_t len = doc.composite_rgba_len();
        if (comp && len > 0) {
            sess.clone_snapshot.assign(comp, comp + len);
        }
    }

    stamp_dab(doc, sess, x, y, params.pressure);
    return NLE_OK;
}

NleStatus stroke_move(
    RasterDocument& doc,
    float x,
    float y,
    float pressure
) {
    auto& sess = doc.mutable_stroke_session();
    if (!sess.active || !std::isfinite(x) || !std::isfinite(y)) {
        return NLE_ERR_INVALID_ARG;
    }
    const StrokePoint pt{x, y, std::clamp(pressure, 0.1f, 1.5f)};
    sess.pts.push_back(pt);
    const size_t n = sess.pts.size();
    if (n == 2) {
        stamp_curve_segment(doc, sess, sess.pts[0], sess.pts[0], sess.pts[1], sess.pts[1]);
    } else if (n >= 3) {
        const StrokePoint& p0 = sess.pts[n - 3];
        const StrokePoint& p1 = sess.pts[n - 2];
        const StrokePoint& p2 = sess.pts[n - 1];
        const StrokePoint& prev = (n >= 4) ? sess.pts[n - 4] : p0;
        stamp_curve_segment(doc, sess, prev, p0, p1, p2);
    }
    return NLE_OK;
}

NleStatus stroke_end(RasterDocument& doc) {
    auto& sess = doc.mutable_stroke_session();
    if (!sess.active) return NLE_OK;
    sess.active = false;
    sess.pts.clear();
    sess.clone_snapshot.clear();
    return NLE_OK;
}

NleStatus flood_fill(
    RasterDocument& doc,
    uint32_t layer_index,
    uint32_t x,
    uint32_t y,
    uint8_t r,
    uint8_t g,
    uint8_t b,
    uint8_t a,
    uint8_t tolerance,
    bool contiguous
) {
    const uint32_t w = doc.width();
    const uint32_t h = doc.height();
    if (layer_index >= doc.layer_count() || x >= w || y >= h) return NLE_ERR_INVALID_ARG;
    if (doc.layers()[layer_index].lock_all) return NLE_OK;

    doc.push_undo_snapshot("Flood Fill");
    auto& layer = doc.mutable_layers()[layer_index];
    const auto& sel = doc.selection();

    uint8_t seed[4]{};
    read_layer_pixel(layer, static_cast<int32_t>(x), static_cast<int32_t>(y), w, h, seed);
    const int tol = static_cast<int>(tolerance);

    auto match = [&](uint32_t px, uint32_t py) -> bool {
        if (sel.sample(static_cast<int32_t>(px), static_cast<int32_t>(py)) < 128) return false;
        uint8_t c[4]{};
        read_layer_pixel(layer, static_cast<int32_t>(px), static_cast<int32_t>(py), w, h, c);
        return std::abs(static_cast<int>(c[0]) - static_cast<int>(seed[0])) <= tol &&
               std::abs(static_cast<int>(c[1]) - static_cast<int>(seed[1])) <= tol &&
               std::abs(static_cast<int>(c[2]) - static_cast<int>(seed[2])) <= tol &&
               std::abs(static_cast<int>(c[3]) - static_cast<int>(seed[3])) <= tol;
    };

    auto write_px = [&](uint32_t px, uint32_t py) {
        const TileCoord tc{static_cast<int32_t>(px / kTileSize), static_cast<int32_t>(py / kTileSize)};
        auto& tile = layer.ensure_unique_tile(tc);
        const size_t idx = (static_cast<size_t>(py % kTileSize) * kTileSize + (px % kTileSize)) * 4;
        tile.pixels[idx + 0] = r;
        tile.pixels[idx + 1] = g;
        tile.pixels[idx + 2] = b;
        tile.pixels[idx + 3] = a;
    };

    if (!contiguous) {
        for (uint32_t py = 0; py < h; ++py) {
            for (uint32_t px = 0; px < w; ++px) {
                if (match(px, py)) write_px(px, py);
            }
        }
    } else {
        std::vector<uint8_t> visited(static_cast<size_t>(w) * h, 0);
        std::queue<uint32_t> q;
        visited[static_cast<size_t>(y) * w + x] = 1;
        q.push(y * w + x);
        while (!q.empty()) {
            const uint32_t cur = q.front();
            q.pop();
            const uint32_t cx = cur % w;
            const uint32_t cy = cur / w;
            write_px(cx, cy);
            const uint32_t nbrs[4][2] = {
                {cx > 0 ? cx - 1 : cx, cy},
                {cx + 1 < w ? cx + 1 : cx, cy},
                {cx, cy > 0 ? cy - 1 : cy},
                {cx, cy + 1 < h ? cy + 1 : cy},
            };
            for (const auto& nb : nbrs) {
                const size_t ni = static_cast<size_t>(nb[1]) * w + nb[0];
                if (!visited[ni] && match(nb[0], nb[1])) {
                    visited[ni] = 1;
                    q.push(static_cast<uint32_t>(ni));
                }
            }
        }
    }
    doc.mark_all_dirty();
    return NLE_OK;
}

NleStatus apply_gradient(
    RasterDocument& doc,
    uint32_t layer_index,
    float x0, float y0, float x1, float y1,
    uint8_t r0, uint8_t g0, uint8_t b0, uint8_t a0,
    uint8_t r1, uint8_t g1, uint8_t b1, uint8_t a1,
    bool radial
) {
    if (layer_index >= doc.layer_count()) return NLE_ERR_INVALID_ARG;
    if (doc.layers()[layer_index].lock_all) return NLE_OK;

    doc.push_undo_snapshot("Gradient");
    auto& layer = doc.mutable_layers()[layer_index];
    const auto& sel = doc.selection();
    const uint32_t w = doc.width();
    const uint32_t h = doc.height();
    const float dx = x1 - x0;
    const float dy = y1 - y0;
    const float len_sq = std::max(1.0f, dx * dx + dy * dy);
    const float dist = std::sqrt(len_sq);

    const int32_t tiles_x = static_cast<int32_t>((w + kTileSize - 1) / kTileSize);
    const int32_t tiles_y = static_cast<int32_t>((h + kTileSize - 1) / kTileSize);
    for (int32_t ty = 0; ty < tiles_y; ++ty) {
        for (int32_t tx = 0; tx < tiles_x; ++tx) {
            auto& tile = layer.ensure_unique_tile(TileCoord{tx, ty});
            const uint32_t bx = static_cast<uint32_t>(tx) * kTileSize;
            const uint32_t by = static_cast<uint32_t>(ty) * kTileSize;
            const uint32_t my = std::min<uint32_t>(kTileSize, h - by);
            const uint32_t mx = std::min<uint32_t>(kTileSize, w - bx);
            for (uint32_t ly = 0; ly < my; ++ly) {
                for (uint32_t lx = 0; lx < mx; ++lx) {
                    const uint32_t px = bx + lx;
                    const uint32_t py = by + ly;
                    if (sel.sample(static_cast<int32_t>(px), static_cast<int32_t>(py)) < 128) continue;
                    const float t = radial
                                        ? std::clamp(std::hypot(static_cast<float>(px) - x0, static_cast<float>(py) - y0) / dist, 0.0f, 1.0f)
                                        : std::clamp(((static_cast<float>(px) - x0) * dx + (static_cast<float>(py) - y0) * dy) / len_sq, 0.0f, 1.0f);
                    const size_t idx = (static_cast<size_t>(ly) * kTileSize + lx) * 4;
                    tile.pixels[idx + 0] = static_cast<uint8_t>(std::lrint(r0 + (r1 - r0) * t));
                    tile.pixels[idx + 1] = static_cast<uint8_t>(std::lrint(g0 + (g1 - g0) * t));
                    tile.pixels[idx + 2] = static_cast<uint8_t>(std::lrint(b0 + (b1 - b0) * t));
                    tile.pixels[idx + 3] = static_cast<uint8_t>(std::lrint(a0 + (a1 - a0) * t));
                }
            }
        }
    }
    doc.mark_all_dirty();
    return NLE_OK;
}

NleStatus sample_eyedropper(
    const RasterDocument& doc,
    uint32_t x,
    uint32_t y,
    uint32_t sample_size_1_3_5,
    uint8_t out_rgba[4]
) {
    if (!out_rgba || x >= doc.width() || y >= doc.height()) return NLE_ERR_INVALID_ARG;
    const uint8_t* comp = doc.composite_rgba_data();
    if (!comp || doc.composite_rgba_len() < static_cast<size_t>(doc.width()) * doc.height() * 4) {
        return NLE_ERR_INTERNAL;
    }
    const int half = (sample_size_1_3_5 >= 5) ? 2 : ((sample_size_1_3_5 >= 3) ? 1 : 0);
    uint32_t sr = 0, sg = 0, sb = 0, sa = 0, cnt = 0;
    for (int dy = -half; dy <= half; ++dy) {
        for (int dx = -half; dx <= half; ++dx) {
            const int32_t px = std::clamp<int32_t>(static_cast<int32_t>(x) + dx, 0, static_cast<int32_t>(doc.width()) - 1);
            const int32_t py = std::clamp<int32_t>(static_cast<int32_t>(y) + dy, 0, static_cast<int32_t>(doc.height()) - 1);
            const size_t idx = (static_cast<size_t>(py) * doc.width() + static_cast<size_t>(px)) * 4;
            sr += comp[idx + 0];
            sg += comp[idx + 1];
            sb += comp[idx + 2];
            sa += comp[idx + 3];
            ++cnt;
        }
    }
    out_rgba[0] = static_cast<uint8_t>(sr / cnt);
    out_rgba[1] = static_cast<uint8_t>(sg / cnt);
    out_rgba[2] = static_cast<uint8_t>(sb / cnt);
    out_rgba[3] = static_cast<uint8_t>(sa / cnt);
    return NLE_OK;
}

} // namespace nle::raster
