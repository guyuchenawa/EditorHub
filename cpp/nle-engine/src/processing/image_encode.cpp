#include "processing/image_encode.hpp"

#include <algorithm>
#include <cstring>

#if defined(NLE_HAS_STB_IMAGE_WRITE)
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wmissing-field-initializers"
#pragma GCC diagnostic ignored "-Wunused-function"
#pragma GCC diagnostic ignored "-Wsign-compare"
#pragma GCC diagnostic ignored "-Wdeprecated-declarations"
#endif
#define STB_IMAGE_WRITE_IMPLEMENTATION
#define STBI_WRITE_NO_STDIO
#include "stb_image_write.h"
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic pop
#endif
#endif

namespace nle::processing {

namespace {

#if defined(NLE_HAS_STB_IMAGE_WRITE)
void stb_write_vec_callback(void* context, void* data, int size) {
    if (!context || !data || size <= 0) {
        return;
    }
    auto* vec = static_cast<std::vector<uint8_t>*>(context);
    const auto* bytes = static_cast<const uint8_t*>(data);
    vec->insert(vec->end(), bytes, bytes + size);
}
#else
void append_be32(std::vector<uint8_t>& out, uint32_t v) {
    out.push_back(static_cast<uint8_t>((v >> 24) & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 16) & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 8) & 0xFFu));
    out.push_back(static_cast<uint8_t>(v & 0xFFu));
}

uint32_t crc32_ieee(const uint8_t* data, size_t len) noexcept {
    uint32_t crc = 0xFFFFFFFFu;
    for (size_t i = 0; i < len; ++i) {
        crc ^= static_cast<uint32_t>(data[i]);
        for (int b = 0; b < 8; ++b) {
            const uint32_t mask = -(crc & 1u);
            crc = (crc >> 1) ^ (0xEDB88320u & mask);
        }
    }
    return ~crc;
}

uint32_t adler32_calc(const uint8_t* data, size_t len) noexcept {
    uint32_t a = 1;
    uint32_t b = 0;
    for (size_t i = 0; i < len; ++i) {
        a = (a + data[i]) % 65521u;
        b = (b + a) % 65521u;
    }
    return (b << 16) | a;
}

void append_png_chunk(std::vector<uint8_t>& out, const char type[4], const uint8_t* data, size_t len) {
    append_be32(out, static_cast<uint32_t>(len));
    const size_t type_start = out.size();
    out.insert(out.end(), type, type + 4);
    if (data && len > 0) {
        out.insert(out.end(), data, data + len);
    }
    const uint32_t crc = crc32_ieee(out.data() + type_start, 4 + len);
    append_be32(out, crc);
}
#endif

} // namespace

bool has_stb_image_write() noexcept {
#if defined(NLE_HAS_STB_IMAGE_WRITE)
    return true;
#else
    return false;
#endif
}

