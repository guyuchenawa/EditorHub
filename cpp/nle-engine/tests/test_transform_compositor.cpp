#include "processing/transform_compositor.hpp"

#include <cstdint>
#include <cstdlib>
#include <iostream>
#include <limits>
#include <vector>

#define CHECK(expr)                                                                 \
    do {                                                                            \
        if (!(expr)) {                                                              \
            std::cerr << "CHECK failed: " << #expr << "\n";                         \
            std::exit(1);                                                           \
        }                                                                           \
    } while (0)

namespace {

using nle::processing::AffineFrameTransform;
using nle::processing::CompositeStatus;
using nle::processing::composite_src_over_dst;

AffineFrameTransform identity_at_origin() {
    AffineFrameTransform t{};
    t.anchor_x = 0.0f;
    t.anchor_y = 0.0f;
    t.opacity = 1.0f;
    return t;
}

void put_px(std::vector<uint8_t>& img, uint32_t w, uint32_t x, uint32_t y, uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
    const size_t i = (static_cast<size_t>(y) * w + x) * 4;
    img[i] = r;
    img[i + 1] = g;
    img[i + 2] = b;
    img[i + 3] = a;
}

void expect_px(const std::vector<uint8_t>& img, uint32_t w, uint32_t x, uint32_t y, uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
    const size_t i = (static_cast<size_t>(y) * w + x) * 4;
    if (img[i] != r || img[i + 1] != g || img[i + 2] != b || img[i + 3] != a) {
        std::cerr << "pixel " << x << "," << y << " got " << static_cast<int>(img[i]) << ","
                  << static_cast<int>(img[i + 1]) << "," << static_cast<int>(img[i + 2]) << ","
                  << static_cast<int>(img[i + 3]) << " expected " << static_cast<int>(r) << ","
                  << static_cast<int>(g) << "," << static_cast<int>(b) << "," << static_cast<int>(a)
                  << "\n";
        std::exit(1);
    }
}

void test_guards() {
    std::vector<uint8_t> src(16, 255);
    std::vector<uint8_t> dst(16, 1);
    AffineFrameTransform t = identity_at_origin();
    CHECK(composite_src_over_dst(t, nullptr, dst.data(), 2, 2) == CompositeStatus::InvalidArgument);
    CHECK(composite_src_over_dst(t, src.data(), nullptr, 2, 2) == CompositeStatus::InvalidArgument);
    CHECK(composite_src_over_dst(t, src.data(), src.data(), 2, 2) == CompositeStatus::InvalidArgument);
    CHECK(composite_src_over_dst(t, src.data(), dst.data(), 0, 2) == CompositeStatus::InvalidArgument);
    CHECK(composite_src_over_dst(t, src.data(), dst.data(), 2, 0) == CompositeStatus::InvalidArgument);
    t.pos_x = std::numeric_limits<float>::quiet_NaN();
    CHECK(composite_src_over_dst(t, src.data(), dst.data(), 2, 2) == CompositeStatus::InvalidArgument);
    CHECK(dst[0] == 1);
    t = identity_at_origin();
    t.scale_x = 0.0f;
    CHECK(composite_src_over_dst(t, src.data(), dst.data(), 2, 2) == CompositeStatus::InvalidArgument);
    t = identity_at_origin();
    t.blend_mode = 10;
    CHECK(composite_src_over_dst(t, src.data(), dst.data(), 2, 2) == CompositeStatus::InvalidArgument);
    t = identity_at_origin();
    CHECK(composite_src_over_dst(t, src.data(), dst.data(), 0xFFFFFFFFu, 0xFFFFFFFFu) ==
           CompositeStatus::InvalidArgument);
}

void test_translation() {
    constexpr uint32_t kW = 4;
    std::vector<uint8_t> src(kW * kW * 4, 0);
    std::vector<uint8_t> dst(kW * kW * 4, 0);
    for (size_t i = 0; i < dst.size(); i += 4) {
        dst[i + 2] = 255;
        dst[i + 3] = 255;
    }
    put_px(src, kW, 1, 1, 255, 0, 0, 255);
    AffineFrameTransform t = identity_at_origin();
    t.pos_x = 2.0f;
    t.pos_y = 1.0f;
    CHECK(composite_src_over_dst(t, src.data(), dst.data(), kW, kW) == CompositeStatus::Ok);
    expect_px(dst, kW, 3, 2, 255, 0, 0, 255);
    expect_px(dst, kW, 1, 1, 0, 0, 255, 255);
}

void test_scale_2x() {
    constexpr uint32_t kW = 4;
    std::vector<uint8_t> src(kW * kW * 4, 0);
    std::vector<uint8_t> dst(kW * kW * 4, 0);
    put_px(src, kW, 0, 0, 255, 0, 0, 255);
    put_px(src, kW, 1, 0, 0, 255, 0, 255);
    AffineFrameTransform t = identity_at_origin();
    t.scale_x = 2.0f;
    t.scale_y = 2.0f;
    CHECK(composite_src_over_dst(t, src.data(), dst.data(), kW, kW) == CompositeStatus::Ok);
    expect_px(dst, kW, 0, 0, 255, 0, 0, 255);
    expect_px(dst, kW, 2, 0, 0, 255, 0, 255);
    expect_px(dst, kW, 1, 0, 128, 128, 0, 255);
}

void test_rotation_90() {
    constexpr uint32_t kW = 4;
    std::vector<uint8_t> src(kW * kW * 4, 0);
    std::vector<uint8_t> dst(kW * kW * 4, 0);
    for (size_t i = 0; i < dst.size(); i += 4) {
        dst[i + 1] = 32;
        dst[i + 3] = 255;
    }
    put_px(src, kW, 2, 0, 255, 0, 0, 255);
    AffineFrameTransform t = identity_at_origin();
    t.rotation_deg = 90.0f;
    CHECK(composite_src_over_dst(t, src.data(), dst.data(), kW, kW) == CompositeStatus::Ok);
    expect_px(dst, kW, 0, 2, 255, 0, 0, 255);
    expect_px(dst, kW, 2, 0, 0, 32, 0, 255);
}

void test_crop_half() {
    constexpr uint32_t kW = 4;
    std::vector<uint8_t> src(kW * kW * 4, 0);
    std::vector<uint8_t> dst(kW * kW * 4, 0);
    for (size_t i = 0; i < src.size(); i += 4) {
        src[i] = 255;
        src[i + 3] = 255;
    }
    for (size_t i = 0; i < dst.size(); i += 4) {
        dst[i + 2] = 255;
        dst[i + 3] = 255;
    }
    AffineFrameTransform t = identity_at_origin();
    t.crop_l = 0.5f;
    CHECK(composite_src_over_dst(t, src.data(), dst.data(), kW, kW) == CompositeStatus::Ok);
    expect_px(dst, kW, 0, 1, 0, 0, 255, 255);
    expect_px(dst, kW, 1, 2, 0, 0, 255, 255);
    expect_px(dst, kW, 2, 0, 255, 0, 0, 255);
    expect_px(dst, kW, 3, 3, 255, 0, 0, 255);
}

void test_blend_modes() {
    const uint8_t expected[10][3] = {
        {0, 0, 64},
        {0, 0, 8},
        {0, 128, 88},
        {0, 1, 16},
        {0, 64, 18},
        {0, 0, 16},
        {0, 0, 32},
        {0, 128, 64},
        {0, 128, 32},
        {0, 128, 96},
    };
    for (uint8_t mode = 0; mode < 10; ++mode) {
        uint8_t src[4] = {0, 0, 64, 255};
        uint8_t dst[4] = {0, 128, 32, 255};
        AffineFrameTransform t = identity_at_origin();
        t.blend_mode = mode;
        CHECK(composite_src_over_dst(t, src, dst, 1, 1) == CompositeStatus::Ok);
        CHECK(dst[0] == expected[mode][0]);
        CHECK(dst[1] == expected[mode][1]);
        CHECK(dst[2] == expected[mode][2]);
        CHECK(dst[3] == 255);
    }
}

}  // namespace

int main() {
    test_guards();
    test_translation();
    test_scale_2x();
    test_rotation_90();
    test_crop_half();
    test_blend_modes();
    std::cout << "[PASS] nle_transform_compositor_tests\n";
    return 0;
}
