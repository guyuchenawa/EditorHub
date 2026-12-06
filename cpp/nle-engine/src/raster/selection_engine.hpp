#pragma once

#include <cstddef>
#include <cstdint>
#include <vector>

namespace nle::raster {

enum class SelectionOp : uint32_t {
    Replace = 0,
    Add = 1,
    Subtract = 2,
    Intersect = 3,
};

/**
 * Full-canvas 8-bit Selection Mask (0..255) with lazy allocation,
 * boolean operations, Feather, Expand/Contract, Invert, and Marching Ants
 * boundary segment extraction.
 */
class SelectionMask {
public:
    SelectionMask() = default;
    void resize(uint32_t w, uint32_t h);
    void clear() noexcept;

    bool is_active() const noexcept { return active_; }
    uint32_t width() const noexcept { return width_; }
    uint32_t height() const noexcept { return height_; }
    uint8_t sample(int32_t x, int32_t y) const noexcept;

    void select_rect(uint32_t x, uint32_t y, uint32_t w, uint32_t h, SelectionOp op);
    void select_ellipse(uint32_t x, uint32_t y, uint32_t w, uint32_t h, SelectionOp op);
    void select_lasso(const float* xy_pts, size_t pt_count, SelectionOp op);
    void select_magic_wand(
        const uint8_t* composite_rgba,
        uint32_t w,
        uint32_t h,
        uint32_t seed_x,
        uint32_t seed_y,
        uint8_t tolerance,
        bool contiguous,
        SelectionOp op
    );
    void select_color_range(
        const uint8_t* composite_rgba,
        uint32_t w,
        uint32_t h,
        uint8_t target_r,
        uint8_t target_g,
        uint8_t target_b,
        uint8_t fuzziness,
        SelectionOp op
    );

    void feather(float radius_px);
    void expand_or_contract(int32_t delta_px);
    void invert();

    /**
     * Extracts boundary line segments (x0, y0, x1, y1) between <128 and >=128 mask cells
     * for GPU Marching Ants rendering. Returns total segments written (up to max_segments).
     */
    size_t extract_contour_segments(float* out_x0y0x1y1, size_t max_segments) const;

private:
    void ensure_allocated();
    void apply_op_mask(const std::vector<uint8_t>& shape, SelectionOp op);
    void recompute_active();

    uint32_t width_ = 0;
    uint32_t height_ = 0;
    bool active_ = false;
    std::vector<uint8_t> mask_;
};

} // namespace nle::raster
