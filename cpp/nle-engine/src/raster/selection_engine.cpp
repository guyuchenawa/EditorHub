#include "raster/selection_engine.hpp"

#include <algorithm>
#include <cmath>
#include <queue>

namespace nle::raster {

void SelectionMask::resize(uint32_t w, uint32_t h) {
    width_ = w;
    height_ = h;
    clear();
}

void SelectionMask::clear() noexcept {
    active_ = false;
    mask_.clear();
}

void SelectionMask::ensure_allocated() {
    const size_t n = static_cast<size_t>(width_) * height_;
    if (mask_.size() != n) {
        mask_.assign(n, 0);
    }
}

uint8_t SelectionMask::sample(int32_t x, int32_t y) const noexcept {
    if (!active_) return 255;
    if (x < 0 || y < 0 || static_cast<uint32_t>(x) >= width_ || static_cast<uint32_t>(y) >= height_) {
        return 0;
    }
    return mask_[static_cast<size_t>(y) * width_ + static_cast<size_t>(x)];
}

void SelectionMask::recompute_active() {
    for (uint8_t v : mask_) {
        if (v > 0) {
            active_ = true;
            return;
        }
    }
    clear();
}

void SelectionMask::apply_op_mask(const std::vector<uint8_t>& shape, SelectionOp op) {
    if (width_ == 0 || height_ == 0 || shape.size() != static_cast<size_t>(width_) * height_) {
        return;
    }
    ensure_allocated();
    const size_t n = mask_.size();
    switch (op) {
        case SelectionOp::Replace:
            mask_ = shape;
            break;
        case SelectionOp::Add:
            for (size_t i = 0; i < n; ++i) mask_[i] = std::max(mask_[i], shape[i]);
            break;
        case SelectionOp::Subtract:
            if (!active_) return;
            for (size_t i = 0; i < n; ++i) {
                mask_[i] = static_cast<uint8_t>(std::max<int>(0, static_cast<int>(mask_[i]) - static_cast<int>(shape[i])));
            }
            break;
        case SelectionOp::Intersect:
            if (!active_) {
                mask_ = shape;
            } else {
                for (size_t i = 0; i < n; ++i) mask_[i] = std::min(mask_[i], shape[i]);
            }
            break;
    }
    recompute_active();
}

void SelectionMask::select_rect(uint32_t x, uint32_t y, uint32_t w, uint32_t h, SelectionOp op) {
    if (width_ == 0 || height_ == 0 || w == 0 || h == 0) return;
    std::vector<uint8_t> shape(static_cast<size_t>(width_) * height_, 0);
    const uint32_t x0 = std::min(x, width_);
    const uint32_t y0 = std::min(y, height_);
    const uint32_t x1 = std::min(width_, x0 + std::min(w, width_ - x0));
    const uint32_t y1 = std::min(height_, y0 + std::min(h, height_ - y0));
    for (uint32_t py = y0; py < y1; ++py) {
        std::fill(shape.begin() + static_cast<size_t>(py) * width_ + x0,
                  shape.begin() + static_cast<size_t>(py) * width_ + x1, 255u);
    }
    apply_op_mask(shape, op);
}

void SelectionMask::select_ellipse(uint32_t x, uint32_t y, uint32_t w, uint32_t h, SelectionOp op) {
    if (width_ == 0 || height_ == 0 || w == 0 || h == 0) return;
    std::vector<uint8_t> shape(static_cast<size_t>(width_) * height_, 0);
    const float rx = static_cast<float>(w) * 0.5f;
    const float ry = static_cast<float>(h) * 0.5f;
    const float cx = static_cast<float>(x) + rx;
    const float cy = static_cast<float>(y) + ry;
    const uint32_t x0 = std::min(x, width_);
    const uint32_t y0 = std::min(y, height_);
    const uint32_t x1 = std::min(width_, x0 + std::min(w, width_ - x0));
    const uint32_t y1 = std::min(height_, y0 + std::min(h, height_ - y0));
    for (uint32_t py = y0; py < y1; ++py) {
        const float dy = (static_cast<float>(py) + 0.5f - cy) / std::max(0.5f, ry);
        for (uint32_t px = x0; px < x1; ++px) {
            const float dx = (static_cast<float>(px) + 0.5f - cx) / std::max(0.5f, rx);
            if (dx * dx + dy * dy <= 1.0f) {
                shape[static_cast<size_t>(py) * width_ + px] = 255;
            }
        }
    }
    apply_op_mask(shape, op);
}

void SelectionMask::select_lasso(const float* xy_pts, size_t pt_count, SelectionOp op) {
    if (width_ == 0 || height_ == 0 || !xy_pts || pt_count < 3) return;
    std::vector<uint8_t> shape(static_cast<size_t>(width_) * height_, 0);

    float min_y = xy_pts[1], max_y = xy_pts[1];
    for (size_t i = 1; i < pt_count; ++i) {
        min_y = std::min(min_y, xy_pts[i * 2 + 1]);
        max_y = std::max(max_y, xy_pts[i * 2 + 1]);
    }
    const int32_t y0 = std::max<int32_t>(0, static_cast<int32_t>(std::floor(min_y)));
    const int32_t y1 = std::min<int32_t>(static_cast<int32_t>(height_) - 1, static_cast<int32_t>(std::ceil(max_y)));

    std::vector<float> nodes;
    for (int32_t py = y0; py <= y1; ++py) {
        const float sy = static_cast<float>(py) + 0.5f;
        nodes.clear();
        size_t j = pt_count - 1;
        for (size_t i = 0; i < pt_count; ++i) {
            const float xi = xy_pts[i * 2 + 0];
            const float yi = xy_pts[i * 2 + 1];
            const float xj = xy_pts[j * 2 + 0];
            const float yj = xy_pts[j * 2 + 1];
            if ((yi < sy && yj >= sy) || (yj < sy && yi >= sy)) {
                nodes.push_back(xi + (sy - yi) / (yj - yi) * (xj - xi));
            }
            j = i;
        }
        std::sort(nodes.begin(), nodes.end());
        for (size_t k = 0; k + 1 < nodes.size(); k += 2) {
            const int32_t x_start = std::max<int32_t>(0, static_cast<int32_t>(std::ceil(nodes[k] - 0.5f)));
            const int32_t x_end = std::min<int32_t>(static_cast<int32_t>(width_) - 1, static_cast<int32_t>(std::floor(nodes[k + 1] - 0.5f)));
            for (int32_t px = x_start; px <= x_end; ++px) {
                shape[static_cast<size_t>(py) * width_ + static_cast<size_t>(px)] = 255;
            }
        }
    }
    apply_op_mask(shape, op);
}

void SelectionMask::select_magic_wand(
    const uint8_t* composite_rgba,
    uint32_t w,
    uint32_t h,
    uint32_t seed_x,
    uint32_t seed_y,
    uint8_t tolerance,
    bool contiguous,
    SelectionOp op
) {
    if (!composite_rgba || w != width_ || h != height_ || seed_x >= w || seed_y >= h) return;
    const size_t sidx = (static_cast<size_t>(seed_y) * w + seed_x) * 4;
    const int sr = composite_rgba[sidx + 0];
    const int sg = composite_rgba[sidx + 1];
    const int sb = composite_rgba[sidx + 2];
    const int sa = composite_rgba[sidx + 3];
    const int tol = static_cast<int>(tolerance);

    auto match = [&](uint32_t px, uint32_t py) -> bool {
        const size_t idx = (static_cast<size_t>(py) * w + px) * 4;
        return std::abs(static_cast<int>(composite_rgba[idx + 0]) - sr) <= tol &&
               std::abs(static_cast<int>(composite_rgba[idx + 1]) - sg) <= tol &&
               std::abs(static_cast<int>(composite_rgba[idx + 2]) - sb) <= tol &&
               std::abs(static_cast<int>(composite_rgba[idx + 3]) - sa) <= tol;
    };

    std::vector<uint8_t> shape(static_cast<size_t>(w) * h, 0);
    if (!contiguous) {
        for (uint32_t py = 0; py < h; ++py) {
            for (uint32_t px = 0; px < w; ++px) {
                if (match(px, py)) shape[static_cast<size_t>(py) * w + px] = 255;
            }
        }
    } else {
        std::queue<uint32_t> q;
        shape[static_cast<size_t>(seed_y) * w + seed_x] = 255;
        q.push(seed_y * w + seed_x);
        while (!q.empty()) {
            const uint32_t cur = q.front();
            q.pop();
            const uint32_t cx = cur % w;
            const uint32_t cy = cur / w;
            const uint32_t nbrs[4][2] = {
                {cx > 0 ? cx - 1 : cx, cy},
                {cx + 1 < w ? cx + 1 : cx, cy},
                {cx, cy > 0 ? cy - 1 : cy},
                {cx, cy + 1 < h ? cy + 1 : cy},
            };
            for (const auto& nb : nbrs) {
                const size_t ni = static_cast<size_t>(nb[1]) * w + nb[0];
                if (shape[ni] == 0 && match(nb[0], nb[1])) {
                    shape[ni] = 255;
                    q.push(static_cast<uint32_t>(ni));
                }
            }
        }
    }
    apply_op_mask(shape, op);
}

void SelectionMask::select_color_range(
    const uint8_t* composite_rgba,
    uint32_t w,
    uint32_t h,
    uint8_t target_r,
    uint8_t target_g,
    uint8_t target_b,
    uint8_t fuzziness,
    SelectionOp op
) {
    if (!composite_rgba || w != width_ || h != height_) return;
    std::vector<uint8_t> shape(static_cast<size_t>(w) * h, 0);
    const float max_d = std::max(1.0f, static_cast<float>(fuzziness) * 1.732f);
    for (size_t i = 0; i < shape.size(); ++i) {
        if (composite_rgba[i * 4 + 3] == 0) continue;
        const float dr = static_cast<float>(composite_rgba[i * 4 + 0]) - static_cast<float>(target_r);
        const float dg = static_cast<float>(composite_rgba[i * 4 + 1]) - static_cast<float>(target_g);
        const float db = static_cast<float>(composite_rgba[i * 4 + 2]) - static_cast<float>(target_b);
        const float d = std::sqrt(dr * dr + dg * dg + db * db);
        if (d <= max_d) {
            shape[i] = static_cast<uint8_t>(std::clamp(std::lrint((1.0f - d / max_d) * 255.0f), 0L, 255L));
        }
    }
    apply_op_mask(shape, op);
}

void SelectionMask::feather(float radius_px) {
    if (!active_ || radius_px < 0.5f) return;
    const int r = std::clamp(static_cast<int>(std::ceil(radius_px)), 1, 64);
    std::vector<uint8_t> tmp(mask_.size(), 0);
    // Horizontal box pass
    for (uint32_t y = 0; y < height_; ++y) {
        for (uint32_t x = 0; x < width_; ++x) {
            int sum = 0, cnt = 0;
            const int x0 = std::max(0, static_cast<int>(x) - r);
            const int x1 = std::min(static_cast<int>(width_) - 1, static_cast<int>(x) + r);
            for (int ix = x0; ix <= x1; ++ix) {
                sum += mask_[static_cast<size_t>(y) * width_ + static_cast<size_t>(ix)];
                ++cnt;
            }
            tmp[static_cast<size_t>(y) * width_ + x] = static_cast<uint8_t>(sum / std::max(1, cnt));
        }
    }
    // Vertical box pass
    for (uint32_t y = 0; y < height_; ++y) {
        for (uint32_t x = 0; x < width_; ++x) {
            int sum = 0, cnt = 0;
            const int y0 = std::max(0, static_cast<int>(y) - r);
            const int y1 = std::min(static_cast<int>(height_) - 1, static_cast<int>(y) + r);
            for (int iy = y0; iy <= y1; ++iy) {
                sum += tmp[static_cast<size_t>(iy) * width_ + x];
                ++cnt;
            }
            mask_[static_cast<size_t>(y) * width_ + x] = static_cast<uint8_t>(sum / std::max(1, cnt));
        }
    }
    recompute_active();
}

void SelectionMask::expand_or_contract(int32_t delta_px) {
    if (!active_ || delta_px == 0) return;
    const int r = std::clamp(std::abs(delta_px), 1, 32);
    const bool expand = (delta_px > 0);
    std::vector<uint8_t> out(mask_.size(), expand ? 0 : 255);
    for (uint32_t y = 0; y < height_; ++y) {
        for (uint32_t x = 0; x < width_; ++x) {
            uint8_t best = expand ? 0 : 255;
            const int y0 = std::max(0, static_cast<int>(y) - r);
            const int y1 = std::min(static_cast<int>(height_) - 1, static_cast<int>(y) + r);
            const int x0 = std::max(0, static_cast<int>(x) - r);
            const int x1 = std::min(static_cast<int>(width_) - 1, static_cast<int>(x) + r);
            for (int iy = y0; iy <= y1; ++iy) {
                for (int ix = x0; ix <= x1; ++ix) {
                    const uint8_t v = mask_[static_cast<size_t>(iy) * width_ + static_cast<size_t>(ix)];
                    best = expand ? std::max(best, v) : std::min(best, v);
                }
            }
            out[static_cast<size_t>(y) * width_ + x] = best;
        }
    }
    mask_ = std::move(out);
    recompute_active();
}

void SelectionMask::invert() {
    if (width_ == 0 || height_ == 0) return;
    ensure_allocated();
    if (!active_) {
        std::fill(mask_.begin(), mask_.end(), 255);
        active_ = true;
        return;
    }
    for (uint8_t& v : mask_) v = static_cast<uint8_t>(255u - v);
    recompute_active();
}

size_t SelectionMask::extract_contour_segments(float* out_x0y0x1y1, size_t max_segments) const {
    if (!active_ || !out_x0y0x1y1 || max_segments == 0) return 0;
    size_t count = 0;
    auto inside = [&](int32_t x, int32_t y) -> bool {
        if (x < 0 || y < 0 || static_cast<uint32_t>(x) >= width_ || static_cast<uint32_t>(y) >= height_) {
            return false;
        }
        return mask_[static_cast<size_t>(y) * width_ + static_cast<size_t>(x)] >= 128;
    };
    for (uint32_t y = 0; y < height_ && count < max_segments; ++y) {
        for (uint32_t x = 0; x < width_ && count < max_segments; ++x) {
            if (!inside(static_cast<int32_t>(x), static_cast<int32_t>(y))) continue;
            const float fx = static_cast<float>(x);
            const float fy = static_cast<float>(y);
            if (!inside(static_cast<int32_t>(x), static_cast<int32_t>(y) - 1) && count < max_segments) {
                out_x0y0x1y1[count * 4 + 0] = fx;
                out_x0y0x1y1[count * 4 + 1] = fy;
                out_x0y0x1y1[count * 4 + 2] = fx + 1.0f;
                out_x0y0x1y1[count * 4 + 3] = fy;
                ++count;
            }
            if (!inside(static_cast<int32_t>(x), static_cast<int32_t>(y) + 1) && count < max_segments) {
                out_x0y0x1y1[count * 4 + 0] = fx;
                out_x0y0x1y1[count * 4 + 1] = fy + 1.0f;
                out_x0y0x1y1[count * 4 + 2] = fx + 1.0f;
                out_x0y0x1y1[count * 4 + 3] = fy + 1.0f;
                ++count;
            }
            if (!inside(static_cast<int32_t>(x) - 1, static_cast<int32_t>(y)) && count < max_segments) {
                out_x0y0x1y1[count * 4 + 0] = fx;
                out_x0y0x1y1[count * 4 + 1] = fy;
                out_x0y0x1y1[count * 4 + 2] = fx;
                out_x0y0x1y1[count * 4 + 3] = fy + 1.0f;
                ++count;
            }
            if (!inside(static_cast<int32_t>(x) + 1, static_cast<int32_t>(y)) && count < max_segments) {
                out_x0y0x1y1[count * 4 + 0] = fx + 1.0f;
                out_x0y0x1y1[count * 4 + 1] = fy;
                out_x0y0x1y1[count * 4 + 2] = fx + 1.0f;
                out_x0y0x1y1[count * 4 + 3] = fy + 1.0f;
                ++count;
            }
        }
    }
    return count;
}

} // namespace nle::raster