NleStatus encode_rgba8_to_png(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    std::vector<uint8_t>& out_png
) {
    out_png.clear();
    if (!rgba || width == 0 || height == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    const uint64_t row_bytes = static_cast<uint64_t>(width) * 4ULL;
    if (row_bytes > 0x7FFFFFFFULL) {
        return NLE_ERR_INVALID_ARG;
    }

#if defined(NLE_HAS_STB_IMAGE_WRITE)
    out_png.reserve(static_cast<size_t>(width) * static_cast<size_t>(height) * 2 + 128);
    const int ok = stbi_write_png_to_func(
        stb_write_vec_callback,
        &out_png,
        static_cast<int>(width),
        static_cast<int>(height),
        4,
        rgba,
        static_cast<int>(row_bytes)
    );
    return (ok != 0 && !out_png.empty()) ? NLE_OK : NLE_ERR_INTERNAL;
#else
    // Minimal RFC 2083 + stored-DEFLATE PNG fallback when stb_image_write.h is disabled
    static constexpr uint8_t kSig[8] = {137, 80, 78, 71, 13, 10, 26, 10};
    out_png.insert(out_png.end(), kSig, kSig + 8);

    std::vector<uint8_t> ihdr;
    ihdr.reserve(13);
    append_be32(ihdr, width);
    append_be32(ihdr, height);
    ihdr.push_back(8); // bit depth
    ihdr.push_back(6); // RGBA
    ihdr.push_back(0);
    ihdr.push_back(0);
    ihdr.push_back(0);
    append_png_chunk(out_png, "IHDR", ihdr.data(), ihdr.size());

    std::vector<uint8_t> raw;
    raw.reserve(static_cast<size_t>(height) * (static_cast<size_t>(row_bytes) + 1));
    for (uint32_t y = 0; y < height; ++y) {
        raw.push_back(0); // filter type None
        const uint8_t* row = rgba + static_cast<size_t>(y) * static_cast<size_t>(row_bytes);
        raw.insert(raw.end(), row, row + static_cast<size_t>(row_bytes));
    }

    std::vector<uint8_t> zlib;
    zlib.push_back(0x78);
    zlib.push_back(0x01);
    size_t offset = 0;
    while (offset < raw.size()) {
        const size_t chunk_len = std::min<size_t>(65535, raw.size() - offset);
        const uint8_t is_final = (offset + chunk_len >= raw.size()) ? 1u : 0u;
        zlib.push_back(is_final);
        const uint16_t len16 = static_cast<uint16_t>(chunk_len);
        const uint16_t nlen16 = static_cast<uint16_t>(~len16);
        zlib.push_back(static_cast<uint8_t>(len16 & 0xFFu));
        zlib.push_back(static_cast<uint8_t>((len16 >> 8) & 0xFFu));
        zlib.push_back(static_cast<uint8_t>(nlen16 & 0xFFu));
        zlib.push_back(static_cast<uint8_t>((nlen16 >> 8) & 0xFFu));
        zlib.insert(zlib.end(), raw.begin() + static_cast<std::ptrdiff_t>(offset),
                    raw.begin() + static_cast<std::ptrdiff_t>(offset + chunk_len));
        offset += chunk_len;
    }
    append_be32(zlib, adler32_calc(raw.data(), raw.size()));
    append_png_chunk(out_png, "IDAT", zlib.data(), zlib.size());
    append_png_chunk(out_png, "IEND", nullptr, 0);
    return NLE_OK;
#endif
}

std::string encode_base64(const uint8_t* data, size_t len) {
    static constexpr char kAlphabet[] =
        "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    if (!data || len == 0) {
        return {};
    }
    std::string out;
    out.reserve(((len + 2) / 3) * 4);
    size_t i = 0;
    while (i + 3 <= len) {
        const uint32_t v = (static_cast<uint32_t>(data[i]) << 16) |
                           (static_cast<uint32_t>(data[i + 1]) << 8) |
                           static_cast<uint32_t>(data[i + 2]);
        out.push_back(kAlphabet[(v >> 18) & 0x3Fu]);
        out.push_back(kAlphabet[(v >> 12) & 0x3Fu]);
        out.push_back(kAlphabet[(v >> 6) & 0x3Fu]);
        out.push_back(kAlphabet[v & 0x3Fu]);
        i += 3;
    }
    const size_t rem = len - i;
    if (rem == 1) {
        const uint32_t v = static_cast<uint32_t>(data[i]) << 16;
        out.push_back(kAlphabet[(v >> 18) & 0x3Fu]);
        out.push_back(kAlphabet[(v >> 12) & 0x3Fu]);
        out.push_back('=');
        out.push_back('=');
    } else if (rem == 2) {
        const uint32_t v = (static_cast<uint32_t>(data[i]) << 16) |
                           (static_cast<uint32_t>(data[i + 1]) << 8);
        out.push_back(kAlphabet[(v >> 18) & 0x3Fu]);
        out.push_back(kAlphabet[(v >> 12) & 0x3Fu]);
        out.push_back(kAlphabet[(v >> 6) & 0x3Fu]);
        out.push_back('=');
    }
    return out;
}

NleStatus encode_rgba8_to_base64_png(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    std::string& out_base64
) {
    out_base64.clear();
    std::vector<uint8_t> png;
    const NleStatus st = encode_rgba8_to_png(rgba, width, height, png);
    if (st != NLE_OK) {
        return st;
    }
    out_base64 = encode_base64(png.data(), png.size());
    return NLE_OK;
}

} // namespace nle::processing
