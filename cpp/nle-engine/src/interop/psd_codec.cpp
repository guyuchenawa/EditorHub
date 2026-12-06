#include "interop/psd_codec.hpp"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <fstream>
#include <string>
#include <vector>

namespace nle::interop {

namespace {

void write_be16(std::vector<uint8_t>& dst, uint16_t v) {
    dst.push_back(static_cast<uint8_t>((v >> 8) & 0xFFu));
    dst.push_back(static_cast<uint8_t>(v & 0xFFu));
}

void write_be32(std::vector<uint8_t>& dst, uint32_t v) {
    dst.push_back(static_cast<uint8_t>((v >> 24) & 0xFFu));
    dst.push_back(static_cast<uint8_t>((v >> 16) & 0xFFu));
    dst.push_back(static_cast<uint8_t>((v >> 8) & 0xFFu));
    dst.push_back(static_cast<uint8_t>(v & 0xFFu));
}

uint16_t read_be16(const uint8_t* p) noexcept {
    return static_cast<uint16_t>((static_cast<uint16_t>(p[0]) << 8) | static_cast<uint16_t>(p[1]));
}

int16_t read_be16s(const uint8_t* p) noexcept {
    return static_cast<int16_t>(read_be16(p));
}

uint32_t read_be32(const uint8_t* p) noexcept {
    return (static_cast<uint32_t>(p[0]) << 24) |
           (static_cast<uint32_t>(p[1]) << 16) |
           (static_cast<uint32_t>(p[2]) << 8) |
           static_cast<uint32_t>(p[3]);
}

int32_t read_be32s(const uint8_t* p) noexcept {
    return static_cast<int32_t>(read_be32(p));
}

// PackBits RLE encoder (TIFF/Photoshop standard)
void packbits_encode_row(const uint8_t* row, size_t len, std::vector<uint8_t>& out) {
    size_t i = 0;
    while (i < len) {
        // Check for a run of identical bytes (min length 3)
        size_t run = 1;
        while (i + run < len && run < 128 && row[i + run] == row[i]) {
            ++run;
        }
        if (run >= 3) {
            out.push_back(static_cast<uint8_t>(static_cast<int8_t>(1 - static_cast<int>(run))));
            out.push_back(row[i]);
            i += run;
        } else {
            const size_t lit_start = i;
            size_t lit_len = 0;
            while (i < len && lit_len < 128) {
                size_t ahead_run = 1;
                while (i + ahead_run < len && ahead_run < 3 && row[i + ahead_run] == row[i]) {
                    ++ahead_run;
                }
                if (ahead_run >= 3 && lit_len > 0) {
                    break;
                }
                ++i;
                ++lit_len;
            }
            out.push_back(static_cast<uint8_t>(lit_len - 1));
            out.insert(out.end(), row + lit_start, row + lit_start + lit_len);
        }
    }
}

bool packbits_decode_row(const uint8_t* src, size_t src_len, uint8_t* dst, size_t dst_len) {
    size_t si = 0;
    size_t di = 0;
    while (si < src_len && di < dst_len) {
        const int8_t n = static_cast<int8_t>(src[si++]);
        if (n >= 0) {
            const size_t count = static_cast<size_t>(n) + 1;
            if (si + count > src_len) return false;
            const size_t copy_n = std::min(count, dst_len - di);
            std::memcpy(dst + di, src + si, copy_n);
            si += count;
            di += copy_n;
        } else if (n != -128) {
            const size_t count = static_cast<size_t>(1 - static_cast<int>(n));
            if (si >= src_len) return false;
            const uint8_t val = src[si++];
            const size_t fill_n = std::min(count, dst_len - di);
            std::memset(dst + di, val, fill_n);
            di += fill_n;
        }
    }
    return di == dst_len;
}

// Decodes a PSD channel payload (compression 0=Raw, 1=RLE, 2=ZIP, 3=ZIP+Prediction) into 8-bit plane
bool decode_psd_channel_plane(
    const uint8_t* data,
    size_t data_len,
    uint32_t width,
    uint32_t height,
    uint16_t depth,
    std::vector<uint8_t>& out_u8,
    InteropReport& report
) {
    out_u8.clear();
    if (width == 0 || height == 0) {
        return true;
    }
    if (data_len < 2 || (depth != 8 && depth != 16)) {
        return false;
    }
    const size_t bps = (depth == 16) ? 2u : 1u;
    const size_t row_bytes = static_cast<size_t>(width) * bps;
    const size_t total_raw = row_bytes * static_cast<size_t>(height);
    if (total_raw > 128u * 1024u * 1024u) {
        return false;
    }

    const uint16_t comp = read_be16(data);
    std::vector<uint8_t> raw(total_raw, 0);

    if (comp == 0) { // Raw
        if (2 + total_raw > data_len) return false;
        std::memcpy(raw.data(), data + 2, total_raw);
    } else if (comp == 1) { // RLE PackBits
        const size_t table_bytes = static_cast<size_t>(height) * 2;
        if (2 + table_bytes > data_len) return false;
        size_t pos = 2 + table_bytes;
        for (uint32_t y = 0; y < height; ++y) {
            const uint16_t rle_len = read_be16(data + 2 + static_cast<size_t>(y) * 2);
            if (pos + rle_len > data_len) return false;
            if (!packbits_decode_row(data + pos, rle_len, raw.data() + static_cast<size_t>(y) * row_bytes, row_bytes)) {
                return false;
            }
            pos += rle_len;
        }
    } else if (comp == 2 || comp == 3) { // ZIP without / with horizontal prediction
        if (!has_miniz()) {
            report.add_warning("PSD ZIP-compressed channel skipped because miniz is not compiled.");
            return false;
        }
        if (!inflate_zlib_buffer(data + 2, data_len - 2, raw, total_raw) || raw.size() != total_raw) {
            return false;
        }
        if (comp == 3) {
            // Undo horizontal differencing predictor per scanline
            if (depth == 8) {
                for (uint32_t y = 0; y < height; ++y) {
                    uint8_t* row = raw.data() + static_cast<size_t>(y) * width;
                    for (uint32_t x = 1; x < width; ++x) {
                        row[x] = static_cast<uint8_t>(row[x] + row[x - 1]);
                    }
                }
            } else {
                for (uint32_t y = 0; y < height; ++y) {
                    uint8_t* row = raw.data() + static_cast<size_t>(y) * row_bytes;
                    for (uint32_t x = 1; x < width; ++x) {
                        const uint16_t prev = read_be16(row + static_cast<size_t>(x - 1) * 2);
                        const uint16_t diff = read_be16(row + static_cast<size_t>(x) * 2);
                        const uint16_t sum = static_cast<uint16_t>(prev + diff);
                        row[static_cast<size_t>(x) * 2] = static_cast<uint8_t>((sum >> 8) & 0xFFu);
                        row[static_cast<size_t>(x) * 2 + 1] = static_cast<uint8_t>(sum & 0xFFu);
                    }
                }
            }
        }
    } else {
        return false;
    }

    const size_t px_count = static_cast<size_t>(width) * height;
    out_u8.resize(px_count);
    if (depth == 8) {
        std::memcpy(out_u8.data(), raw.data(), px_count);
    } else {
        // Scale 16-bit big-endian channel cleanly to 8-bit (high byte)
        for (size_t i = 0; i < px_count; ++i) {
            out_u8[i] = raw[i * 2];
        }
    }
    return true;
}

std::vector<uint8_t> encode_psd_channel_rle(const uint8_t* plane, uint32_t width, uint32_t height) {
    std::vector<uint8_t> out;
    write_be16(out, 1); // Compression = 1 (RLE PackBits)
    const size_t table_offset = out.size();
    out.resize(table_offset + static_cast<size_t>(height) * 2, 0);

    std::vector<uint8_t> row_buf;
    row_buf.reserve(static_cast<size_t>(width) + 16);
    for (uint32_t y = 0; y < height; ++y) {
        row_buf.clear();
        packbits_encode_row(plane + static_cast<size_t>(y) * width, width, row_buf);
        const uint16_t rlen = static_cast<uint16_t>(row_buf.size());
        out[table_offset + static_cast<size_t>(y) * 2 + 0] = static_cast<uint8_t>((rlen >> 8) & 0xFFu);
        out[table_offset + static_cast<size_t>(y) * 2 + 1] = static_cast<uint8_t>(rlen & 0xFFu);
        out.insert(out.end(), row_buf.begin(), row_buf.end());
    }
    return out;
}

NleRasterBlendMode psd_blend_key_to_enum(const char key[4], bool& out_supported) {
    out_supported = true;
    if (std::memcmp(key, "norm", 4) == 0 || std::memcmp(key, "pass", 4) == 0) return NLE_RASTER_BLEND_NORMAL;
    if (std::memcmp(key, "mul ", 4) == 0) return NLE_RASTER_BLEND_MULTIPLY;
    if (std::memcmp(key, "scrn", 4) == 0) return NLE_RASTER_BLEND_SCREEN;
    if (std::memcmp(key, "over", 4) == 0) return NLE_RASTER_BLEND_OVERLAY;
    if (std::memcmp(key, "lddg", 4) == 0 || std::memcmp(key, "add ", 4) == 0) return NLE_RASTER_BLEND_ADD;
    if (std::memcmp(key, "sLit", 4) == 0) return NLE_RASTER_BLEND_SOFT_LIGHT;
    if (std::memcmp(key, "hLit", 4) == 0) return NLE_RASTER_BLEND_HARD_LIGHT;
    if (std::memcmp(key, "dark", 4) == 0) return NLE_RASTER_BLEND_DARKEN;
    if (std::memcmp(key, "lite", 4) == 0) return NLE_RASTER_BLEND_LIGHTEN;
    if (std::memcmp(key, "div ", 4) == 0) return NLE_RASTER_BLEND_COLOR_DODGE;
    if (std::memcmp(key, "idiv", 4) == 0) return NLE_RASTER_BLEND_COLOR_BURN;
    if (std::memcmp(key, "diff", 4) == 0) return NLE_RASTER_BLEND_DIFFERENCE;
    out_supported = false;
    return NLE_RASTER_BLEND_NORMAL;
}

const char* enum_to_psd_blend_key(NleRasterBlendMode mode) {
    switch (mode) {
        case NLE_RASTER_BLEND_MULTIPLY: return "mul ";
        case NLE_RASTER_BLEND_SCREEN: return "scrn";
        case NLE_RASTER_BLEND_OVERLAY: return "over";
        case NLE_RASTER_BLEND_ADD: return "lddg";
        case NLE_RASTER_BLEND_SOFT_LIGHT: return "sLit";
        case NLE_RASTER_BLEND_HARD_LIGHT: return "hLit";
        case NLE_RASTER_BLEND_DARKEN: return "dark";
        case NLE_RASTER_BLEND_LIGHTEN: return "lite";
        case NLE_RASTER_BLEND_COLOR_DODGE: return "div ";
        case NLE_RASTER_BLEND_COLOR_BURN: return "idiv";
        case NLE_RASTER_BLEND_DIFFERENCE: return "diff";
        default: return "norm";
    }
}

struct ParsedLayerRecord {
    int32_t top = 0;
    int32_t left = 0;
    int32_t bottom = 0;
    int32_t right = 0;
    struct ChannelDesc {
        int16_t id = 0;
        uint32_t data_len = 0;
    };
    std::vector<ChannelDesc> channels;
    NleRasterBlendMode blend_mode = NLE_RASTER_BLEND_NORMAL;
    float opacity = 1.0f;
    bool visible = true;
    std::string name;
    bool has_mask_rect = false;
    int32_t mask_top = 0;
    int32_t mask_left = 0;
    int32_t mask_bottom = 0;
    int32_t mask_right = 0;
    uint8_t mask_default_color = 255;
    bool is_group_divider = false;
    bool is_smart_object = false;
    bool is_adjustment_or_vector = false;
    std::string unsupported_tag;
};

} // namespace

NleStatus export_psd_file(
    nle::raster::RasterDocument& doc,
    const char* output_psd_path_utf8,
    InteropReport& out_report
) {
    out_report = InteropReport{};
    out_report.format = "psd";
    out_report.direction = "export";

    if (!output_psd_path_utf8 || output_psd_path_utf8[0] == '\0') {
        out_report.ok = false;
        out_report.summary = "Invalid output PSD path";
        return NLE_ERR_INVALID_ARG;
    }

    const NleStatus comp_st = doc.composite();
    if (comp_st != NLE_OK) {
        out_report.ok = false;
        out_report.summary = "Failed to composite RasterDocument prior to PSD export";
        return comp_st;
    }

    const uint32_t w = doc.width();
    const uint32_t h = doc.height();
    const size_t px_count = static_cast<size_t>(w) * h;
    const auto& layers = doc.layers();

    std::vector<uint8_t> psd;
    psd.reserve(px_count * 4 + 4096);

    // 1. File Header Section (26 bytes): "8BPS", version 1, 4 channels (RGBA), 8-bit RGB
    psd.insert(psd.end(), {'8', 'B', 'P', 'S'});
    write_be16(psd, 1);
    for (int i = 0; i < 6; ++i) psd.push_back(0);
    write_be16(psd, 4); // RGBA composite
    write_be32(psd, h);
    write_be32(psd, w);
    write_be16(psd, 8);
    write_be16(psd, 3); // RGB

    // 2. Color Mode Data Section (0)
    write_be32(psd, 0);
    // 3. Image Resources Section (0)
    write_be32(psd, 0);

    // 4. Layer and Mask Information Section (RLE PackBits per channel, optional mask channel -2)
    std::vector<uint8_t> layer_info;
    // Positive count indicates standard layer records (negative signals first alpha is merged transparency)
    write_be16(layer_info, static_cast<uint16_t>(layers.size()));

    std::vector<std::vector<uint8_t>> encoded_layer_channels;
    encoded_layer_channels.reserve(layers.size());

    std::vector<uint8_t> plane_r(px_count);
    std::vector<uint8_t> plane_g(px_count);
    std::vector<uint8_t> plane_b(px_count);
    std::vector<uint8_t> plane_a(px_count);
    std::vector<uint8_t> plane_m(px_count);

    for (const auto& layer : layers) {
        std::fill(plane_r.begin(), plane_r.end(), 0);
        std::fill(plane_g.begin(), plane_g.end(), 0);
        std::fill(plane_b.begin(), plane_b.end(), 0);
        std::fill(plane_a.begin(), plane_a.end(), 0);

        for (const auto& [coord, tile_ptr] : layer.tiles) {
            if (!tile_ptr || coord.tx < 0 || coord.ty < 0) continue;
            const uint32_t bx = static_cast<uint32_t>(coord.tx) * nle::raster::kTileSize;
            const uint32_t by = static_cast<uint32_t>(coord.ty) * nle::raster::kTileSize;
            if (bx >= w || by >= h) continue;
            const uint32_t max_ly = std::min<uint32_t>(nle::raster::kTileSize, h - by);
            const uint32_t max_lx = std::min<uint32_t>(nle::raster::kTileSize, w - bx);
            for (uint32_t ly = 0; ly < max_ly; ++ly) {
                for (uint32_t lx = 0; lx < max_lx; ++lx) {
                    const size_t dst_p = static_cast<size_t>(by + ly) * w + (bx + lx);
                    const size_t src_p = (static_cast<size_t>(ly) * nle::raster::kTileSize + lx) * 4;
                    plane_r[dst_p] = tile_ptr->pixels[src_p + 0];
                    plane_g[dst_p] = tile_ptr->pixels[src_p + 1];
                    plane_b[dst_p] = tile_ptr->pixels[src_p + 2];
                    plane_a[dst_p] = tile_ptr->pixels[src_p + 3];
                }
            }
        }

        const bool write_mask = layer.has_mask;
        if (write_mask) {
            std::fill(plane_m.begin(), plane_m.end(), 255);
            for (const auto& [coord, mtile_ptr] : layer.mask_tiles) {
                if (!mtile_ptr || coord.tx < 0 || coord.ty < 0) continue;
                const uint32_t bx = static_cast<uint32_t>(coord.tx) * nle::raster::kTileSize;
                const uint32_t by = static_cast<uint32_t>(coord.ty) * nle::raster::kTileSize;
                if (bx >= w || by >= h) continue;
                const uint32_t max_ly = std::min<uint32_t>(nle::raster::kTileSize, h - by);
                const uint32_t max_lx = std::min<uint32_t>(nle::raster::kTileSize, w - bx);
                for (uint32_t ly = 0; ly < max_ly; ++ly) {
                    for (uint32_t lx = 0; lx < max_lx; ++lx) {
                        const size_t dst_p = static_cast<size_t>(by + ly) * w + (bx + lx);
                        const size_t src_p = static_cast<size_t>(ly) * nle::raster::kTileSize + lx;
                        plane_m[dst_p] = mtile_ptr->alpha[src_p];
                    }
                }
            }
        }

        // Encode each channel with RLE PackBits
        std::vector<std::pair<int16_t, std::vector<uint8_t>>> ch_data;
        ch_data.emplace_back(0, encode_psd_channel_rle(plane_r.data(), w, h));
        ch_data.emplace_back(1, encode_psd_channel_rle(plane_g.data(), w, h));
        ch_data.emplace_back(2, encode_psd_channel_rle(plane_b.data(), w, h));
        ch_data.emplace_back(-1, encode_psd_channel_rle(plane_a.data(), w, h));
        if (write_mask) {
            ch_data.emplace_back(-2, encode_psd_channel_rle(plane_m.data(), w, h));
        }

        write_be32(layer_info, 0); // top
        write_be32(layer_info, 0); // left
        write_be32(layer_info, h); // bottom
        write_be32(layer_info, w); // right
        write_be16(layer_info, static_cast<uint16_t>(ch_data.size()));
        for (const auto& [cid, blob] : ch_data) {
            write_be16(layer_info, static_cast<uint16_t>(cid));
            write_be32(layer_info, static_cast<uint32_t>(blob.size()));
        }

        layer_info.insert(layer_info.end(), {'8', 'B', 'I', 'M'});
        const char* bkey = enum_to_psd_blend_key(layer.blend_mode);
        layer_info.insert(layer_info.end(), bkey, bkey + 4);
        layer_info.push_back(static_cast<uint8_t>(std::clamp(std::lrint(layer.opacity * 255.0f), 0L, 255L)));
        layer_info.push_back(0); // clipping
        layer_info.push_back(layer.visible ? 0u : 2u); // bit 1 = hidden
        layer_info.push_back(0); // filler

        // Extra data field: Layer mask data + Blending ranges + Pascal name (padded to 4)
        std::vector<uint8_t> extra;
        if (write_mask) {
            write_be32(extra, 20); // 20-byte standard layer mask record
            write_be32(extra, 0);  // top
            write_be32(extra, 0);  // left
            write_be32(extra, h);  // bottom
            write_be32(extra, w);  // right
            extra.push_back(255);  // default color outside mask rect
            extra.push_back(0);    // flags
            write_be16(extra, 0);  // padding
        } else {
            write_be32(extra, 0);
        }
        write_be32(extra, 0); // Layer blending ranges length

        const uint8_t name_len = static_cast<uint8_t>(std::min<size_t>(layer.name.size(), 255));
        const size_t pascal_total = ((1u + name_len + 3u) / 4u) * 4u;
        extra.push_back(name_len);
        extra.insert(extra.end(), layer.name.begin(), layer.name.begin() + name_len);
        for (size_t pad = 1u + name_len; pad < pascal_total; ++pad) {
            extra.push_back(0);
        }

        write_be32(layer_info, static_cast<uint32_t>(extra.size()));
        layer_info.insert(layer_info.end(), extra.begin(), extra.end());

        std::vector<uint8_t> merged_ch;
        for (const auto& [cid, blob] : ch_data) {
            (void)cid;
            merged_ch.insert(merged_ch.end(), blob.begin(), blob.end());
        }
        encoded_layer_channels.push_back(std::move(merged_ch));
    }

    for (const auto& blob : encoded_layer_channels) {
        layer_info.insert(layer_info.end(), blob.begin(), blob.end());
    }
    if ((layer_info.size() & 1u) != 0) {
        layer_info.push_back(0);
    }

    write_be32(psd, static_cast<uint32_t>(4u + layer_info.size() + 4u));
    write_be32(psd, static_cast<uint32_t>(layer_info.size()));
    psd.insert(psd.end(), layer_info.begin(), layer_info.end());
    write_be32(psd, 0); // Global layer mask info

    // 5. Mandatory Flattened Composite Image Data (RLE PackBits, 4 planar channels R, G, B, A)
    // Photoshop composite RLE layout: 2-byte comp=1, then (4 * height) 2-byte row lengths, then RLE rows.
    const uint8_t* comp = doc.composite_rgba_data();
    write_be16(psd, 1); // RLE PackBits
    const size_t comp_table_pos = psd.size();
    const size_t total_rows = static_cast<size_t>(h) * 4u;
    psd.resize(comp_table_pos + total_rows * 2u, 0);

    std::vector<uint8_t> scanline(w);
    std::vector<uint8_t> rle_row;
    rle_row.reserve(static_cast<size_t>(w) + 16);
    size_t row_idx = 0;
    for (int ch = 0; ch < 4; ++ch) {
        for (uint32_t y = 0; y < h; ++y) {
            for (uint32_t x = 0; x < w; ++x) {
                scanline[x] = comp[(static_cast<size_t>(y) * w + x) * 4u + static_cast<size_t>(ch)];
            }
            rle_row.clear();
            packbits_encode_row(scanline.data(), w, rle_row);
            const uint16_t rlen = static_cast<uint16_t>(rle_row.size());
            psd[comp_table_pos + row_idx * 2u + 0] = static_cast<uint8_t>((rlen >> 8) & 0xFFu);
            psd[comp_table_pos + row_idx * 2u + 1] = static_cast<uint8_t>(rlen & 0xFFu);
            psd.insert(psd.end(), rle_row.begin(), rle_row.end());
            ++row_idx;
        }
    }

    std::ofstream out(output_psd_path_utf8, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) {
        out_report.ok = false;
        out_report.summary = "Failed to open output PSD file for writing";
        return NLE_ERR_IO;
    }
    out.write(reinterpret_cast<const char*>(psd.data()), static_cast<std::streamsize>(psd.size()));
    if (!out.good()) {
        out_report.ok = false;
        out_report.summary = "I/O error while writing PSD file";
        return NLE_ERR_IO;
    }

    out_report.ok = true;
    out_report.summary = "Exported PSD (" + std::to_string(w) + "x" + std::to_string(h) + ", " +
                         std::to_string(layers.size()) + " layers, RLE + Composite)";
    return NLE_OK;
}

NleStatus import_psd_file(
    const char* input_psd_path_utf8,
    std::unique_ptr<nle::raster::RasterDocument>& out_doc,
    InteropReport& out_report
) {
    out_doc.reset();
    out_report = InteropReport{};
    out_report.format = "psd";
    out_report.direction = "import";

    if (!input_psd_path_utf8 || input_psd_path_utf8[0] == '\0') {
        out_report.ok = false;
        out_report.summary = "Invalid input PSD path";
        return NLE_ERR_INVALID_ARG;
    }

    std::ifstream in(input_psd_path_utf8, std::ios::binary | std::ios::ate);
    if (!in.is_open()) {
        out_report.ok = false;
        out_report.summary = "Unable to open PSD file";
        return NLE_ERR_IO;
    }
    const std::streamoff sz = in.tellg();
    if (sz < 26 || sz > 256LL * 1024LL * 1024LL) {
        out_report.ok = false;
        out_report.summary = "Truncated or oversized PSD header";
        return NLE_ERR_PARSE;
    }

    std::vector<uint8_t> data(static_cast<size_t>(sz));
    in.seekg(0, std::ios::beg);
    in.read(reinterpret_cast<char*>(data.data()), sz);
    if (!in || std::memcmp(data.data(), "8BPS", 4) != 0) {
        out_report.ok = false;
        out_report.summary = "Not a valid 8BPS Photoshop file";
        return NLE_ERR_PARSE;
    }

    const uint16_t version = read_be16(data.data() + 4);
    const uint16_t channels = read_be16(data.data() + 12);
    const uint32_t height = read_be32(data.data() + 14);
    const uint32_t width = read_be32(data.data() + 18);
    const uint16_t depth = read_be16(data.data() + 22);
    const uint16_t color_mode = read_be16(data.data() + 24);

    if (version != 1) {
        out_report.ok = false;
        out_report.summary = "PSB (Large Document Format v2) is not supported";
        return NLE_ERR_UNSUPPORTED;
    }
    if (color_mode != 3 || (depth != 8 && depth != 16) || channels < 3 ||
        width == 0 || height == 0 || width > 8192 || height > 8192) {
        out_report.ok = false;
        out_report.summary = "Only RGB 8-bit/16-bit PSD documents up to 8192x8192 are supported";
        return NLE_ERR_UNSUPPORTED;
    }
    if (depth == 16) {
        out_report.add_warning("16-bit/channel PSD imported with 8-bit tonal downsampling.");
    }

    size_t pos = 26;
    if (pos + 4 > data.size()) return NLE_ERR_PARSE;
    const uint32_t color_mode_len = read_be32(data.data() + pos);
    pos += 4;
    if (color_mode_len > data.size() - pos) return NLE_ERR_PARSE;
    pos += color_mode_len;

    if (pos + 4 > data.size()) return NLE_ERR_PARSE;
    const uint32_t img_res_len = read_be32(data.data() + pos);
    pos += 4;
    if (img_res_len > data.size() - pos) return NLE_ERR_PARSE;
    pos += img_res_len;

    if (pos + 4 > data.size()) return NLE_ERR_PARSE;
    const uint32_t layer_mask_len = read_be32(data.data() + pos);
    pos += 4;
    if (layer_mask_len > data.size() - pos) return NLE_ERR_PARSE;
    const size_t layer_section_start = pos;
    const size_t img_data_pos = pos + layer_mask_len;

    auto doc = std::make_unique<nle::raster::RasterDocument>(width, height);
    doc->reset_layers_for_import();

    bool loaded_any_layer = false;

    // Parse Layer and Mask Information Section when present
    if (layer_mask_len >= 6) {
        size_t lp = layer_section_start;
        const uint32_t layer_info_len = read_be32(data.data() + lp);
        lp += 4;
        if (layer_info_len >= 2 && layer_info_len <= layer_mask_len - 4) {
            const size_t layer_info_end = lp + layer_info_len;
            const int16_t raw_layer_count = read_be16s(data.data() + lp);
            lp += 2;
            const size_t layer_count = static_cast<size_t>(std::abs(static_cast<int>(raw_layer_count)));

            std::vector<ParsedLayerRecord> records;
            records.reserve(std::min<size_t>(layer_count, 512));
            bool records_ok = (layer_count <= 512);

            for (size_t li = 0; li < layer_count && records_ok; ++li) {
                if (lp + 18 > layer_info_end) {
                    records_ok = false;
                    break;
                }
                ParsedLayerRecord rec;
                rec.top = read_be32s(data.data() + lp + 0);
                rec.left = read_be32s(data.data() + lp + 4);
                rec.bottom = read_be32s(data.data() + lp + 8);
                rec.right = read_be32s(data.data() + lp + 12);
                const uint16_t num_ch = read_be16(data.data() + lp + 16);
                lp += 18;

                if (num_ch > 32 || lp + static_cast<size_t>(num_ch) * 6 + 16 > layer_info_end) {
                    records_ok = false;
                    break;
                }
                rec.channels.reserve(num_ch);
                for (uint16_t ci = 0; ci < num_ch; ++ci) {
                    ParsedLayerRecord::ChannelDesc cd;
                    cd.id = read_be16s(data.data() + lp);
                    cd.data_len = read_be32(data.data() + lp + 2);
                    rec.channels.push_back(cd);
                    lp += 6;
                }
                if (std::memcmp(data.data() + lp, "8BIM", 4) != 0) {
                    records_ok = false;
                    break;
                }
                bool blend_supported = true;
                rec.blend_mode = psd_blend_key_to_enum(reinterpret_cast<const char*>(data.data() + lp + 4), blend_supported);
                rec.opacity = static_cast<float>(data[lp + 8]) / 255.0f;
                const uint8_t flags = data[lp + 10];
                rec.visible = ((flags & 0x02u) == 0);
                const uint32_t extra_len = read_be32(data.data() + lp + 12);
                lp += 16;

                if (extra_len > layer_info_end - lp) {
                    records_ok = false;
                    break;
                }
                const size_t extra_end = lp + extra_len;
                size_t ep = lp;

                // Layer mask data
                if (ep + 4 <= extra_end) {
                    const uint32_t mask_data_len = read_be32(data.data() + ep);
                    ep += 4;
                    if (mask_data_len <= extra_end - ep) {
                        if (mask_data_len >= 20) {
                            rec.has_mask_rect = true;
                            rec.mask_top = read_be32s(data.data() + ep + 0);
                            rec.mask_left = read_be32s(data.data() + ep + 4);
                            rec.mask_bottom = read_be32s(data.data() + ep + 8);
                            rec.mask_right = read_be32s(data.data() + ep + 12);
                            rec.mask_default_color = data[ep + 16];
                        }
                        ep += mask_data_len;
                    }
                }
                // Blending ranges
                if (ep + 4 <= extra_end) {
                    const uint32_t br_len = read_be32(data.data() + ep);
                    ep += 4;
                    if (br_len <= extra_end - ep) {
                        ep += br_len;
                    }
                }
                // Pascal string layer name (padded to 4)
                if (ep < extra_end) {
                    const uint8_t nlen = data[ep];
                    const size_t pascal_total = ((1u + nlen + 3u) / 4u) * 4u;
                    if (ep + 1u + nlen <= extra_end) {
                        rec.name.assign(reinterpret_cast<const char*>(data.data() + ep + 1), nlen);
                    }
                    ep = std::min(extra_end, ep + pascal_total);
                }
                if (rec.name.empty()) {
                    rec.name = "Layer " + std::to_string(li + 1);
                }
                if (!blend_supported) {
                    out_report.add_warning("Layer '" + rec.name + "' uses an unsupported blend mode; mapped to Normal.");
                }

                // Scan Additional Layer Information blocks (8BIM / 8B64 tags)
                while (ep + 12 <= extra_end) {
                    if (std::memcmp(data.data() + ep, "8BIM", 4) != 0 &&
                        std::memcmp(data.data() + ep, "8B64", 4) != 0) {
                        break;
                    }
                    char tag[5] = {0};
                    std::memcpy(tag, data.data() + ep + 4, 4);
                    const uint32_t b_len = read_be32(data.data() + ep + 8);
                    ep += 12;
                    if (b_len > extra_end - ep) break;
                    const size_t aligned_len = (static_cast<size_t>(b_len) + 1u) & ~size_t(1u);

                    if (std::strcmp(tag, "lsct") == 0 || std::strcmp(tag, "lsdk") == 0) {
                        if (b_len >= 4) {
                            const uint32_t sec_type = read_be32(data.data() + ep);
                            if (sec_type == 1 || sec_type == 2 || sec_type == 3) {
                                rec.is_group_divider = true;
                            }
                        }
                    } else if (std::strcmp(tag, "SoLd") == 0 || std::strcmp(tag, "SoLE") == 0 ||
                               std::strcmp(tag, "PlLd") == 0) {
                        rec.is_smart_object = true;
                        rec.unsupported_tag = tag;
                    } else if (std::strcmp(tag, "TySh") == 0 || std::strcmp(tag, "vmsk") == 0 ||
                               std::strcmp(tag, "vsms") == 0 || std::strcmp(tag, "brit") == 0 ||
                               std::strcmp(tag, "levl") == 0 || std::strcmp(tag, "curv") == 0 ||
                               std::strcmp(tag, "hue2") == 0 || std::strcmp(tag, "lfx2") == 0) {
                        rec.is_adjustment_or_vector = true;
                        rec.unsupported_tag = tag;
                    }

                    ep = std::min(extra_end, ep + aligned_len);
                }

                lp = extra_end;
                records.push_back(std::move(rec));
            }

            // Decode each layer's channel pixel payloads into CoW sparse tiles
            if (records_ok && !records.empty()) {
                for (const auto& rec : records) {
                    const uint32_t lw = (rec.right > rec.left) ? static_cast<uint32_t>(rec.right - rec.left) : 0u;
                    const uint32_t lh = (rec.bottom > rec.top) ? static_cast<uint32_t>(rec.bottom - rec.top) : 0u;
                    const uint32_t mw = (rec.has_mask_rect && rec.mask_right > rec.mask_left)
                                            ? static_cast<uint32_t>(rec.mask_right - rec.mask_left)
                                            : 0u;
                    const uint32_t mh = (rec.has_mask_rect && rec.mask_bottom > rec.mask_top)
                                            ? static_cast<uint32_t>(rec.mask_bottom - rec.mask_top)
                                            : 0u;

                    std::vector<uint8_t> ch_r, ch_g, ch_b, ch_a, ch_m;
                    bool chan_stream_ok = true;
                    for (const auto& cd : rec.channels) {
                        if (cd.data_len > layer_info_end - lp) {
                            chan_stream_ok = false;
                            break;
                        }
                        const uint8_t* cptr = data.data() + lp;
                        lp += cd.data_len;

                        if (rec.is_group_divider) continue;
                        if (cd.id == 0 && lw > 0 && lh > 0) {
                            (void)decode_psd_channel_plane(cptr, cd.data_len, lw, lh, depth, ch_r, out_report);
                        } else if (cd.id == 1 && lw > 0 && lh > 0) {
                            (void)decode_psd_channel_plane(cptr, cd.data_len, lw, lh, depth, ch_g, out_report);
                        } else if (cd.id == 2 && lw > 0 && lh > 0) {
                            (void)decode_psd_channel_plane(cptr, cd.data_len, lw, lh, depth, ch_b, out_report);
                        } else if (cd.id == -1 && lw > 0 && lh > 0) {
                            (void)decode_psd_channel_plane(cptr, cd.data_len, lw, lh, depth, ch_a, out_report);
                        } else if (cd.id == -2 && mw > 0 && mh > 0) {
                            (void)decode_psd_channel_plane(cptr, cd.data_len, mw, mh, depth, ch_m, out_report);
                        }
                    }
                    if (!chan_stream_ok) break;
                    if (rec.is_group_divider) continue;

                    if (rec.is_smart_object) {
                        out_report.add_warning(
                            "Smart Object '" + rec.name + "' (" + rec.unsupported_tag +
                            ") loaded from embedded raster cache."
                        );
                    } else if (rec.is_adjustment_or_vector) {
                        out_report.add_warning(
                            "Layer '" + rec.name + "' (" + rec.unsupported_tag +
                            ") flattened/degraded to raster cache."
                        );
                    }

                    nle::raster::SparseLayer sl;
                    sl.id = doc->allocate_layer_id();
                    sl.name = rec.name;
                    sl.visible = rec.visible;
                    sl.opacity = std::clamp(rec.opacity, 0.0f, 1.0f);
                    sl.blend_mode = rec.blend_mode;

                    const size_t lpx = static_cast<size_t>(lw) * lh;
                    if (lw > 0 && lh > 0 && ch_r.size() == lpx && ch_g.size() == lpx && ch_b.size() == lpx) {
                        const bool has_alpha = (ch_a.size() == lpx);
                        for (uint32_t ly = 0; ly < lh; ++ly) {
                            const int32_t dy = rec.top + static_cast<int32_t>(ly);
                            if (dy < 0 || static_cast<uint32_t>(dy) >= height) continue;
                            for (uint32_t lx = 0; lx < lw; ++lx) {
                                const int32_t dx = rec.left + static_cast<int32_t>(lx);
                                if (dx < 0 || static_cast<uint32_t>(dx) >= width) continue;
                                const size_t sp = static_cast<size_t>(ly) * lw + lx;
                                const uint8_t a = has_alpha ? ch_a[sp] : 255u;
                                if (a == 0) continue;
                                const nle::raster::TileCoord tc{
                                    static_cast<int32_t>(static_cast<uint32_t>(dx) / nle::raster::kTileSize),
                                    static_cast<int32_t>(static_cast<uint32_t>(dy) / nle::raster::kTileSize)};
                                auto& tile = sl.ensure_unique_tile(tc);
                                const size_t tidx =
                                    (static_cast<size_t>(static_cast<uint32_t>(dy) % nle::raster::kTileSize) *
                                         nle::raster::kTileSize +
                                     (static_cast<uint32_t>(dx) % nle::raster::kTileSize)) *
                                    4u;
                                tile.pixels[tidx + 0] = ch_r[sp];
                                tile.pixels[tidx + 1] = ch_g[sp];
                                tile.pixels[tidx + 2] = ch_b[sp];
                                tile.pixels[tidx + 3] = a;
                            }
                        }
                    }

                    if (rec.has_mask_rect && mw > 0 && mh > 0 && ch_m.size() == static_cast<size_t>(mw) * mh) {
                        sl.has_mask = true;
                        for (uint32_t my = 0; my < mh; ++my) {
                            const int32_t dy = rec.mask_top + static_cast<int32_t>(my);
                            if (dy < 0 || static_cast<uint32_t>(dy) >= height) continue;
                            for (uint32_t mx = 0; mx < mw; ++mx) {
                                const int32_t dx = rec.mask_left + static_cast<int32_t>(mx);
                                if (dx < 0 || static_cast<uint32_t>(dx) >= width) continue;
                                const uint8_t mv = ch_m[static_cast<size_t>(my) * mw + mx];
                                if (mv == 255) continue;
                                const nle::raster::TileCoord tc{
                                    static_cast<int32_t>(static_cast<uint32_t>(dx) / nle::raster::kTileSize),
                                    static_cast<int32_t>(static_cast<uint32_t>(dy) / nle::raster::kTileSize)};
                                auto& mtile = sl.ensure_unique_mask_tile(tc);
                                const size_t midx =
                                    static_cast<size_t>(static_cast<uint32_t>(dy) % nle::raster::kTileSize) *
                                        nle::raster::kTileSize +
                                    (static_cast<uint32_t>(dx) % nle::raster::kTileSize);
                                mtile.alpha[midx] = mv;
                            }
                        }
                    }

                    doc->mutable_layers().push_back(std::move(sl));
                    loaded_any_layer = true;
                }
            }
        }
    }

    // Fallback: parse flattened Image Data section (Raw or RLE) when no layer records exist
    if (!loaded_any_layer && img_data_pos + 2 <= data.size()) {
        const uint16_t comp = read_be16(data.data() + img_data_pos);
        const size_t bps = (depth == 16) ? 2u : 1u;
        const size_t row_bytes = static_cast<size_t>(width) * bps;
        const size_t plane_bytes = row_bytes * height;
        const uint16_t read_ch = std::min<uint16_t>(channels, 4);
        std::vector<std::vector<uint8_t>> planes(read_ch);
        bool comp_ok = false;

        if (comp == 0 && img_data_pos + 2 + plane_bytes * read_ch <= data.size()) {
            comp_ok = true;
            for (uint16_t c = 0; c < read_ch; ++c) {
                const uint8_t* ptr = data.data() + img_data_pos + 2 + plane_bytes * c;
                planes[c].resize(static_cast<size_t>(width) * height);
                if (depth == 8) {
                    std::memcpy(planes[c].data(), ptr, planes[c].size());
                } else {
                    for (size_t i = 0; i < planes[c].size(); ++i) planes[c][i] = ptr[i * 2];
                }
            }
        } else if (comp == 1) {
            const size_t total_rows = static_cast<size_t>(height) * channels;
            const size_t table_bytes = total_rows * 2;
            if (img_data_pos + 2 + table_bytes <= data.size()) {
                size_t p = img_data_pos + 2 + table_bytes;
                comp_ok = true;
                std::vector<uint8_t> raw_row(row_bytes);
                for (uint16_t c = 0; c < read_ch && comp_ok; ++c) {
                    planes[c].resize(static_cast<size_t>(width) * height);
                    for (uint32_t y = 0; y < height; ++y) {
                        const size_t ridx = static_cast<size_t>(c) * height + y;
                        const uint16_t rlen = read_be16(data.data() + img_data_pos + 2 + ridx * 2);
                        if (p + rlen > data.size() || !packbits_decode_row(data.data() + p, rlen, raw_row.data(), row_bytes)) {
                            comp_ok = false;
                            break;
                        }
                        p += rlen;
                        for (uint32_t x = 0; x < width; ++x) {
                            planes[c][static_cast<size_t>(y) * width + x] = (depth == 8) ? raw_row[x] : raw_row[x * 2];
                        }
                    }
                }
            }
        }

        if (comp_ok && planes.size() >= 3) {
            nle::raster::SparseLayer sl;
            sl.id = doc->allocate_layer_id();
            sl.name = "Background";
            for (uint32_t y = 0; y < height; ++y) {
                for (uint32_t x = 0; x < width; ++x) {
                    const size_t p = static_cast<size_t>(y) * width + x;
                    const uint8_t a = (read_ch >= 4) ? planes[3][p] : 255u;
                    if (a == 0) continue;
                    const nle::raster::TileCoord tc{
                        static_cast<int32_t>(x / nle::raster::kTileSize),
                        static_cast<int32_t>(y / nle::raster::kTileSize)};
                    auto& tile = sl.ensure_unique_tile(tc);
                    const size_t tidx =
                        (static_cast<size_t>(y % nle::raster::kTileSize) * nle::raster::kTileSize +
                         (x % nle::raster::kTileSize)) *
                        4u;
                    tile.pixels[tidx + 0] = planes[0][p];
                    tile.pixels[tidx + 1] = planes[1][p];
                    tile.pixels[tidx + 2] = planes[2][p];
                    tile.pixels[tidx + 3] = a;
                }
            }
            doc->mutable_layers().push_back(std::move(sl));
            loaded_any_layer = true;
        }
    }

    if (!loaded_any_layer) {
        out_report.ok = false;
        out_report.summary = "PSD contains no readable layers or composite image data";
        return NLE_ERR_PARSE;
    }

    (void)doc->composite();
    out_report.ok = true;
    out_report.summary = "Imported PSD (" + std::to_string(width) + "x" + std::to_string(height) + ", " +
                         std::to_string(doc->layer_count()) + " layers)";
    out_doc = std::move(doc);
    return NLE_OK;
}

} // namespace nle::interop
