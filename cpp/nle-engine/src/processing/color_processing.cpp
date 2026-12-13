#include "processing/color_processing.hpp"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <limits>
#include <sstream>
#include <string>

namespace nle::processing {

namespace {

inline uint8_t float_to_u8(float v) noexcept {
    const float clamped = std::clamp(v, 0.0f, 1.0f);
    return static_cast<uint8_t>(std::lround(clamped * 255.0f));
}

inline RgbFloat lerp_rgb(const RgbFloat& a, const RgbFloat& b, float t) noexcept {
    return RgbFloat{
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
    };
}

inline void rgb_to_hsl(float r, float g, float b, float& h_deg, float& s, float& l) noexcept {
    const float max_c = std::max({r, g, b});
    const float min_c = std::min({r, g, b});
    const float delta = max_c - min_c;

    l = 0.5f * (max_c + min_c);
    if (delta < 1e-6f) {
        h_deg = 0.0f;
        s = 0.0f;
        return;
    }

    s = (l > 0.5f) ? (delta / (2.0f - max_c - min_c)) : (delta / (max_c + min_c));
    float h = 0.0f;
    if (max_c == r) {
        h = std::fmod((g - b) / delta, 6.0f);
    } else if (max_c == g) {
        h = (b - r) / delta + 2.0f;
    } else {
        h = (r - g) / delta + 4.0f;
    }
    h *= 60.0f;
    if (h < 0.0f) {
        h += 360.0f;
    }
    h_deg = h;
}

inline float hue_to_rgb(float p, float q, float t) noexcept {
    if (t < 0.0f) t += 1.0f;
    if (t > 1.0f) t -= 1.0f;
    if (t < 1.0f / 6.0f) return p + (q - p) * 6.0f * t;
    if (t < 0.5f) return q;
    if (t < 2.0f / 3.0f) return p + (q - p) * (2.0f / 3.0f - t) * 6.0f;
    return p;
}

inline void hsl_to_rgb(float h_deg, float s, float l, float& r, float& g, float& b) noexcept {
    float h = std::fmod(h_deg, 360.0f);
    if (h < 0.0f) h += 360.0f;
    const float hn = h / 360.0f;

    if (s <= 1e-6f) {
        r = g = b = std::clamp(l, 0.0f, 1.0f);
        return;
    }

    const float q = (l < 0.5f) ? (l * (1.0f + s)) : (l + s - l * s);
    const float p = 2.0f * l - q;
    r = hue_to_rgb(p, q, hn + 1.0f / 3.0f);
    g = hue_to_rgb(p, q, hn);
    b = hue_to_rgb(p, q, hn - 1.0f / 3.0f);
}

inline float smoothstep_range(float value, float min_v, float max_v, float soft) noexcept {
    if (value >= min_v && value <= max_v) {
        return 1.0f;
    }
    const float s = std::max(soft, 1e-4f);
    if (value < min_v) {
        return std::clamp(1.0f - (min_v - value) / s, 0.0f, 1.0f);
    }
    return std::clamp(1.0f - (value - max_v) / s, 0.0f, 1.0f);
}

inline float circular_hue_distance(float a_deg, float b_deg) noexcept {
    float d = std::fabs(std::fmod(a_deg - b_deg, 360.0f));
    if (d > 180.0f) {
        d = 360.0f - d;
    }
    return d;
}

void box_blur_u8_separable(uint8_t* mask, uint32_t w, uint32_t h, int radius) {
    if (radius <= 0 || w == 0 || h == 0) {
        return;
    }
    std::vector<uint8_t> tmp(static_cast<size_t>(w) * h);
    const int diam = radius * 2 + 1;

    // Horizontal pass
    for (uint32_t y = 0; y < h; ++y) {
        const uint8_t* src_row = mask + static_cast<size_t>(y) * w;
        uint8_t* dst_row = tmp.data() + static_cast<size_t>(y) * w;
        for (uint32_t x = 0; x < w; ++x) {
            int sum = 0;
            for (int k = -radius; k <= radius; ++k) {
                const int sx = std::clamp<int>(static_cast<int>(x) + k, 0, static_cast<int>(w) - 1);
                sum += src_row[sx];
            }
            dst_row[x] = static_cast<uint8_t>(sum / diam);
        }
    }

    // Vertical pass
    for (uint32_t y = 0; y < h; ++y) {
        uint8_t* dst_row = mask + static_cast<size_t>(y) * w;
        for (uint32_t x = 0; x < w; ++x) {
            int sum = 0;
            for (int k = -radius; k <= radius; ++k) {
                const int sy = std::clamp<int>(static_cast<int>(y) + k, 0, static_cast<int>(h) - 1);
                sum += tmp[static_cast<size_t>(sy) * w + x];
            }
            dst_row[x] = static_cast<uint8_t>(sum / diam);
        }
    }
}

inline int pixel_luma(const uint8_t* rgba, uint32_t width, int x, int y) noexcept {
    const uint8_t* p = rgba + (static_cast<size_t>(y) * width + static_cast<size_t>(x)) * 4;
    return (77 * p[0] + 150 * p[1] + 29 * p[2]) >> 8;
}

} // namespace

NleStatus Lut3D::parse_cube(std::string_view cube_text, Lut3D& out_lut) {
    if (cube_text.empty()) {
        return NLE_ERR_PARSE;
    }

    Lut3D parsed;
    std::istringstream iss{std::string(cube_text)};
    std::string line;

    while (std::getline(iss, line)) {
        if (!line.empty() && line.back() == '\r') {
            line.pop_back();
        }
        const auto hash_pos = line.find('#');
        if (hash_pos != std::string::npos) {
            line.erase(hash_pos);
        }

        std::istringstream ls(line);
        std::string token;
        if (!(ls >> token)) {
            continue;
        }

        if (token == "TITLE") {
            continue;
        } else if (token == "LUT_3D_SIZE") {
            uint32_t sz = 0;
            if (!(ls >> sz) || sz < 2 || sz > 129) {
                return NLE_ERR_PARSE;
            }
            parsed.grid_size_ = sz;
            parsed.table_.reserve(static_cast<size_t>(sz) * sz * sz);
        } else if (token == "DOMAIN_MIN") {
            if (!(ls >> parsed.domain_min_[0] >> parsed.domain_min_[1] >> parsed.domain_min_[2]) ||
                !std::isfinite(parsed.domain_min_[0]) || !std::isfinite(parsed.domain_min_[1]) || !std::isfinite(parsed.domain_min_[2])) {
                return NLE_ERR_PARSE;
            }
        } else if (token == "DOMAIN_MAX") {
            if (!(ls >> parsed.domain_max_[0] >> parsed.domain_max_[1] >> parsed.domain_max_[2]) ||
                !std::isfinite(parsed.domain_max_[0]) || !std::isfinite(parsed.domain_max_[1]) || !std::isfinite(parsed.domain_max_[2])) {
                return NLE_ERR_PARSE;
            }
        } else if (token == "LUT_1D_SIZE") {
            return NLE_ERR_UNSUPPORTED;
        } else {
            float r = 0.0f;
            float g = 0.0f;
            float b = 0.0f;
            try {
                r = std::stof(token);
            } catch (...) {
                return NLE_ERR_PARSE;
            }
            if (!(ls >> g >> b) || !std::isfinite(r) || !std::isfinite(g) || !std::isfinite(b)) {
                return NLE_ERR_PARSE;
            }
            parsed.table_.push_back(RgbFloat{r, g, b});
        }
    }

    if (parsed.grid_size_ < 2) {
        return NLE_ERR_PARSE;
    }
    const size_t expected = static_cast<size_t>(parsed.grid_size_) *
                            parsed.grid_size_ * parsed.grid_size_;
    if (parsed.table_.size() != expected) {
        return NLE_ERR_PARSE;
    }
    for (int i = 0; i < 3; ++i) {
        if (!(parsed.domain_max_[i] > parsed.domain_min_[i])) {
            return NLE_ERR_PARSE;
        }
    }

    out_lut = std::move(parsed);
    return NLE_OK;
}

RgbFloat Lut3D::sample_trilinear(float r, float g, float b) const noexcept {
    const float max_idx = static_cast<float>(grid_size_ - 1);
    const float nr = std::clamp((r - domain_min_[0]) / (domain_max_[0] - domain_min_[0]), 0.0f, 1.0f) * max_idx;
    const float ng = std::clamp((g - domain_min_[1]) / (domain_max_[1] - domain_min_[1]), 0.0f, 1.0f) * max_idx;
    const float nb = std::clamp((b - domain_min_[2]) / (domain_max_[2] - domain_min_[2]), 0.0f, 1.0f) * max_idx;

    const uint32_t r0 = static_cast<uint32_t>(nr);
    const uint32_t g0 = static_cast<uint32_t>(ng);
    const uint32_t b0 = static_cast<uint32_t>(nb);
    const uint32_t r1 = std::min(r0 + 1, grid_size_ - 1);
    const uint32_t g1 = std::min(g0 + 1, grid_size_ - 1);
    const uint32_t b1 = std::min(b0 + 1, grid_size_ - 1);

    const float dr = nr - static_cast<float>(r0);
    const float dg = ng - static_cast<float>(g0);
    const float db = nb - static_cast<float>(b0);

    const RgbFloat c000 = at(r0, g0, b0);
    const RgbFloat c100 = at(r1, g0, b0);
    const RgbFloat c010 = at(r0, g1, b0);
    const RgbFloat c110 = at(r1, g1, b0);
    const RgbFloat c001 = at(r0, g0, b1);
    const RgbFloat c101 = at(r1, g0, b1);
    const RgbFloat c011 = at(r0, g1, b1);
    const RgbFloat c111 = at(r1, g1, b1);

    const RgbFloat c00 = lerp_rgb(c000, c100, dr);
    const RgbFloat c10 = lerp_rgb(c010, c110, dr);
    const RgbFloat c01 = lerp_rgb(c001, c101, dr);
    const RgbFloat c11 = lerp_rgb(c011, c111, dr);

    const RgbFloat c0 = lerp_rgb(c00, c10, dg);
    const RgbFloat c1 = lerp_rgb(c01, c11, dg);
    return lerp_rgb(c0, c1, db);
}

NleStatus Lut3D::apply_rgba8_inplace(
    uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    float intensity
) const noexcept {
    if (!rgba || grid_size_ < 2) {
        return NLE_ERR_INVALID_ARG;
    }
    const float blend = std::clamp(intensity, 0.0f, 1.0f);
    if (blend <= 0.0f) {
        return NLE_OK;
    }

    constexpr float kInv255 = 1.0f / 255.0f;
    const size_t pixel_count = static_cast<size_t>(width) * height;
    for (size_t i = 0; i < pixel_count; ++i) {
        uint8_t* px = rgba + i * 4;
        const float r = static_cast<float>(px[0]) * kInv255;
        const float g = static_cast<float>(px[1]) * kInv255;
        const float b = static_cast<float>(px[2]) * kInv255;

        const RgbFloat graded = sample_trilinear(r, g, b);
        px[0] = float_to_u8(r + (graded.r - r) * blend);
        px[1] = float_to_u8(g + (graded.g - g) * blend);
        px[2] = float_to_u8(b + (graded.b - b) * blend);
    }
    return NLE_OK;
}

NleStatus nv12_to_rgba8_bt709(
    const uint8_t* y_plane,
    uint32_t y_stride,
    const uint8_t* uv_plane,
    uint32_t uv_stride,
    uint32_t width,
    uint32_t height,
    uint8_t* out_rgba,
    uint32_t out_stride
) noexcept {
    if (!y_plane || !uv_plane || !out_rgba || width == 0 || height == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    const size_t min_uv_stride = (static_cast<size_t>(width) + 1u) & ~static_cast<size_t>(1u);
    const size_t min_out_stride = static_cast<size_t>(width) * 4u;
    if (static_cast<size_t>(y_stride) < static_cast<size_t>(width) ||
        static_cast<size_t>(uv_stride) < min_uv_stride ||
        static_cast<size_t>(out_stride) < min_out_stride) {
        return NLE_ERR_INVALID_ARG;
    }

    for (uint32_t y = 0; y < height; ++y) {
        const uint8_t* y_row = y_plane + static_cast<size_t>(y) * y_stride;
        const uint8_t* uv_row = uv_plane + static_cast<size_t>(y / 2) * uv_stride;
        uint8_t* dst_row = out_rgba + static_cast<size_t>(y) * out_stride;

        for (uint32_t x = 0; x < width; ++x) {
            const float yf = 1.164383f * (static_cast<float>(y_row[x]) - 16.0f);
            const size_t uv_idx = static_cast<size_t>(x / 2) * 2;
            const float u = static_cast<float>(uv_row[uv_idx + 0]) - 128.0f;
            const float v = static_cast<float>(uv_row[uv_idx + 1]) - 128.0f;

            const float rf = yf + 1.792741f * v;
            const float gf = yf - 0.213249f * u - 0.532909f * v;
            const float bf = yf + 2.112402f * u;

            dst_row[x * 4 + 0] = static_cast<uint8_t>(std::clamp(std::lround(rf), 0L, 255L));
            dst_row[x * 4 + 1] = static_cast<uint8_t>(std::clamp(std::lround(gf), 0L, 255L));
            dst_row[x * 4 + 2] = static_cast<uint8_t>(std::clamp(std::lround(bf), 0L, 255L));
            dst_row[x * 4 + 3] = 255;
        }
    }

    return NLE_OK;
}

NleStatus rasterize_polygon_mask(
    const NleVec2* vertices,
    size_t vertex_count,
    uint32_t width,
    uint32_t height,
    uint8_t* out_alpha_mask
) {
    if (!vertices || vertex_count < 3 || !out_alpha_mask || width == 0 || height == 0) {
        return NLE_ERR_INVALID_ARG;
    }

    std::memset(out_alpha_mask, 0, static_cast<size_t>(width) * height);

    std::vector<float> px_x(vertex_count);
    std::vector<float> px_y(vertex_count);
    for (size_t i = 0; i < vertex_count; ++i) {
        px_x[i] = vertices[i].x * static_cast<float>(width);
        px_y[i] = vertices[i].y * static_cast<float>(height);
    }

    std::vector<float> intersections;
    intersections.reserve(vertex_count);

    for (uint32_t y = 0; y < height; ++y) {
        const float scan_y = static_cast<float>(y) + 0.5f;
        intersections.clear();

        for (size_t i = 0, j = vertex_count - 1; i < vertex_count; j = i++) {
            const float y0 = px_y[j];
            const float y1 = px_y[i];
            if ((y0 <= scan_y && y1 > scan_y) || (y1 <= scan_y && y0 > scan_y)) {
                const float t = (scan_y - y0) / (y1 - y0);
                intersections.push_back(px_x[j] + t * (px_x[i] - px_x[j]));
            }
        }

        std::sort(intersections.begin(), intersections.end());
        uint8_t* row = out_alpha_mask + static_cast<size_t>(y) * width;
        for (size_t k = 0; k + 1 < intersections.size(); k += 2) {
            const int x_start = std::clamp<int>(static_cast<int>(std::ceil(intersections[k] - 0.5f)), 0, static_cast<int>(width));
            const int x_end = std::clamp<int>(static_cast<int>(std::floor(intersections[k + 1] - 0.5f)), -1, static_cast<int>(width) - 1);
            for (int x = x_start; x <= x_end; ++x) {
                row[x] = 255;
            }
        }
    }

    return NLE_OK;
}

NleStatus apply_hsl_secondary_rgba8(
    const NleHslSecondaryParams& params,
    uint8_t* rgba,
    uint32_t width,
    uint32_t height
) noexcept {
    if (!rgba || width == 0 || height == 0) {
        return NLE_ERR_INVALID_ARG;
    }

    const float hue_width = std::clamp(params.hue_width_deg, 1.0f, 180.0f);
    const float softness = std::clamp(params.softness, 0.01f, 1.0f);
    const float hue_soft_deg = softness * 35.0f;
    const float sat_min = std::clamp(params.sat_min, 0.0f, 1.0f);
    const float sat_max = std::clamp(params.sat_max, sat_min, 1.0f);
    const float lum_min = std::clamp(params.lum_min, 0.0f, 1.0f);
    const float lum_max = std::clamp(params.lum_max, lum_min, 1.0f);
    const float sat_scale = std::clamp(params.sat_scale, 0.0f, 3.0f);
    const float lum_offset = std::clamp(params.lum_offset, -1.0f, 1.0f);

    constexpr float kInv255 = 1.0f / 255.0f;
    const size_t pixel_count = static_cast<size_t>(width) * height;
    for (size_t i = 0; i < pixel_count; ++i) {
        uint8_t* px = rgba + i * 4;
        const float r = static_cast<float>(px[0]) * kInv255;
        const float g = static_cast<float>(px[1]) * kInv255;
        const float b = static_cast<float>(px[2]) * kInv255;

        float h = 0.0f, s = 0.0f, l = 0.0f;
        rgb_to_hsl(r, g, b, h, s, l);

        const float h_dist = circular_hue_distance(h, params.hue_center_deg);
        const float h_mask = (h_dist <= hue_width)
            ? 1.0f
            : std::clamp(1.0f - (h_dist - hue_width) / hue_soft_deg, 0.0f, 1.0f);
        const float s_mask = smoothstep_range(s, sat_min, sat_max, softness);
        const float l_mask = smoothstep_range(l, lum_min, lum_max, softness);
        const float matte = h_mask * s_mask * l_mask;

        if (params.show_mask != 0) {
            const uint8_t m_u8 = float_to_u8(matte);
            px[0] = m_u8;
            px[1] = m_u8;
            px[2] = m_u8;
        } else if (matte > 1e-4f) {
            const float new_h = h + params.hue_shift_deg * matte;
            const float new_s = std::clamp(s * (1.0f + (sat_scale - 1.0f) * matte), 0.0f, 1.0f);
            const float new_l = std::clamp(l + lum_offset * matte, 0.0f, 1.0f);
            float nr = r, ng = g, nb = b;
            hsl_to_rgb(new_h, new_s, new_l, nr, ng, nb);
            px[0] = float_to_u8(nr);
            px[1] = float_to_u8(ng);
            px[2] = float_to_u8(nb);
        }
    }

    return NLE_OK;
}

NleStatus rasterize_bezier_mask(
    const NleBezierVertex* vertices,
    size_t vertex_count,
    uint32_t width,
    uint32_t height,
    float feather_px,
    bool invert,
    uint8_t* out_alpha_mask
) {
    if (!vertices || vertex_count < 3 || !out_alpha_mask || width == 0 || height == 0) {
        return NLE_ERR_INVALID_ARG;
    }

    // Flatten each cubic Bezier segment into 16 subdivisions for smooth curves
    constexpr int kSubdivisions = 16;
    std::vector<NleVec2> poly;
    poly.reserve(vertex_count * kSubdivisions);

    for (size_t i = 0; i < vertex_count; ++i) {
        const NleBezierVertex& a = vertices[i];
        const NleBezierVertex& b = vertices[(i + 1) % vertex_count];
        for (int s = 0; s < kSubdivisions; ++s) {
            const float t = static_cast<float>(s) / static_cast<float>(kSubdivisions);
            const float u = 1.0f - t;
            const float b0 = u * u * u;
            const float b1 = 3.0f * u * u * t;
            const float b2 = 3.0f * u * t * t;
            const float b3 = t * t * t;
            poly.push_back(NleVec2{
                b0 * a.anchor.x + b1 * a.handle_out.x + b2 * b.handle_in.x + b3 * b.anchor.x,
                b0 * a.anchor.y + b1 * a.handle_out.y + b2 * b.handle_in.y + b3 * b.anchor.y,
            });
        }
    }

    const NleStatus st = rasterize_polygon_mask(poly.data(), poly.size(), width, height, out_alpha_mask);
    if (st != NLE_OK) {
        return st;
    }

    const int radius = std::clamp<int>(static_cast<int>(std::lround(feather_px)), 0, 32);
    if (radius > 0) {
        box_blur_u8_separable(out_alpha_mask, width, height, radius);
    }

    if (invert) {
        const size_t total = static_cast<size_t>(width) * height;
        for (size_t i = 0; i < total; ++i) {
            out_alpha_mask[i] = static_cast<uint8_t>(255 - out_alpha_mask[i]);
        }
    }

    return NLE_OK;
}

NleStatus apply_mask_rgba8(
    uint8_t* rgba,
    const uint8_t* alpha_mask,
    uint32_t width,
    uint32_t height
) noexcept {
    if (!rgba || !alpha_mask || width == 0 || height == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    const size_t total = static_cast<size_t>(width) * height;
    for (size_t i = 0; i < total; ++i) {
        const uint32_t m = alpha_mask[i];
        uint8_t* px = rgba + i * 4;
        px[0] = static_cast<uint8_t>((static_cast<uint32_t>(px[0]) * m) / 255u);
        px[1] = static_cast<uint8_t>((static_cast<uint32_t>(px[1]) * m) / 255u);
        px[2] = static_cast<uint8_t>((static_cast<uint32_t>(px[2]) * m) / 255u);
        px[3] = static_cast<uint8_t>((static_cast<uint32_t>(px[3]) * m) / 255u);
    }
    return NLE_OK;
}

NleStatus track_patch_rgba8(
    const uint8_t* prev_rgba,
    const uint8_t* curr_rgba,
    uint32_t width,
    uint32_t height,
    NleVec2 prev_center,
    uint32_t patch_radius_px,
    uint32_t search_radius_px,
    NleVec2& out_next_center,
    float& out_confidence
) noexcept {
    if (!prev_rgba || !curr_rgba || width < 4 || height < 4) {
        return NLE_ERR_INVALID_ARG;
    }

    const int pr = std::clamp<int>(static_cast<int>(patch_radius_px), 2, 24);
    const int sr = std::clamp<int>(static_cast<int>(search_radius_px), 1, 48);
    const int cx = std::clamp<int>(static_cast<int>(std::lround(prev_center.x * static_cast<float>(width))), pr, static_cast<int>(width) - 1 - pr);
    const int cy = std::clamp<int>(static_cast<int>(std::lround(prev_center.y * static_cast<float>(height))), pr, static_cast<int>(height) - 1 - pr);

    int best_x = cx;
    int best_y = cy;
    uint64_t best_sad = std::numeric_limits<uint64_t>::max();
    const uint64_t patch_pixels = static_cast<uint64_t>(2 * pr + 1) * static_cast<uint64_t>(2 * pr + 1);

    const int min_sx = std::max(pr, cx - sr);
    const int max_sx = std::min(static_cast<int>(width) - 1 - pr, cx + sr);
    const int min_sy = std::max(pr, cy - sr);
    const int max_sy = std::min(static_cast<int>(height) - 1 - pr, cy + sr);

    for (int sy = min_sy; sy <= max_sy; ++sy) {
        for (int sx = min_sx; sx <= max_sx; ++sx) {
            uint64_t sad = 0;
            for (int dy = -pr; dy <= pr; ++dy) {
                for (int dx = -pr; dx <= pr; ++dx) {
                    const int l0 = pixel_luma(prev_rgba, width, cx + dx, cy + dy);
                    const int l1 = pixel_luma(curr_rgba, width, sx + dx, sy + dy);
                    sad += static_cast<uint64_t>(std::abs(l0 - l1));
                }
                if (sad >= best_sad) {
                    break;
                }
            }
            if (sad < best_sad) {
                best_sad = sad;
                best_x = sx;
                best_y = sy;
            }
        }
    }

    out_next_center = NleVec2{
        static_cast<float>(best_x) / static_cast<float>(width),
        static_cast<float>(best_y) / static_cast<float>(height),
    };
    const double mean_err = static_cast<double>(best_sad) / static_cast<double>(patch_pixels * 255ULL);
    out_confidence = static_cast<float>(std::clamp(1.0 - mean_err, 0.0, 1.0));
    return NLE_OK;
}

NleStatus apply_color_grade_rgba8(
    const NleColorGradeParams& params,
    uint8_t* rgba,
    uint32_t width,
    uint32_t height
) noexcept {
    if (!rgba || width == 0 || height == 0) {
        return NLE_ERR_INVALID_ARG;
    }

    const float opacity = std::clamp(params.opacity, 0.0f, 1.0f);
    const bool has_grade =
        std::fabs(params.lift[0]) > 1e-5f || std::fabs(params.lift[1]) > 1e-5f ||
        std::fabs(params.lift[2]) > 1e-5f || std::fabs(params.gamma[0] - 1.0f) > 1e-5f ||
        std::fabs(params.gamma[1] - 1.0f) > 1e-5f || std::fabs(params.gamma[2] - 1.0f) > 1e-5f ||
        std::fabs(params.gain[0] - 1.0f) > 1e-5f || std::fabs(params.gain[1] - 1.0f) > 1e-5f ||
        std::fabs(params.gain[2] - 1.0f) > 1e-5f || std::fabs(params.saturation - 1.0f) > 1e-5f ||
        std::fabs(params.temperature) > 1e-5f;
    const bool has_opacity = std::fabs(opacity - 1.0f) > 1e-4f;
    if (!has_grade && !has_opacity) {
        return NLE_OK;
    }

    const float inv_g0 = 1.0f / std::max(params.gamma[0], 0.1f);
    const float inv_g1 = 1.0f / std::max(params.gamma[1], 0.1f);
    const float inv_g2 = 1.0f / std::max(params.gamma[2], 0.1f);
    const float temp_shift = params.temperature * 0.1f;

    const size_t pixel_count = static_cast<size_t>(width) * static_cast<size_t>(height);
    for (size_t i = 0; i < pixel_count; ++i) {
        uint8_t* px = rgba + i * 4;
        if (has_grade) {
            float r = static_cast<float>(px[0]) / 255.0f;
            float g = static_cast<float>(px[1]) / 255.0f;
            float b = static_cast<float>(px[2]) / 255.0f;

            r = std::pow(std::clamp(r + params.lift[0], 0.0f, 1.0f), inv_g0) * params.gain[0];
            g = std::pow(std::clamp(g + params.lift[1], 0.0f, 1.0f), inv_g1) * params.gain[1];
            b = std::pow(std::clamp(b + params.lift[2], 0.0f, 1.0f), inv_g2) * params.gain[2];

            const float luma = r * 0.2126f + g * 0.7152f + b * 0.0722f;
            r = luma + (r - luma) * params.saturation + temp_shift;
            g = luma + (g - luma) * params.saturation;
            b = luma + (b - luma) * params.saturation - temp_shift;

            px[0] = static_cast<uint8_t>(std::lround(std::clamp(r, 0.0f, 1.0f) * 255.0f));
            px[1] = static_cast<uint8_t>(std::lround(std::clamp(g, 0.0f, 1.0f) * 255.0f));
            px[2] = static_cast<uint8_t>(std::lround(std::clamp(b, 0.0f, 1.0f) * 255.0f));
        }
        if (has_opacity) {
            px[3] = static_cast<uint8_t>(std::lround(static_cast<float>(px[3]) * opacity));
        }
    }
    return NLE_OK;
}

NleStatus composite_overlay_rgba8(
    uint8_t* dst_rgba,
    uint32_t dst_width,
    uint32_t dst_height,
    const uint8_t* src_rgba,
    uint32_t src_width,
    uint32_t src_height,
    float opacity
) noexcept {
    if (!dst_rgba || !src_rgba || dst_width == 0 || dst_height == 0 ||
        src_width == 0 || src_height == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    const float alpha_scale = std::clamp(opacity, 0.0f, 1.0f);
    if (alpha_scale <= 1e-5f) {
        return NLE_OK;
    }

    for (uint32_t y = 0; y < dst_height; ++y) {
        const uint32_t sy = static_cast<uint32_t>(
            (static_cast<uint64_t>(y) * static_cast<uint64_t>(src_height)) /
            static_cast<uint64_t>(dst_height));
        const uint8_t* src_row = src_rgba + static_cast<size_t>(sy) * src_width * 4;
        uint8_t* dst_row = dst_rgba + static_cast<size_t>(y) * dst_width * 4;

        for (uint32_t x = 0; x < dst_width; ++x) {
            const uint32_t sx = static_cast<uint32_t>(
                (static_cast<uint64_t>(x) * static_cast<uint64_t>(src_width)) /
                static_cast<uint64_t>(dst_width));
            const uint8_t* s = src_row + static_cast<size_t>(sx) * 4;
            const float sa = static_cast<float>(s[3]) / 255.0f;
            if (sa > 0.01f) {
                uint8_t* d = dst_row + static_cast<size_t>(x) * 4;
                const float blend_a = sa * alpha_scale;
                const float inv_a = 1.0f - blend_a;
                d[0] = static_cast<uint8_t>(static_cast<float>(s[0]) * blend_a + static_cast<float>(d[0]) * inv_a);
                d[1] = static_cast<uint8_t>(static_cast<float>(s[1]) * blend_a + static_cast<float>(d[1]) * inv_a);
                d[2] = static_cast<uint8_t>(static_cast<float>(s[2]) * blend_a + static_cast<float>(d[2]) * inv_a);
            }
        }
    }
    return NLE_OK;
}

} // namespace nle::processing
