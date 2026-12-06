#pragma once

#include <algorithm>
#include <array>
#include <cstddef>
#include <cstdint>
#include <memory>

namespace nle::raster {

constexpr uint32_t kTileSize = 256;
constexpr size_t kTileRgbaBytes = static_cast<size_t>(kTileSize) * kTileSize * 4;
constexpr size_t kTileMaskBytes = static_cast<size_t>(kTileSize) * kTileSize;
constexpr size_t kMip1Bytes = 128u * 128u * 4u;
constexpr size_t kMip2Bytes = 64u * 64u * 4u;

struct TileCoord {
    int32_t tx = 0;
    int32_t ty = 0;

    bool operator==(const TileCoord& o) const noexcept { return tx == o.tx && ty == o.ty; }
};

struct TileCoordHash {
    size_t operator()(const TileCoord& c) const noexcept {
        return (static_cast<size_t>(static_cast<uint32_t>(c.tx)) << 32) ^
               static_cast<size_t>(static_cast<uint32_t>(c.ty));
    }
};

/**
 * 256x256 RGBA8 tile with lazy 2-level Mipmap pyramid (128x128 & 64x64)
 * for fast zoomed-out viewport sampling.
 */
struct RgbaTile {
    std::array<uint8_t, kTileRgbaBytes> pixels{};
    mutable std::array<uint8_t, kMip1Bytes> mip1{};
    mutable std::array<uint8_t, kMip2Bytes> mip2{};
    mutable bool mip_dirty = true;

    void mark_dirty() noexcept { mip_dirty = true; }
    void ensure_mipmaps() const noexcept;
};

struct MaskTile {
    std::array<uint8_t, kTileMaskBytes> alpha{};
    MaskTile() { alpha.fill(255); }
    explicit MaskTile(uint8_t fill_val) { alpha.fill(fill_val); }
};

/**
 * Dirty-rectangle accumulator for partial tile recompositing.
 * Coordinates are half-open [x0, x1) x [y0, y1).
 */
struct DirtyRect {
    int32_t x0 = 0;
    int32_t y0 = 0;
    int32_t x1 = 0;
    int32_t y1 = 0;
    bool empty = true;

    void clear() noexcept {
        x0 = y0 = x1 = y1 = 0;
        empty = true;
    }

    void include(int32_t ix0, int32_t iy0, int32_t ix1, int32_t iy1) noexcept {
        if (ix0 >= ix1 || iy0 >= iy1) {
            return;
        }
        if (empty) {
            x0 = ix0;
            y0 = iy0;
            x1 = ix1;
            y1 = iy1;
            empty = false;
        } else {
            x0 = std::min(x0, ix0);
            y0 = std::min(y0, iy0);
            x1 = std::max(x1, ix1);
            y1 = std::max(y1, iy1);
        }
    }

    void include_all(uint32_t w, uint32_t h) noexcept {
        include(0, 0, static_cast<int32_t>(w), static_cast<int32_t>(h));
    }

    void clamp(uint32_t w, uint32_t h) noexcept {
        if (empty) return;
        x0 = std::clamp<int32_t>(x0, 0, static_cast<int32_t>(w));
        y0 = std::clamp<int32_t>(y0, 0, static_cast<int32_t>(h));
        x1 = std::clamp<int32_t>(x1, 0, static_cast<int32_t>(w));
        y1 = std::clamp<int32_t>(y1, 0, static_cast<int32_t>(h));
        if (x0 >= x1 || y0 >= y1) {
            clear();
        }
    }
};

} // namespace nle::raster
