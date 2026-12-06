#include "raster/tile_store.hpp"

namespace nle::raster {

namespace {

inline void downsample_2x(
    const uint8_t* src,
    uint32_t src_w,
    uint8_t* dst,
    uint32_t dst_w,
    uint32_t dst_h
) noexcept {
    for (uint32_t y = 0; y < dst_h; ++y) {
        const uint32_t sy = y * 2;
        for (uint32_t x = 0; x < dst_w; ++x) {
            const uint32_t sx = x * 2;
            const size_t i00 = (static_cast<size_t>(sy) * src_w + sx) * 4;
            const size_t i10 = (static_cast<size_t>(sy) * src_w + (sx + 1)) * 4;
            const size_t i01 = (static_cast<size_t>(sy + 1) * src_w + sx) * 4;
            const size_t i11 = (static_cast<size_t>(sy + 1) * src_w + (sx + 1)) * 4;
            const size_t di = (static_cast<size_t>(y) * dst_w + x) * 4;
            for (size_t c = 0; c < 4; ++c) {
                const uint32_t sum = static_cast<uint32_t>(src[i00 + c]) +
                                     static_cast<uint32_t>(src[i10 + c]) +
                                     static_cast<uint32_t>(src[i01 + c]) +
                                     static_cast<uint32_t>(src[i11 + c]) + 2u;
                dst[di + c] = static_cast<uint8_t>(sum >> 2);
            }
        }
    }
}

} // namespace

void RgbaTile::ensure_mipmaps() const noexcept {
    if (!mip_dirty) {
        return;
    }
    downsample_2x(pixels.data(), kTileSize, mip1.data(), 128, 128);
    downsample_2x(mip1.data(), 128, mip2.data(), 64, 64);
    mip_dirty = false;
}

} // namespace nle::raster
