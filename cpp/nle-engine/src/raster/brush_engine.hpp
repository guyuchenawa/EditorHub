#pragma once

#include "nle_engine_c_api.h"

#include <cstdint>
#include <vector>

namespace nle::raster {

class RasterDocument;

enum class RasterToolKind : uint32_t {
    Brush = 0,
    Pencil = 1,
    Eraser = 2,
    CloneStamp = 3,
    SpotHealing = 4,
};

struct ToolParams {
    RasterToolKind tool = RasterToolKind::Brush;
    float size_px = 16.0f;
    float roundness = 1.0f;
    float hardness = 0.75f;
    float flow = 1.0f;
    float opacity = 1.0f;
    float spacing = 0.25f;
    float pressure = 1.0f;
    uint8_t r = 10;
    uint8_t g = 132;
    uint8_t b = 255;
    uint8_t a = 255;
    bool paint_mask = false;
    float clone_src_x = 0.0f;
    float clone_src_y = 0.0f;
    bool clone_aligned = true;
};

struct StrokePoint {
    float x = 0.0f;
    float y = 0.0f;
    float pressure = 1.0f;
};

/**
 * Stateful Catmull-Rom spline-smoothed brush/retouch stroke session.
 * Eliminates jagged polylines at high pointer speeds and isolates each stroke
 * cleanly between `stroke_begin` -> `stroke_move` -> `stroke_end`.
 */
struct StrokeSession {
    bool active = false;
    uint32_t layer_index = 0;
    ToolParams params{};
    std::vector<StrokePoint> pts;
    float start_x = 0.0f;
    float start_y = 0.0f;
    float spacing_carry = 0.0f;
    std::vector<uint8_t> clone_snapshot; // optional snapshot for Clone Stamp
};

NleStatus stroke_begin(
    RasterDocument& doc,
    uint32_t layer_index,
    float x,
    float y,
    const ToolParams& params
);

NleStatus stroke_move(
    RasterDocument& doc,
    float x,
    float y,
    float pressure
);

NleStatus stroke_end(RasterDocument& doc);

NleStatus flood_fill(
    RasterDocument& doc,
    uint32_t layer_index,
    uint32_t x,
    uint32_t y,
    uint8_t r,
    uint8_t g,
    uint8_t b,
    uint8_t a,
    uint8_t tolerance,
    bool contiguous
);

NleStatus apply_gradient(
    RasterDocument& doc,
    uint32_t layer_index,
    float x0,
    float y0,
    float x1,
    float y1,
    uint8_t r0,
    uint8_t g0,
    uint8_t b0,
    uint8_t a0,
    uint8_t r1,
    uint8_t g1,
    uint8_t b1,
    uint8_t a1,
    bool radial
);

NleStatus sample_eyedropper(
    const RasterDocument& doc,
    uint32_t x,
    uint32_t y,
    uint32_t sample_size_1_3_5,
    uint8_t out_rgba[4]
);

} // namespace nle::raster
