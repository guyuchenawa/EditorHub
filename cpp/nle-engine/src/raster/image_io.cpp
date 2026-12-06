#include "raster/image_io.hpp"
#include "raster/raster_engine.hpp"
#include "interop/psd_codec.hpp"
#include "processing/image_encode.hpp"

#include <algorithm>
#include <cstring>
#include <fstream>
#include <vector>

#ifdef NLE_HAS_STB_IMAGE_WRITE
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wunused-function"
#pragma GCC diagnostic ignored "-Wmissing-field-initializers"
#endif
#include "stb_image_write.h"
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic pop
#endif
#endif

namespace nle::raster {

namespace {

#ifdef NLE_HAS_STB_IMAGE_WRITE
void stb_vec_write(void* context, void* data, int size) {
    if (!context || !data || size <= 0) return;
    auto* buf = static_cast<std::vector<uint8_t>*>(context);
    const auto* bytes = static_cast<const uint8_t*>(data);
    buf->insert(buf->end(), bytes, bytes + size);
}
#endif

} // namespace

NleStatus export_raster_image_format(
    RasterDocument& doc,
    const char* output_path_utf8,
    NleRasterImageFormat format,
    int quality_1_to_100
) {
    if (!output_path_utf8 || output_path_utf8[0] == '\0') {
        return NLE_ERR_INVALID_ARG;
    }

    const NleStatus st = doc.composite();
    if (st != NLE_OK) {
        return st;
    }

    const uint32_t w = doc.width();
    const uint32_t h = doc.height();
    const uint8_t* rgba = doc.composite_rgba_data();
    const int qual = std::clamp(quality_1_to_100, 1, 100);

    if (format == NLE_RASTER_IMG_PNG) {
        return doc.export_png(output_path_utf8);
    }

    std::vector<uint8_t> encoded;
#ifdef NLE_HAS_STB_IMAGE_WRITE
    int ok = 0;
    if (format == NLE_RASTER_IMG_JPEG) {
        ok = stbi_write_jpg_to_func(
            stb_vec_write, &encoded, static_cast<int>(w), static_cast<int>(h), 4, rgba, qual);
    } else if (format == NLE_RASTER_IMG_BMP) {
        ok = stbi_write_bmp_to_func(
            stb_vec_write, &encoded, static_cast<int>(w), static_cast<int>(h), 4, rgba);
    } else if (format == NLE_RASTER_IMG_TGA) {
        ok = stbi_write_tga_to_func(
            stb_vec_write, &encoded, static_cast<int>(w), static_cast<int>(h), 4, rgba);
    } else {
        return NLE_ERR_INVALID_ARG;
    }
    if (ok == 0 || encoded.empty()) {
        return NLE_ERR_IO;
    }
#else
    (void)qual;
    // Pure-C++ binary PPM (P6) fallback when stb_image_write is disabled
    const std::string hdr = "P6\n" + std::to_string(w) + " " + std::to_string(h) + "\n255\n";
    encoded.reserve(hdr.size() + static_cast<size_t>(w) * h * 3);
    encoded.insert(encoded.end(), hdr.begin(), hdr.end());
    for (size_t i = 0; i < static_cast<size_t>(w) * h; ++i) {
        encoded.push_back(rgba[i * 4 + 0]);
        encoded.push_back(rgba[i * 4 + 1]);
        encoded.push_back(rgba[i * 4 + 2]);
    }
#endif

    std::ofstream out(output_path_utf8, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) {
        return NLE_ERR_IO;
    }
    out.write(reinterpret_cast<const char*>(encoded.data()), static_cast<std::streamsize>(encoded.size()));
    return out.good() ? NLE_OK : NLE_ERR_IO;
}

} // namespace nle::raster
