#pragma once

#include "interop/interop_common.hpp"
#include "raster/raster_engine.hpp"

#include <memory>

namespace nle::interop {

/**
 * Full-fidelity Photoshop PSD (8BPS v1) bidirectional codec:
 * - Import: RGB 8-bit & 16-bit (scaled to 8-bit), Layer and Mask Information
 *   (names, rects, opacity, visibility, blend modes, group section markers,
 *   layer masks channel -2), Raw (0) / RLE PackBits (1) / ZIP (2, 3), direct load
 *   into 256x256 CoW sparse tile RasterDocument + graceful downgrade warnings.
 * - Export: Standard 8BPS v1 RGB 8-bit PSD with RLE PackBits compressed layers,
 *   per-layer sparse mask channel (-2), AND flattened RLE Composite Image Data
 *   for native Photoshop / Premiere Pro / Windows Explorer preview.
 */
NleStatus import_psd_file(
    const char* input_psd_path_utf8,
    std::unique_ptr<nle::raster::RasterDocument>& out_doc,
    InteropReport& out_report
);

NleStatus export_psd_file(
    nle::raster::RasterDocument& doc,
    const char* output_psd_path_utf8,
    InteropReport& out_report
);

} // namespace nle::interop
