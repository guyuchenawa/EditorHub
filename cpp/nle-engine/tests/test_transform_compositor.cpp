#include "processing/transform_compositor.hpp"

#include <cassert>
#include <cmath>
#include <vector>

int main() {
    const uint32_t w = 16;
    const uint32_t h = 16;
    std::vector<uint8_t> src(w * h * 4, 255);
    for (uint32_t y = 0; y < h; ++y) {
        for (uint32_t x = 0; x < w; ++x) {
            size_t i = (y * w + x) * 4;
            src[i + 0] = 200;
            src[i + 1] = 100;
            src[i + 2] = 50;
            src[i + 3] = 255;
        }
    }

    // 1. Null/zero-size guards
    std::vector<uint8_t> dst(w * h * 4, 0);
    nle::processing::TransformCompositeParams p;
    assert(nle::processing::composite_transform_rgba8(nullptr, w, h, dst.data(), w, h, p) == NLE_ERR_INVALID_ARG);
    assert(nle::processing::composite_transform_rgba8(src.data(), 0, h, dst.data(), w, h, p) == NLE_ERR_INVALID_ARG);

    // 2. Identity composite
    assert(nle::processing::composite_transform_rgba8(src.data(), w, h, dst.data(), w, h, p) == NLE_OK);
    assert(dst[0] == 200 && dst[1] == 100 && dst[2] == 50 && dst[3] == 255);

    // 3. 50% left crop leaves left half untouched (0) and right half composited (200)
    std::fill(dst.begin(), dst.end(), 0);
    nle::processing::TransformCompositeParams crop_p;
    crop_p.crop_left = 0.5f;
    assert(nle::processing::composite_transform_rgba8(src.data(), w, h, dst.data(), w, h, crop_p) == NLE_OK);
    assert(dst[(8 * w + 2) * 4 + 0] == 0);
    assert(dst[(8 * w + 12) * 4 + 0] == 200);

    // 4. All 10 blend modes execute cleanly
    for (uint32_t m = 0; m <= 9; ++m) {
        std::fill(dst.begin(), dst.end(), 128);
        nle::processing::TransformCompositeParams bm;
        bm.blend_mode = m;
        assert(nle::processing::composite_transform_rgba8(src.data(), w, h, dst.data(), w, h, bm) == NLE_OK);
    }

    return 0;
}
