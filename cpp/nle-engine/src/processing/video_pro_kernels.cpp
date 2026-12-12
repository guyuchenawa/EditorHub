#include "processing/video_pro_kernels.hpp"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <vector>

namespace nle::processing {

NleStatus compute_video_scopes_rgba8(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    NleVideoScopesData& out_scopes
) noexcept {
    if (!rgba || width == 0 || height == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    std::memset(&out_scopes, 0, sizeof(out_scopes));

    const uint32_t step_x = std::max(1u, width / 256u);
    const uint32_t step_y = std::max(1u, height / 144u);

    for (uint32_t y = 0; y < height; y += step_y) {
        for (uint32_t x = 0; x < width; x += step_x) {
            const size_t idx = (static_cast<size_t>(y) * width + x) * 4u;
            const uint8_t r = rgba[idx + 0];
            const uint8_t g = rgba[idx + 1];
            const uint8_t b = rgba[idx + 2];

            const float rf = static_cast<float>(r);
            const float gf = static_cast<float>(g);
            const float bf = static_cast<float>(b);

            const float luma_f = 0.2126f * rf + 0.7152f * gf + 0.0722f * bf;
            const uint32_t luma_u8 = static_cast<uint32_t>(std::clamp(std::lround(luma_f), 0L, 255L));

            // Histogram [R, G, B, Luma]
            out_scopes.histogram[0 * 256 + r] += 1;
            out_scopes.histogram[1 * 256 + g] += 1;
            out_scopes.histogram[2 * 256 + b] += 1;
            out_scopes.histogram[3 * 256 + luma_u8] += 1;

            // Luma Waveform (128 cols x 64 rows; row 0 = top/bright)
            const uint32_t wf_x = std::min(127u, (x * 128u) / width);
            const uint32_t wf_y = 63u - std::min(63u, (luma_u8 * 64u) / 256u);
            out_scopes.luma_waveform[wf_y * 128u + wf_x] += 1;

            // RGB Parade (3 planes x 64 cols x 64 rows)
            const uint32_t p_x = std::min(63u, (x * 64u) / width);
            const uint32_t r_y = 63u - std::min(63u, (static_cast<uint32_t>(r) * 64u) / 256u);
            const uint32_t g_y = 63u - std::min(63u, (static_cast<uint32_t>(g) * 64u) / 256u);
            const uint32_t b_y = 63u - std::min(63u, (static_cast<uint32_t>(b) * 64u) / 256u);
            out_scopes.rgb_parade[0 * 4096u + r_y * 64u + p_x] += 1;
            out_scopes.rgb_parade[1 * 4096u + g_y * 64u + p_x] += 1;
            out_scopes.rgb_parade[2 * 4096u + b_y * 64u + p_x] += 1;

            // Vectorscope (64 x 64, Cb on X, Cr on Y inverted)
            const float cb = -0.168736f * rf - 0.331264f * gf + 0.5f * bf + 128.0f;
            const float cr = 0.5f * rf - 0.418688f * gf - 0.081312f * bf + 128.0f;
            const uint32_t vx = static_cast<uint32_t>(std::clamp(static_cast<int>(cb * 63.0f / 255.0f), 0, 63));
            const uint32_t vy = 63u - static_cast<uint32_t>(std::clamp(static_cast<int>(cr * 63.0f / 255.0f), 0, 63));
            out_scopes.vectorscope[vy * 64u + vx] += 1;
        }
    }
    return NLE_OK;
}

NleStatus estimate_motion_rgba8(
    const uint8_t* prev_rgba,
    const uint8_t* curr_rgba,
    uint32_t width,
    uint32_t height,
    NleMotionVector& out_motion
) noexcept {
    if (!prev_rgba || !curr_rgba || width < 16 || height < 16) {
        return NLE_ERR_INVALID_ARG;
    }
    out_motion = NleMotionVector{};

    const uint32_t cx = width / 2;
    const uint32_t cy = height / 2;
    const int half_w = static_cast<int>(std::min(width / 4, 32u));
    const int half_h = static_cast<int>(std::min(height / 4, 32u));
    const int search = 8;

    auto luma_at = [&](const uint8_t* img, int x, int y) -> int {
        const int sx = std::clamp(x, 0, static_cast<int>(width) - 1);
        const int sy = std::clamp(y, 0, static_cast<int>(height) - 1);
        const size_t i = (static_cast<size_t>(sy) * width + static_cast<size_t>(sx)) * 4u;
        return (static_cast<int>(img[i]) * 54 + static_cast<int>(img[i + 1]) * 183 + static_cast<int>(img[i + 2]) * 19) >> 8;
    };

    int64_t best_sad = INT64_MAX;
    int64_t worst_sad = 0;
    int best_dx = 0;
    int best_dy = 0;

    for (int dy = -search; dy <= search; dy += 2) {
        for (int dx = -search; dx <= search; dx += 2) {
            int64_t sad = 0;
            for (int py = -half_h; py <= half_h; py += 4) {
                for (int px = -half_w; px <= half_w; px += 4) {
                    const int p0 = luma_at(prev_rgba, static_cast<int>(cx) + px, static_cast<int>(cy) + py);
                    const int p1 = luma_at(curr_rgba, static_cast<int>(cx) + px + dx, static_cast<int>(cy) + py + dy);
                    sad += std::abs(p0 - p1);
                }
            }
            if (sad < best_sad) {
                best_sad = sad;
                best_dx = dx;
                best_dy = dy;
            }
            if (sad > worst_sad) {
                worst_sad = sad;
            }
        }
    }

    out_motion.dx = static_cast<float>(best_dx);
    out_motion.dy = static_cast<float>(best_dy);
    out_motion.d_angle_deg = 0.0f;
    out_motion.confidence = (worst_sad > 0)
        ? std::clamp(1.0f - static_cast<float>(best_sad) / static_cast<float>(worst_sad), 0.0f, 1.0f)
        : 1.0f;
    return NLE_OK;
}

NleStatus stabilize_trajectory(
    const NleMotionVector* raw_motions,
    size_t frame_count,
    float smoothness,
    float max_zoom_pct,
    NleMotionVector* out_corrections,
    float& out_recommended_scale
) noexcept {
    if (!raw_motions || !out_corrections || frame_count == 0) {
        return NLE_ERR_INVALID_ARG;
    }

    const int radius = std::clamp(static_cast<int>(std::lround(smoothness * 12.0f)), 1, 24);
    std::vector<float> cum_x(frame_count, 0.0f);
    std::vector<float> cum_y(frame_count, 0.0f);
    for (size_t i = 1; i < frame_count; ++i) {
        cum_x[i] = cum_x[i - 1] + raw_motions[i].dx;
        cum_y[i] = cum_y[i - 1] + raw_motions[i].dy;
    }

    float max_disp = 0.0f;
    for (size_t i = 0; i < frame_count; ++i) {
        float sum_x = 0.0f;
        float sum_y = 0.0f;
        int cnt = 0;
        const int i0 = std::max(0, static_cast<int>(i) - radius);
        const int i1 = std::min(static_cast<int>(frame_count) - 1, static_cast<int>(i) + radius);
        for (int j = i0; j <= i1; ++j) {
            sum_x += cum_x[static_cast<size_t>(j)];
            sum_y += cum_y[static_cast<size_t>(j)];
            ++cnt;
        }
        const float avg_x = sum_x / static_cast<float>(cnt);
        const float avg_y = sum_y / static_cast<float>(cnt);
        const float corr_x = avg_x - cum_x[i];
        const float corr_y = avg_y - cum_y[i];
        out_corrections[i].dx = corr_x;
        out_corrections[i].dy = corr_y;
        out_corrections[i].d_angle_deg = 0.0f;
        out_corrections[i].confidence = raw_motions[i].confidence;
        max_disp = std::max(max_disp, std::max(std::abs(corr_x), std::abs(corr_y)));
    }

    const float zoom_limit = std::clamp(max_zoom_pct, 0.0f, 35.0f) * 0.01f;
    const float needed = std::min(zoom_limit, max_disp * 0.002f);
    out_recommended_scale = 1.0f + needed;
    return NLE_OK;
}

NleStatus auto_reframe_rgba8(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    float target_aspect,
    NleAutoReframeResult& out_reframe
) noexcept {
    if (!rgba || width == 0 || height == 0 || target_aspect <= 0.05f) {
        return NLE_ERR_INVALID_ARG;
    }

    double wx = 0.0;
    double wy = 0.0;
    double wsum = 0.0;
    const uint32_t step = std::max(1u, std::min(width, height) / 64u);
    for (uint32_t y = step; y + step < height; y += step) {
        for (uint32_t x = step; x + step < width; x += step) {
            const size_t i = (static_cast<size_t>(y) * width + x) * 4u;
            const size_t ir = (static_cast<size_t>(y) * width + (x + step)) * 4u;
            const size_t id = (static_cast<size_t>(y + step) * width + x) * 4u;
            const int gx = std::abs(static_cast<int>(rgba[i]) - static_cast<int>(rgba[ir]));
            const int gy = std::abs(static_cast<int>(rgba[i]) - static_cast<int>(rgba[id]));
            const double edge = static_cast<double>(gx + gy) + 1.0;
            wx += edge * static_cast<double>(x);
            wy += edge * static_cast<double>(y);
            wsum += edge;
        }
    }

    const float cx = (wsum > 0.0) ? static_cast<float>(wx / wsum) : static_cast<float>(width) * 0.5f;
    const float cy = (wsum > 0.0) ? static_cast<float>(wy / wsum) : static_cast<float>(height) * 0.5f;

    const float src_aspect = static_cast<float>(width) / static_cast<float>(height);
    uint32_t cw = width;
    uint32_t ch = height;
    if (target_aspect < src_aspect) {
        cw = std::max(1u, static_cast<uint32_t>(std::lround(static_cast<float>(height) * target_aspect)));
    } else {
        ch = std::max(1u, static_cast<uint32_t>(std::lround(static_cast<float>(width) / target_aspect)));
    }
    cw = std::min(cw, width);
    ch = std::min(ch, height);

    out_reframe.center_x = std::clamp(cx, static_cast<float>(cw) * 0.5f, static_cast<float>(width) - static_cast<float>(cw) * 0.5f);
    out_reframe.center_y = std::clamp(cy, static_cast<float>(ch) * 0.5f, static_cast<float>(height) - static_cast<float>(ch) * 0.5f);
    out_reframe.crop_w = cw;
    out_reframe.crop_h = ch;
    return NLE_OK;
}

NleStatus render_title_overlay_rgba8(
    uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    const NleTitleStyleParams& style
) noexcept {
    if (!rgba || width < 16 || height < 16) {
        return NLE_ERR_INVALID_ARG;
    }

    const float prog = std::clamp(style.anim_progress, 0.0f, 1.0f);
    float alpha = std::clamp(style.box_alpha, 0.0f, 1.0f);
    if (style.anim_kind == 1) {
        alpha *= prog;
    }
    if (alpha <= 0.001f) {
        return NLE_OK;
    }

    int bx0 = static_cast<int>(width / 12);
    int bx1 = static_cast<int>(width - width / 12);
    int by0 = static_cast<int>(height * 72 / 100);
    int by1 = static_cast<int>(height * 88 / 100);

    if (style.template_kind == 1) { // Centered
        bx0 = static_cast<int>(width * 20 / 100);
        bx1 = static_cast<int>(width * 80 / 100);
        by0 = static_cast<int>(height * 40 / 100);
        by1 = static_cast<int>(height * 60 / 100);
    } else if (style.template_kind == 2) { // CaptionBar
        bx0 = static_cast<int>(width * 15 / 100);
        bx1 = static_cast<int>(width * 85 / 100);
        by0 = static_cast<int>(height * 82 / 100);
        by1 = static_cast<int>(height * 94 / 100);
    }

    if (style.anim_kind == 2) { // SlideUp
        const int shift = static_cast<int>((1.0f - prog) * static_cast<float>(height) * 0.08f);
        by0 += shift;
        by1 += shift;
    } else if (style.anim_kind == 3) { // Typewriter reveal width
        bx1 = bx0 + static_cast<int>(static_cast<float>(bx1 - bx0) * prog);
    }

    bx0 = std::clamp(bx0, 0, static_cast<int>(width));
    bx1 = std::clamp(bx1, bx0, static_cast<int>(width));
    by0 = std::clamp(by0, 0, static_cast<int>(height));
    by1 = std::clamp(by1, by0, static_cast<int>(height));

    for (int y = by0; y < by1; ++y) {
        for (int x = bx0; x < bx1; ++x) {
            const size_t i = (static_cast<size_t>(y) * width + static_cast<size_t>(x)) * 4u;
            const bool is_accent_bar = (style.template_kind == 0 && x < bx0 + 4);
            const uint8_t sr = is_accent_bar ? style.accent_r : style.bg_r;
            const uint8_t sg = is_accent_bar ? style.accent_g : style.bg_g;
            const uint8_t sb = is_accent_bar ? style.accent_b : style.bg_b;
            rgba[i + 0] = static_cast<uint8_t>(rgba[i + 0] * (1.0f - alpha) + sr * alpha);
            rgba[i + 1] = static_cast<uint8_t>(rgba[i + 1] * (1.0f - alpha) + sg * alpha);
            rgba[i + 2] = static_cast<uint8_t>(rgba[i + 2] * (1.0f - alpha) + sb * alpha);
        }
    }
    return NLE_OK;
}

} // namespace nle::processing
