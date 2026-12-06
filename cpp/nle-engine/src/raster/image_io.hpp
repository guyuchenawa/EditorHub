#pragma once

#include "nle_engine_c_api.h"

namespace nle::raster {

class RasterDocument;

/**
 * Exports a composited `RasterDocument` to PNG, JPEG, BMP, TGA, or multi-layer PSD
 * (via `stb_image_write.h` or `psd_codec`, with pure-C++ binary PPM fallback).
 */
NleStatus export_raster_image_format(
    RasterDocument& doc,
    const char* output_path_utf8,
    NleRasterImageFormat format,
    int quality_1_to_100
);

} // namespace nle::raster
