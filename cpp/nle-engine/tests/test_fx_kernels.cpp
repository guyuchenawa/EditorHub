#include "nle_engine_c_api.h"

#include <cassert>
#include <cstddef>
#include <iostream>
#include <vector>

#define NLE_FX_REQUIRE(cond)                                                     \
    do {                                                                         \
        assert(cond);                                                            \
        if (!(cond)) {                                                           \
            std::cerr << "[FAIL] Line " << __LINE__ << ": " #cond << '\n';       \
            return 1;                                                            \
        }                                                                        \
    } while (0)

int main() {
    constexpr uint32_t kW = 32;
    constexpr uint32_t kH = 32;
    std::vector<uint8_t> img(kW * kH * 4, 200);
    for (size_t i = 0; i < kW * kH; ++i) {
        img[i * 4 + 3] = 255;
    }

    // 1. Vignette darkens corners
    NleFxParams p{};
    p.p0 = 0.8f;
    p.p1 = 0.5f;
    NleStatus st = nle_proc_apply_fx_rgba8(3, &p, img.data(), kW, kH);
    NLE_FX_REQUIRE(st == NLE_OK);
    NLE_FX_REQUIRE(img[0] < 200);

    // 2. ChromaKey zeroes matching green pixels
    std::vector<uint8_t> green(kW * kH * 4, 0);
    for (size_t i = 0; i < kW * kH; ++i) {
        green[i * 4 + 1] = 220;
        green[i * 4 + 3] = 255;
    }
    NleFxParams ck{};
    ck.p0 = 0.25f;
    ck.p1 = 0.1f;
    ck.color_g = 220;
    st = nle_proc_apply_fx_rgba8(8, &ck, green.data(), kW, kH);
    NLE_FX_REQUIRE(st == NLE_OK);
    NLE_FX_REQUIRE(green[3] == 0);

    // 3. CrossDissolve at 0.5 blends 0 and 200 -> ~100
    std::vector<uint8_t> a(kW * kH * 4, 0);
    std::vector<uint8_t> b(kW * kH * 4, 200);
    std::vector<uint8_t> out(kW * kH * 4, 0);
    st = nle_proc_apply_transition_rgba8(0, 0.5f, a.data(), b.data(), out.data(), kW, kH);
    NLE_FX_REQUIRE(st == NLE_OK);
    NLE_FX_REQUIRE(out[0] >= 98 && out[0] <= 102);

    // 4. Dimension overflow & std::bad_alloc guards (without reading past small buffer)
    if constexpr (sizeof(size_t) >= 8) {
        std::vector<uint8_t> rgba_buf(16, 0);
        NleFxParams p_ov{};
        NLE_FX_REQUIRE(nle_proc_apply_fx_rgba8(0, &p_ov, rgba_buf.data(), 0x80000000u, 0x80000000u) == NLE_ERR_INVALID_ARG);

        NleFxParams p_blur{};
        p_blur.p0 = 1.0f;
        NLE_FX_REQUIRE(nle_proc_apply_fx_rgba8(0, &p_blur, rgba_buf.data(), 0x40000000u, 0x10000000u) == NLE_ERR_INTERNAL);
    }

    std::cout << "[PASS] nle_fx_kernels_tests\n";
    return 0;
}
