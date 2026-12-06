#include "nle_engine_c_api.h"

#include <cstdlib>
#include <iostream>
#include <vector>

#define REQUIRE(cond)                                                                              \
    do {                                                                                           \
        if (!(cond)) {                                                                             \
            std::cerr << "[FAIL] " << __FILE__ << ":" << __LINE__ << ": " #cond << "\n";           \
            std::exit(1);                                                                          \
        }                                                                                          \
    } while (0)

static void test_catmull_rom_brush_clone_heal_fill_gradient_eyedropper() {
    NleRasterDocHandle* doc = nullptr;
    REQUIRE(nle_raster_create(128, 128, &doc) == NLE_OK);

    // 1. Catmull-Rom smooth stroke
    NleRasterToolParams tp{};
    tp.tool = 0; // Brush
    tp.size_px = 10.0f;
    tp.roundness = 1.0f;
    tp.hardness = 0.8f;
    tp.flow = 1.0f;
    tp.opacity = 1.0f;
    tp.spacing = 0.25f;
    tp.pressure = 1.0f;
    tp.r = 20;
    tp.g = 140;
    tp.b = 250;
    tp.a = 255;
    REQUIRE(nle_raster_stroke_begin(doc, 1, 10.0f, 10.0f, &tp) == NLE_OK);
    REQUIRE(nle_raster_stroke_move(doc, 30.0f, 40.0f, 1.0f) == NLE_OK);
    REQUIRE(nle_raster_stroke_move(doc, 70.0f, 20.0f, 1.0f) == NLE_OK);
    REQUIRE(nle_raster_stroke_end(doc) == NLE_OK);
    REQUIRE(nle_raster_composite(doc) == NLE_OK);

    uint8_t sampled[4]{};
    REQUIRE(nle_raster_sample_color(doc, 10, 10, 1, sampled) == NLE_OK);
    REQUIRE(sampled[2] > 200);

    // 2. Flood Fill & Gradient
    REQUIRE(nle_raster_flood_fill(doc, 1, 100, 100, 220, 60, 60, 255, 16, 1) == NLE_OK);
    REQUIRE(nle_raster_apply_gradient(doc, 1, 0, 0, 128, 0, 10, 20, 30, 255, 240, 230, 220, 255, 0) == NLE_OK);
    REQUIRE(nle_raster_composite(doc) == NLE_OK);

    // 3. Clone Stamp & Spot Healing
    tp.tool = 3; // CloneStamp
    tp.clone_src_x = 100.0f;
    tp.clone_src_y = 64.0f;
    tp.clone_aligned = 1;
    REQUIRE(nle_raster_stroke_begin(doc, 1, 20.0f, 64.0f, &tp) == NLE_OK);
    REQUIRE(nle_raster_stroke_end(doc) == NLE_OK);

    tp.tool = 4; // SpotHealing
    REQUIRE(nle_raster_stroke_begin(doc, 1, 64.0f, 64.0f, &tp) == NLE_OK);
    REQUIRE(nle_raster_stroke_end(doc) == NLE_OK);

    nle_raster_destroy(doc);
    std::cout << "[PASS] Catmull-Rom Brush + CloneStamp + SpotHealing + FloodFill + Gradient + Eyedropper\n";
}

static void test_selection_geometry_filters_and_subject_cutout() {
    NleRasterDocHandle* doc = nullptr;
    REQUIRE(nle_raster_create(128, 128, &doc) == NLE_OK);
    REQUIRE(nle_raster_fill_rect(doc, 1, 24, 24, 80, 80, 200, 80, 60, 255) == NLE_OK);

    // Rect + Ellipse Add + Contours + Feather
    REQUIRE(nle_raster_select_rect(doc, 20, 20, 40, 40, 0) == NLE_OK);
    REQUIRE(nle_raster_select_ellipse(doc, 50, 50, 40, 40, 1) == NLE_OK);
    REQUIRE(nle_raster_has_selection(doc) == 1);

    std::vector<float> segs(4096 * 4, 0.0f);
    const size_t seg_count = nle_raster_get_selection_contours(doc, segs.data(), 4096);
    REQUIRE(seg_count > 20);

    REQUIRE(nle_raster_selection_modify(doc, 2.0f, 1, 0, 0) == NLE_OK);
    REQUIRE(nle_raster_selection_modify(doc, 0.0f, 0, 1, 0) == NLE_OK); // Invert
    REQUIRE(nle_raster_selection_modify(doc, 0.0f, 0, 0, 1) == NLE_OK); // Clear
    REQUIRE(nle_raster_has_selection(doc) == 0);

    // Filters + Subject Cutout
    REQUIRE(nle_raster_filter_gaussian_blur(doc, 1, 2.0f) == NLE_OK);
    REQUIRE(nle_raster_filter_motion_blur(doc, 1, 45.0f, 4.0f) == NLE_OK);
    REQUIRE(nle_raster_filter_usm_sharpen(doc, 1, 0.5f, 1.0f, 2.0f) == NLE_OK);
    REQUIRE(nle_raster_filter_high_pass(doc, 1, 2.0f) == NLE_OK);
    REQUIRE(nle_raster_filter_denoise(doc, 1, 0.4f) == NLE_OK);
    REQUIRE(nle_raster_filter_vignette(doc, 1, 0.3f, 0.5f) == NLE_OK);
    REQUIRE(nle_raster_auto_subject_mask(doc, 1, 0.35f, 2.0f) == NLE_OK);

    // Transform, Crop, Resize
    REQUIRE(nle_raster_transform_layer(doc, 1, 4.0f, -4.0f, 1.1f, 1.1f, 15.0f, 1, 0) == NLE_OK);
    REQUIRE(nle_raster_crop(doc, 16, 16, 96, 96) == NLE_OK);
    REQUIRE(nle_raster_width(doc) == 96 && nle_raster_height(doc) == 96);
    REQUIRE(nle_raster_resize_image(doc, 64, 64, 2) == NLE_OK);
    REQUIRE(nle_raster_width(doc) == 64 && nle_raster_height(doc) == 64);

    nle_raster_destroy(doc);
    std::cout << "[PASS] Selection + Contours + 6 Filters + Subject Cutout + Transform + Crop + Resize\n";
}

int main() {
    test_catmull_rom_brush_clone_heal_fill_gradient_eyedropper();
    test_selection_geometry_filters_and_subject_cutout();
    std::cout << "[nle_ps_tools_tests] ALL PASSED\n";
    return 0;
}
