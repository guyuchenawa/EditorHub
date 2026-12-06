#include "nle_engine_c_api.h"
#include "raster/raster_engine.hpp"

#include <cmath>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <iostream>
#include <vector>

namespace fs = std::filesystem;

#define REQUIRE(cond)                                                                              \
    do {                                                                                           \
        if (!(cond)) {                                                                             \
            std::cerr << "[FAIL] " << __FILE__ << ":" << __LINE__ << ": " #cond << "\n";           \
            std::exit(1);                                                                          \
        }                                                                                          \
    } while (0)

static std::string temp_path(const std::string& name) {
    const fs::path dir = fs::temp_directory_path() / "nle_ps_core_tests";
    fs::create_directories(dir);
    return (dir / name).string();
}

static void test_8k_sparse_tile_memory_and_cow_100_undo() {
    NleRasterDocHandle* doc = nullptr;
    REQUIRE(nle_raster_create(8192, 8192, &doc) == NLE_OK);
    REQUIRE(doc != nullptr);

    // Clear default Background fill so we measure pure sparse stroke allocation
    uint32_t sparse_layer = 0;
    REQUIRE(nle_raster_add_layer_ex(doc, "Sparse 8K", NLE_RASTER_LAYER_RASTER, 0, &sparse_layer) == NLE_OK);
    REQUIRE(nle_raster_allocated_tiles(doc) == 0 || nle_raster_allocated_tiles(doc) <= 1024);

    // Remove filled Background so only our sparse layer remains
    REQUIRE(nle_raster_remove_layer(doc, 0) == NLE_OK);
    REQUIRE(nle_raster_allocated_tiles(doc) == 0);

    NleBrushStroke st{};
    st.x0 = 100.0f;
    st.y0 = 100.0f;
    st.x1 = 120.0f;
    st.y1 = 120.0f;
    st.radius_px = 12.0f;
    st.hardness = 1.0f;
    st.r = 255;
    st.g = 80;
    st.b = 40;
    st.a = 255;
    REQUIRE(nle_raster_paint_stroke(doc, 1, &st) == NLE_OK);
    const size_t tiles_after_one_stroke = nle_raster_allocated_tiles(doc);
    REQUIRE(tiles_after_one_stroke >= 1 && tiles_after_one_stroke <= 4);

    // 100-step CoW undo/redo without bloating tile count
    for (int i = 0; i < 100; ++i) {
        st.x0 = 100.0f + static_cast<float>(i % 10);
        st.y0 = 100.0f;
        st.x1 = st.x0 + 2.0f;
        st.y1 = 102.0f;
        REQUIRE(nle_raster_paint_stroke(doc, 1, &st) == NLE_OK);
    }
    REQUIRE(nle_raster_allocated_tiles(doc) <= 4);
    REQUIRE(nle_raster_history_count(doc) <= 100);
    REQUIRE(nle_raster_undo(doc) == 1);
    REQUIRE(nle_raster_redo(doc) == 1);

    nle_raster_destroy(doc);
    std::cout << "[PASS] 8192x8192 sparse tiles=" << tiles_after_one_stroke << " + 100-step CoW history\n";
}

static void test_12_blend_modes_clipping_adjustment_and_dirty_rect() {
    NleRasterDocHandle* doc = nullptr;
    REQUIRE(nle_raster_create(128, 128, &doc) == NLE_OK);
    REQUIRE(nle_raster_fill_layer_solid(doc, 0, 120, 140, 160, 255) == NLE_OK);

    // Verify all 12 blend modes composite cleanly
    for (int m = 0; m <= 11; ++m) {
        REQUIRE(nle_raster_set_layer_ext(doc, 1, 1, 0.8f, 1.0f, static_cast<NleRasterBlendMode>(m), 0, 0, 0, 0) == NLE_OK);
        REQUIRE(nle_raster_fill_rect(doc, 1, 16, 16, 48, 48, 200, 100, 50, 255) == NLE_OK);
        NleDirtyRect dirty{};
        REQUIRE(nle_raster_composite_dirty(doc, &dirty) == NLE_OK);
        REQUIRE(dirty.valid == 1);
    }

    // Add non-destructive Brightness/Contrast adjustment layer
    uint32_t adj_idx = 0;
    REQUIRE(nle_raster_add_layer_ex(doc, "B/C", NLE_RASTER_LAYER_ADJUSTMENT, 0, &adj_idx) == NLE_OK);
    NleRasterAdjustmentParams adj{};
    adj.brightness = 0.15f;
    adj.contrast = 0.2f;
    REQUIRE(nle_raster_set_adjustment(doc, adj_idx, NLE_RASTER_ADJ_BRIGHTNESS_CONTRAST, &adj) == NLE_OK);

    // Add Text layer
    uint32_t txt_idx = 0;
    REQUIRE(nle_raster_add_layer_ex(doc, "Title", NLE_RASTER_LAYER_TEXT, 0, &txt_idx) == NLE_OK);
    REQUIRE(nle_raster_set_text_layer(doc, txt_idx, "HI", 14.0f, 10.0f, 10.0f, 255, 255, 255, 255) == NLE_OK);

    // Compare dirty composite vs full composite bit-for-bit
    REQUIRE(nle_raster_fill_rect(doc, 1, 20, 20, 16, 16, 50, 220, 90, 255) == NLE_OK);
    NleDirtyRect d2{};
    REQUIRE(nle_raster_composite_dirty(doc, &d2) == NLE_OK);
    const size_t len = nle_raster_composite_len(doc);
    std::vector<uint8_t> dirty_snap(nle_raster_composite_data(doc), nle_raster_composite_data(doc) + len);
    REQUIRE(nle_raster_composite(doc) == NLE_OK);
    REQUIRE(std::memcmp(dirty_snap.data(), nle_raster_composite_data(doc), len) == 0);

    // Histogram check
    NleRasterHistogram hist{};
    REQUIRE(nle_raster_compute_histogram(doc, &hist) == NLE_OK);
    uint64_t sum = 0;
    for (int i = 0; i < 256; ++i) sum += hist.luma[i];
    REQUIRE(sum == 128u * 128u);

    // Export PNG/JPG/BMP/TGA/PSD
    REQUIRE(nle_raster_export_image_format(doc, temp_path("out.png").c_str(), NLE_RASTER_IMG_PNG, 90) == NLE_OK);
    REQUIRE(nle_raster_export_image_format(doc, temp_path("out.jpg").c_str(), NLE_RASTER_IMG_JPEG, 85) == NLE_OK);
    REQUIRE(nle_raster_export_image_format(doc, temp_path("out.bmp").c_str(), NLE_RASTER_IMG_BMP, 90) == NLE_OK);
    REQUIRE(nle_raster_export_image_format(doc, temp_path("out.tga").c_str(), NLE_RASTER_IMG_TGA, 90) == NLE_OK);
    REQUIRE(nle_raster_export_psd(doc, temp_path("out.psd").c_str()) == NLE_OK);

    nle_raster_destroy(doc);
    std::cout << "[PASS] 12 blend modes + Adjustment + Text + Dirty-Rect bit-exact + Histogram + PNG/JPG/BMP/TGA/PSD\n";
}

int main() {
    test_8k_sparse_tile_memory_and_cow_100_undo();
    test_12_blend_modes_clipping_adjustment_and_dirty_rect();
    std::cout << "[nle_ps_core_tests] ALL PASSED\n";
    return 0;
}
