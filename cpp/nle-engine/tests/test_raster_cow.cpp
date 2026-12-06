#include "nle_engine_c_api.h"
#include "raster/raster_engine.hpp"

#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <vector>

namespace {

int g_failures = 0;

#define EXPECT(cond)                                                                 \
    do {                                                                             \
        if (!(cond)) {                                                               \
            std::fprintf(stderr, "[FAIL] %s:%d: %s\n", __FILE__, __LINE__, #cond); \
            ++g_failures;                                                            \
        }                                                                            \
    } while (0)

uint8_t sample(const uint8_t* rgba, uint32_t width, uint32_t x, uint32_t y, int ch) {
    return rgba[(static_cast<size_t>(y) * width + x) * 4 + static_cast<size_t>(ch)];
}

void test_8192_sparse_memory() {
    nle::raster::RasterDocument doc(8192, 8192);
    EXPECT(doc.width() == 8192 && doc.height() == 8192);
    EXPECT(doc.allocated_tile_count() == 0);
    EXPECT(doc.estimated_sparse_bytes() < (1ull << 20)); // no composite / no tiles yet

    NleBrushStroke stroke{};
    stroke.x0 = 100.0f;
    stroke.y0 = 100.0f;
    stroke.x1 = 140.0f;
    stroke.y1 = 140.0f;
    stroke.radius_px = 20.0f;
    stroke.hardness = 1.0f;
    stroke.r = 255;
    stroke.g = 0;
    stroke.b = 0;
    stroke.a = 255;
    stroke.flow = 1.0f;
    stroke.spacing = 4.0f;
    EXPECT(doc.paint_stroke(1, stroke) == NLE_OK);

    const size_t tiles = doc.allocated_tile_count();
    EXPECT(tiles >= 1 && tiles <= 4);
    const size_t sparse_bytes = doc.estimated_sparse_bytes();
    const size_t full_rgba = static_cast<size_t>(8192) * 8192 * 4; // 256 MiB
    EXPECT(sparse_bytes < (8ull << 20)); // paint tiles only; composite still lazy
    EXPECT(sparse_bytes * 16 < full_rgba);

    // Second stroke far away still stays sparse
    stroke.x0 = 4000.0f;
    stroke.y0 = 4000.0f;
    stroke.x1 = 4040.0f;
    stroke.y1 = 4040.0f;
    EXPECT(doc.paint_stroke(1, stroke) == NLE_OK);
    EXPECT(doc.allocated_tile_count() <= 8);
    EXPECT(doc.estimated_sparse_bytes() < (16ull << 20));
}

void test_cow_undo_isolation() {
    nle::raster::RasterDocument doc(512, 512);
    EXPECT(doc.allocated_tile_count() == 0);

    NleBrushStroke stroke{};
    stroke.x0 = 40.0f;
    stroke.y0 = 40.0f;
    stroke.x1 = 40.0f;
    stroke.y1 = 40.0f;
    stroke.radius_px = 8.0f;
    stroke.hardness = 1.0f;
    stroke.r = 10;
    stroke.g = 20;
    stroke.b = 30;
    stroke.a = 255;
    stroke.flow = 1.0f;
    stroke.spacing = 1.0f;
    EXPECT(doc.paint_stroke(1, stroke) == NLE_OK);
    EXPECT(doc.layers().size() >= 2);
    EXPECT(!doc.layers()[1].color.empty());

    const auto tile_it = doc.layers()[1].color.begin();
    EXPECT(tile_it != doc.layers()[1].color.end());
    const std::shared_ptr<nle::raster::RgbaTile> first_tile = tile_it->second;
    EXPECT(first_tile.use_count() >= 1);

    // Sample the dab center inside the 256² tile (world 40,40 → local 40,40 on tile 0,0).
    constexpr size_t kPx = (40ull * nle::raster::kTileSize + 40ull) * 4ull;
    EXPECT(first_tile->pixels[kPx + 0] == 10);
    EXPECT(first_tile->pixels[kPx + 1] == 20);
    EXPECT(first_tile->pixels[kPx + 2] == 30);
    EXPECT(first_tile->pixels[kPx + 3] == 255);

    // Snapshot now shares the painted tile with the live layer.
    doc.push_undo_snapshot();
    EXPECT(!doc.undo_stack().empty());
    EXPECT(first_tile.use_count() >= 2);

    const uint8_t before_r = first_tile->pixels[kPx + 0];
    const uint8_t before_g = first_tile->pixels[kPx + 1];
    const uint8_t before_b = first_tile->pixels[kPx + 2];

    // Overpaint the same tile; CoW must clone so the undo snapshot stays frozen.
    stroke.r = 200;
    stroke.g = 10;
    stroke.b = 10;
    EXPECT(doc.paint_stroke(1, stroke) == NLE_OK);

    EXPECT(first_tile->pixels[kPx + 0] == before_r);
    EXPECT(first_tile->pixels[kPx + 1] == before_g);
    EXPECT(first_tile->pixels[kPx + 2] == before_b);

    const auto live_it = doc.layers()[1].color.find(tile_it->first);
    EXPECT(live_it != doc.layers()[1].color.end());
    EXPECT(live_it->second.get() != first_tile.get());
    EXPECT(live_it->second->pixels[kPx + 0] == 200);
    EXPECT(live_it->second->pixels[kPx + 1] == 10);
    EXPECT(live_it->second->pixels[kPx + 2] == 10);

    EXPECT(doc.undo());
    EXPECT(doc.composite() == NLE_OK);
    const uint8_t* rgba = doc.composite_rgba_data();
    EXPECT(rgba != nullptr);
    EXPECT(sample(rgba, 512, 40, 40, 0) == 10);
    EXPECT(sample(rgba, 512, 40, 40, 1) == 20);
    EXPECT(sample(rgba, 512, 40, 40, 2) == 30);
}

uint8_t expected_blend(uint8_t dst, uint8_t src, NleRasterBlendMode mode) {
    const float d = static_cast<float>(dst) / 255.0f;
    const float s = static_cast<float>(src) / 255.0f;
    float o = s;
    switch (mode) {
        case NLE_RASTER_BLEND_MULTIPLY:
            o = d * s;
            break;
        case NLE_RASTER_BLEND_SCREEN:
            o = 1.0f - (1.0f - d) * (1.0f - s);
            break;
        case NLE_RASTER_BLEND_OVERLAY:
            o = (d < 0.5f) ? (2.0f * d * s) : (1.0f - 2.0f * (1.0f - d) * (1.0f - s));
            break;
        case NLE_RASTER_BLEND_ADD:
            o = std::min(1.0f, d + s);
            break;
        case NLE_RASTER_BLEND_NORMAL:
        default:
            o = s;
            break;
    }
    // Opaque src over opaque dst: out = blend(dst, src)
    return static_cast<uint8_t>(std::clamp(std::lrint(o * 255.0f), 0L, 255L));
}

void test_blend_pixel_exactness() {
    struct Case {
        NleRasterBlendMode mode;
        uint8_t dst_r;
        uint8_t src_r;
    };
    const Case cases[] = {
        {NLE_RASTER_BLEND_NORMAL, 64, 200},
        {NLE_RASTER_BLEND_MULTIPLY, 128, 64},
        {NLE_RASTER_BLEND_SCREEN, 64, 128},
        {NLE_RASTER_BLEND_OVERLAY, 64, 200},
        {NLE_RASTER_BLEND_OVERLAY, 200, 64},
        {NLE_RASTER_BLEND_ADD, 180, 100},
    };

    for (const Case& c : cases) {
        nle::raster::RasterDocument doc(256, 256);
        EXPECT(doc.fill_layer_solid(0, c.dst_r, 0, 0, 255) == NLE_OK);
        EXPECT(doc.fill_layer_solid(1, c.src_r, 0, 0, 255) == NLE_OK);
        EXPECT(doc.set_layer_props(1, true, 1.0f, c.mode) == NLE_OK);
        EXPECT(doc.composite() == NLE_OK);
        const uint8_t* rgba = doc.composite_rgba_data();
        EXPECT(rgba != nullptr);
        const uint8_t got = sample(rgba, 256, 10, 10, 0);
        const uint8_t want = expected_blend(c.dst_r, c.src_r, c.mode);
        EXPECT(got == want);
        if (got != want) {
            std::fprintf(
                stderr,
                "  blend mode=%d dst=%u src=%u got=%u want=%u\n",
                static_cast<int>(c.mode),
                c.dst_r,
                c.src_r,
                got,
                want
            );
        }
    }
}

void test_c_abi_brush_and_sparse_smoke() {
    NleRasterDocHandle* doc = nullptr;
    EXPECT(nle_raster_create(1024, 1024, &doc) == NLE_OK && doc != nullptr);
    EXPECT(nle_raster_allocated_tiles(doc) == 0);

    NleBrushStroke stroke{};
    stroke.x0 = 20.0f;
    stroke.y0 = 20.0f;
    stroke.x1 = 80.0f;
    stroke.y1 = 20.0f;
    stroke.radius_px = 12.0f;
    stroke.hardness = 0.5f;
    stroke.r = 0;
    stroke.g = 255;
    stroke.b = 0;
    stroke.a = 200;
    stroke.flow = 0.85f;
    stroke.spacing = 3.0f;
    EXPECT(nle_raster_paint_stroke(doc, 1, &stroke) == NLE_OK);
    EXPECT(nle_raster_allocated_tiles(doc) >= 1);
    EXPECT(nle_raster_composite(doc) == NLE_OK);
    const uint8_t* rgba = nle_raster_composite_data(doc);
    EXPECT(rgba != nullptr);
    EXPECT(sample(rgba, 1024, 40, 20, 1) > 100);
    EXPECT(nle_raster_undo(doc) == 1u);
    EXPECT(nle_raster_composite(doc) == NLE_OK);
    EXPECT(sample(rgba, 1024, 40, 20, 1) < 80); // solid canvas bg
    nle_raster_destroy(doc);
}

} // namespace

int main() {
    test_8192_sparse_memory();
    test_cow_undo_isolation();
    test_blend_pixel_exactness();
    test_c_abi_brush_and_sparse_smoke();

    if (g_failures == 0) {
        std::printf("nle_raster_cow_tests passed\n");
        return 0;
    }
    std::fprintf(stderr, "[FAIL] %d assertion(s) failed in raster CoW suite\n", g_failures);
    return 1;
}
