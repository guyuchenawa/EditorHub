#pragma once

#include "nle_engine_c_api.h"

#include <cstdint>

namespace nle::raster {

class RasterDocument;

enum class ResizeInterp : uint32_t {
    Bilinear = 0,
    Bicubic = 1,
    Lanczos3 = 2,
};

NleStatus crop_document(RasterDocument& doc, uint32_t x, uint32_t y, uint32_t w, uint32_t h);
NleStatus resize_image(RasterDocument& doc, uint32_t new_w, uint32_t new_h, ResizeInterp interp);
NleStatus resize_canvas(RasterDocument& doc, uint32_t new_w, uint32_t new_h, uint32_t anchor_x, uint32_t anchor_y);
NleStatus transform_layer(
    RasterDocument& doc,
    uint32_t layer_index,
    float dx,
    float dy,
    float scale_x,
    float scale_y,
    float angle_deg,
    bool flip_h,
    bool flip_v
);

NleStatus filter_gaussian_blur(RasterDocument& doc, uint32_t layer_index, float radius_px);
NleStatus filter_motion_blur(RasterDocument& doc, uint32_t layer_index, float angle_deg, float distance_px);
NleStatus filter_usm_sharpen(RasterDocument& doc, uint32_t layer_index, float amount, float radius_px, float threshold);
NleStatus filter_high_pass(RasterDocument& doc, uint32_t layer_index, float radius_px);
NleStatus filter_denoise(RasterDocument& doc, uint32_t layer_index, float strength);
NleStatus filter_vignette(RasterDocument& doc, uint32_t layer_index, float amount, float midpoint);

NleStatus auto_subject_mask(RasterDocument& doc, uint32_t layer_index, float tolerance, float feather_px);

} // namespace nle::raster
