#pragma once

#include "nle_engine_c_api.h"

#include <cstdint>
#include <string>
#include <vector>

namespace nle::processing {

bool has_stb_image_write() noexcept;

/** Encodes a contiguous RGBA8 buffer into PNG bytes (uses stb_image_write when available). */
NleStatus encode_rgba8_to_png(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    std::vector<uint8_t>& out_png
);

/** Encodes a binary buffer to standard RFC 4648 Base64 ASCII. */
std::string encode_base64(const uint8_t* data, size_t len);

/** Encodes RGBA8 directly to a Base64-encoded PNG string for AI I2V pipelines. */
NleStatus encode_rgba8_to_base64_png(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    std::string& out_base64
);

} // namespace nle::processing
