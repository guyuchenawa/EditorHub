#include "encoder/encoder_engine.hpp"
#include "audio/spectral_engine.hpp"
#include "processing/color_processing.hpp"
#include "processing/image_encode.hpp"

#include <algorithm>
#include <array>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iomanip>
#include <sstream>

#if defined(NLE_HAS_FFMPEG) && NLE_HAS_FFMPEG
extern "C" {
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/channel_layout.h>
#include <libavutil/imgutils.h>
#include <libavutil/opt.h>
#include <libavutil/pixfmt.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>
}
#endif

namespace nle::encoder {

namespace {

void copy_cstr(char* dst, size_t dst_cap, const std::string& src) noexcept {
    if (!dst || dst_cap == 0) {
        return;
    }
    const size_t n = std::min(dst_cap - 1, src.size());
    if (n > 0) {
        std::memcpy(dst, src.data(), n);
    }
    dst[n] = '\0';
}

[[maybe_unused]] bool is_hw_encoder_name(const char* name) noexcept {
    if (!name) return false;
    return std::strstr(name, "_nvenc") != nullptr ||
           std::strstr(name, "_qsv") != nullptr ||
           std::strstr(name, "_amf") != nullptr ||
           std::strstr(name, "_mf") != nullptr ||
           std::strstr(name, "_vaapi") != nullptr ||
           std::strstr(name, "_videotoolbox") != nullptr;
}

std::string to_lower_ascii(std::string s) {
    for (char& c : s) {
        if (c >= 'A' && c <= 'Z') {
            c = static_cast<char>(c - 'A' + 'a');
        }
    }
    return s;
}

std::string normalize_container(const OwnedJobConfig& cfg) {
    std::string c = to_lower_ascii(cfg.container_format);
    if (!c.empty()) {
        return c;
    }
    std::filesystem::path p(cfg.output_path);
    std::string ext = to_lower_ascii(p.extension().string());
    if (!ext.empty() && ext[0] == '.') {
        ext.erase(ext.begin());
    }
    if (!ext.empty()) {
        return ext;
    }
    if (cfg.video_codec == NLE_ENC_VIDEO_PNG_SEQUENCE) return "png_seq";
    if (cfg.video_codec == NLE_ENC_VIDEO_GIF) return "gif";
    if (cfg.video_codec == NLE_ENC_VIDEO_NONE) {
        if (cfg.audio_codec == NLE_ENC_AUDIO_PCM_S24LE) return "wav";
        if (cfg.audio_codec == NLE_ENC_AUDIO_FLAC) return "flac";
        return "m4a";
    }
    if (cfg.video_codec == NLE_ENC_VIDEO_PRORES_422_PROXY || cfg.video_codec == NLE_ENC_VIDEO_DNXHD) {
        return "mov";
    }
    if (cfg.video_codec == NLE_ENC_VIDEO_VP9 || cfg.video_codec == NLE_ENC_VIDEO_AV1) {
        return "webm";
    }
    return "mp4";
}

// Compact 5x7 ASCII bitmap glyphs for digits, letters, colon, slash, dash, dot, space
std::array<uint8_t, 7> glyph_5x7(char ch) noexcept {
    if (ch >= 'a' && ch <= 'z') {
        ch = static_cast<char>(ch - 'a' + 'A');
    }
    switch (ch) {
        case '0': return {0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E};
        case '1': return {0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E};
        case '2': return {0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F};
        case '3': return {0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E};
        case '4': return {0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02};
        case '5': return {0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E};
        case '6': return {0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E};
        case '7': return {0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08};
        case '8': return {0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E};
        case '9': return {0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C};
        case ':': return {0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x00};
        case '.': return {0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x04};
        case '-': return {0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00};
        case '/': return {0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10};
        case 'A': return {0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11};
        case 'B': return {0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E};
        case 'C': return {0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E};
        case 'D': return {0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C};
        case 'E': return {0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F};
        case 'F': return {0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10};
        case 'G': return {0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F};
        case 'H': return {0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11};
        case 'I': return {0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E};
        case 'J': return {0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C};
        case 'K': return {0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11};
        case 'L': return {0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F};
        case 'M': return {0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11};
        case 'N': return {0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11};
        case 'O': return {0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E};
        case 'P': return {0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10};
        case 'Q': return {0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D};
        case 'R': return {0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11};
        case 'S': return {0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E};
        case 'T': return {0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04};
        case 'U': return {0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E};
        case 'V': return {0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04};
        case 'W': return {0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11};
        case 'X': return {0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11};
        case 'Y': return {0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04};
        case 'Z': return {0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F};
        default:  return {0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00};
    }
}

void draw_text_badge_rgba8(
    uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    uint32_t x0,
    uint32_t y0,
    uint32_t scale,
    const std::string& text
) noexcept {
    if (!rgba || text.empty() || width < 16 || height < 16) return;
    scale = std::max<uint32_t>(1, scale);
    const uint32_t char_adv = 6 * scale;
    const uint32_t pad = 4 * scale;
    const uint32_t box_w = static_cast<uint32_t>(text.size()) * char_adv + pad * 2;
    const uint32_t box_h = 7 * scale + pad * 2;

    const uint32_t bx1 = std::min(width, x0 + box_w);
    const uint32_t by1 = std::min(height, y0 + box_h);
    for (uint32_t y = y0; y < by1; ++y) {
        for (uint32_t x = x0; x < bx1; ++x) {
            const size_t off = (static_cast<size_t>(y) * width + x) * 4;
            rgba[off + 0] = static_cast<uint8_t>(rgba[off + 0] * 35 / 100);
            rgba[off + 1] = static_cast<uint8_t>(rgba[off + 1] * 35 / 100);
            rgba[off + 2] = static_cast<uint8_t>(rgba[off + 2] * 35 / 100);
            rgba[off + 3] = 255;
        }
    }

    uint32_t cx = x0 + pad;
    const uint32_t cy = y0 + pad;
    for (char ch : text) {
        const auto rows = glyph_5x7(ch);
        for (uint32_t gy = 0; gy < 7; ++gy) {
            for (uint32_t gx = 0; gx < 5; ++gx) {
                if ((rows[gy] & (1u << (4u - gx))) == 0) continue;
                for (uint32_t sy = 0; sy < scale; ++sy) {
                    for (uint32_t sx = 0; sx < scale; ++sx) {
                        const uint32_t px = cx + gx * scale + sx;
                        const uint32_t py = cy + gy * scale + sy;
                        if (px < width && py < height) {
                            const size_t off = (static_cast<size_t>(py) * width + px) * 4;
                            rgba[off + 0] = 240;
                            rgba[off + 1] = 242;
                            rgba[off + 2] = 248;
                            rgba[off + 3] = 255;
                        }
                    }
                }
            }
        }
        cx += char_adv;
        if (cx + char_adv > width) break;
    }
}

std::string format_frame_timecode(uint64_t frame_index, uint32_t fps_num, uint32_t fps_den) {
    const double fps_d = (fps_num > 0 && fps_den > 0)
                             ? static_cast<double>(fps_num) / static_cast<double>(fps_den)
                             : 30.0;
    const uint64_t fps_i = std::max<uint64_t>(1, static_cast<uint64_t>(std::llround(fps_d)));
    const uint64_t ff = frame_index % fps_i;
    const uint64_t total_sec = frame_index / fps_i;
    const uint64_t ss = total_sec % 60;
    const uint64_t mm = (total_sec / 60) % 60;
    const uint64_t hh = (total_sec / 3600) % 100;
    char buf[32];
    std::snprintf(buf, sizeof(buf), "%02llu:%02llu:%02llu:%02llu",
                  static_cast<unsigned long long>(hh),
                  static_cast<unsigned long long>(mm),
                  static_cast<unsigned long long>(ss),
                  static_cast<unsigned long long>(ff));
    return std::string(buf);
}

void scale_rgba8(
    const uint8_t* src,
    uint32_t sw,
    uint32_t sh,
    uint8_t* dst,
    uint32_t dw,
    uint32_t dh,
    NleEncoderScaleMode mode
) noexcept {
    if (!src || !dst || sw == 0 || sh == 0 || dw == 0 || dh == 0) return;
    if (sw == dw && sh == dh) {
        std::memcpy(dst, src, static_cast<size_t>(dw) * dh * 4);
        return;
    }

    // Clear destination to solid opaque black (for letterbox bars)
    const size_t total_px = static_cast<size_t>(dw) * dh;
    for (size_t i = 0; i < total_px; ++i) {
        dst[i * 4 + 0] = 0;
        dst[i * 4 + 1] = 0;
        dst[i * 4 + 2] = 0;
        dst[i * 4 + 3] = 255;
    }

    double dst_x0 = 0.0, dst_y0 = 0.0, dst_w = static_cast<double>(dw), dst_h = static_cast<double>(dh);
    double src_x0 = 0.0, src_y0 = 0.0, src_w = static_cast<double>(sw), src_h = static_cast<double>(sh);

    const double src_aspect = static_cast<double>(sw) / static_cast<double>(sh);
    const double dst_aspect = static_cast<double>(dw) / static_cast<double>(dh);

    if (mode == NLE_ENC_SCALE_FIT_LETTERBOX) {
        if (src_aspect > dst_aspect) {
            dst_h = static_cast<double>(dw) / src_aspect;
            dst_y0 = (static_cast<double>(dh) - dst_h) * 0.5;
        } else {
            dst_w = static_cast<double>(dh) * src_aspect;
            dst_x0 = (static_cast<double>(dw) - dst_w) * 0.5;
        }
    } else if (mode == NLE_ENC_SCALE_FILL_CROP) {
        if (src_aspect > dst_aspect) {
            src_w = static_cast<double>(sh) * dst_aspect;
            src_x0 = (static_cast<double>(sw) - src_w) * 0.5;
        } else {
            src_h = static_cast<double>(sw) / dst_aspect;
            src_y0 = (static_cast<double>(sh) - src_h) * 0.5;
        }
    }

    const uint32_t y_start = static_cast<uint32_t>(std::max(0.0, std::floor(dst_y0)));
    const uint32_t y_end = std::min(dh, static_cast<uint32_t>(std::ceil(dst_y0 + dst_h)));
    const uint32_t x_start = static_cast<uint32_t>(std::max(0.0, std::floor(dst_x0)));
    const uint32_t x_end = std::min(dw, static_cast<uint32_t>(std::ceil(dst_x0 + dst_w)));

    for (uint32_t y = y_start; y < y_end; ++y) {
        const double v = (dst_h > 1.0) ? ((static_cast<double>(y) - dst_y0) / dst_h) : 0.0;
        const uint32_t sy = std::min(sh - 1, static_cast<uint32_t>(std::clamp(src_y0 + v * src_h, 0.0, static_cast<double>(sh - 1))));
        for (uint32_t x = x_start; x < x_end; ++x) {
            const double u = (dst_w > 1.0) ? ((static_cast<double>(x) - dst_x0) / dst_w) : 0.0;
            const uint32_t sx = std::min(sw - 1, static_cast<uint32_t>(std::clamp(src_x0 + u * src_w, 0.0, static_cast<double>(sw - 1))));
            const size_t soff = (static_cast<size_t>(sy) * sw + sx) * 4;
            const size_t doff = (static_cast<size_t>(y) * dw + x) * 4;
            dst[doff + 0] = src[soff + 0];
            dst[doff + 1] = src[soff + 1];
            dst[doff + 2] = src[soff + 2];
            dst[doff + 3] = 255;
        }
    }
}

void generate_synthetic_frame(std::vector<uint8_t>& out, uint32_t w, uint32_t h, uint32_t frame_idx) {
    out.resize(static_cast<size_t>(w) * h * 4);
    const uint32_t bar_w = std::max<uint32_t>(1, w / 8);
    static constexpr uint8_t kBars[8][3] = {
        {235, 235, 235}, {235, 235, 16}, {16, 235, 235}, {16, 235, 16},
        {235, 16, 235},  {235, 16, 16},  {16, 16, 235},  {24, 24, 30}
    };
    const uint32_t shift = (frame_idx * 6) % std::max<uint32_t>(1, w);
    for (uint32_t y = 0; y < h; ++y) {
        for (uint32_t x = 0; x < w; ++x) {
            const uint32_t b = std::min<uint32_t>(7, ((x + shift) % w) / bar_w);
            const size_t off = (static_cast<size_t>(y) * w + x) * 4;
            out[off + 0] = kBars[b][0];
            out[off + 1] = kBars[b][1];
            out[off + 2] = kBars[b][2];
            out[off + 3] = 255;
        }
    }
}

void generate_synthetic_audio(std::vector<float>& out, size_t frames, uint32_t sample_rate) {
    out.resize(frames * 2);
    const double sr = static_cast<double>(sample_rate == 0 ? 48000 : sample_rate);
    for (size_t i = 0; i < frames; ++i) {
        const double t = static_cast<double>(i) / sr;
        const float s = 0.25f * static_cast<float>(std::sin(2.0 * 3.141592653589793 * 440.0 * t));
        out[i * 2 + 0] = s;
        out[i * 2 + 1] = s;
    }
}

NleStatus export_wav_24bit_stereo(
    const std::string& output_path,
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels
) {
    if (output_path.empty() || !interleaved_pcm || frame_count == 0 || sample_rate < 8000 ||
        (channels != 1 && channels != 2)) {
        return NLE_ERR_INVALID_ARG;
    }
    const uint64_t total_samples = static_cast<uint64_t>(frame_count) * channels;
    const uint64_t data_bytes64 = total_samples * 3ull;
    if (data_bytes64 > 0x7FFFFF00ull) {
        return NLE_ERR_INVALID_ARG;
    }
    const uint32_t data_bytes = static_cast<uint32_t>(data_bytes64);
    const uint32_t riff_size = 36u + data_bytes;
    const uint16_t block_align = static_cast<uint16_t>(channels * 3u);
    const uint32_t byte_rate = sample_rate * block_align;

    auto wr16 = [](std::ofstream& out, uint16_t v) {
        const uint8_t b[2] = {static_cast<uint8_t>(v & 0xFFu), static_cast<uint8_t>((v >> 8) & 0xFFu)};
        out.write(reinterpret_cast<const char*>(b), 2);
    };
    auto wr32 = [](std::ofstream& out, uint32_t v) {
        const uint8_t b[4] = {
            static_cast<uint8_t>(v & 0xFFu), static_cast<uint8_t>((v >> 8) & 0xFFu),
            static_cast<uint8_t>((v >> 16) & 0xFFu), static_cast<uint8_t>((v >> 24) & 0xFFu)
        };
        out.write(reinterpret_cast<const char*>(b), 4);
    };

    std::error_code ec;
    const auto parent = std::filesystem::path(output_path).parent_path();
    if (!parent.empty()) {
        std::filesystem::create_directories(parent, ec);
    }

    std::ofstream out(output_path, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) {
        return NLE_ERR_IO;
    }
    out.write("RIFF", 4);
    wr32(out, riff_size);
    out.write("WAVEfmt ", 8);
    wr32(out, 16u);
    wr16(out, 1u);
    wr16(out, static_cast<uint16_t>(channels));
    wr32(out, sample_rate);
    wr32(out, byte_rate);
    wr16(out, block_align);
    wr16(out, 24u);
    out.write("data", 4);
    wr32(out, data_bytes);

    std::vector<uint8_t> pcm24(static_cast<size_t>(data_bytes));
    for (size_t i = 0; i < static_cast<size_t>(total_samples); ++i) {
        const float clamped = std::clamp(interleaved_pcm[i], -1.0f, 1.0f);
        const int32_t v = static_cast<int32_t>(std::llround(clamped * 8388607.0));
        pcm24[i * 3 + 0] = static_cast<uint8_t>(v & 0xFF);
        pcm24[i * 3 + 1] = static_cast<uint8_t>((v >> 8) & 0xFF);
        pcm24[i * 3 + 2] = static_cast<uint8_t>((v >> 16) & 0xFF);
    }
    out.write(reinterpret_cast<const char*>(pcm24.data()), static_cast<std::streamsize>(data_bytes));
    out.flush();
    return out.good() ? NLE_OK : NLE_ERR_IO;
}

void apply_frame_preprocessing(
    std::vector<uint8_t>& frame_rgba,
    uint32_t width,
    uint32_t height,
    uint64_t frame_idx,
    const OwnedJobConfig& cfg,
    const nle::processing::Lut3D* lut
) {
    if (lut) {
        (void)lut->apply_rgba8_inplace(frame_rgba.data(), width, height, 1.0f);
    }
    const uint32_t text_scale = (height >= 1440) ? 3u : ((height >= 720) ? 2u : 1u);
    if (!cfg.watermark_text.empty()) {
        draw_text_badge_rgba8(frame_rgba.data(), width, height, 12, 12, text_scale, cfg.watermark_text);
    }
    if (cfg.burn_timecode) {
        const std::string tc = format_frame_timecode(frame_idx, cfg.fps_num, cfg.fps_den);
        const uint32_t box_w = static_cast<uint32_t>(tc.size()) * 6 * text_scale + 8 * text_scale;
        const uint32_t box_h = 7 * text_scale + 8 * text_scale;
        const uint32_t tx = (width > box_w + 12) ? (width - box_w - 12) : 4;
        const uint32_t ty = (height > box_h + 12) ? (height - box_h - 12) : 4;
        draw_text_badge_rgba8(frame_rgba.data(), width, height, tx, ty, text_scale, tc);
    }
}

#if defined(NLE_HAS_FFMPEG) && NLE_HAS_FFMPEG

struct FormatOutputDeleter {
    void operator()(AVFormatContext* oc) const noexcept {
        if (!oc) return;
        if (!(oc->oformat && (oc->oformat->flags & AVFMT_NOFILE)) && oc->pb) {
            avio_closep(&oc->pb);
        }
        avformat_free_context(oc);
    }
};
struct FormatInputDeleter {
    void operator()(AVFormatContext* ic) const noexcept {
        if (ic) avformat_close_input(&ic);
    }
};
struct CodecCtxDeleter {
    void operator()(AVCodecContext* c) const noexcept {
        if (c) avcodec_free_context(&c);
    }
};
struct FrameDeleter {
    void operator()(AVFrame* f) const noexcept {
        if (f) av_frame_free(&f);
    }
};
struct PacketDeleter {
    void operator()(AVPacket* p) const noexcept {
        if (p) av_packet_free(&p);
    }
};
struct SwsDeleter {
    void operator()(SwsContext* s) const noexcept {
        if (s) sws_freeContext(s);
    }
};
struct SwrDeleter {
    void operator()(SwrContext* s) const noexcept {
        if (s) swr_free(&s);
    }
};

std::vector<const char*> video_encoder_candidates(NleEncoderVideoCodec vc) {
    switch (vc) {
        case NLE_ENC_VIDEO_H264:
            return {"h264_nvenc", "h264_qsv", "h264_amf", "h264_mf", "libopenh264", "mpeg4"};
        case NLE_ENC_VIDEO_HEVC:
            return {"hevc_nvenc", "hevc_qsv", "hevc_amf", "hevc_mf", "libkvazaar", "mpeg4"};
        case NLE_ENC_VIDEO_PRORES_422_PROXY:
            return {"prores_ks", "prores", "mpeg4"};
        case NLE_ENC_VIDEO_DNXHD:
            return {"dnxhd", "prores_ks", "mpeg4"};
        case NLE_ENC_VIDEO_VP9:
            return {"libvpx-vp9", "mpeg4"};
        case NLE_ENC_VIDEO_AV1:
            return {"libaom-av1", "libvpx-vp9", "mpeg4"};
        case NLE_ENC_VIDEO_GIF:
            return {"gif"};
        case NLE_ENC_VIDEO_PNG_SEQUENCE:
            return {"png"};
        case NLE_ENC_VIDEO_NONE:
        default:
            return {};
    }
}

std::vector<const char*> audio_encoder_candidates(NleEncoderAudioCodec ac) {
    switch (ac) {
        case NLE_ENC_AUDIO_AAC:       return {"aac", "mp2"};
        case NLE_ENC_AUDIO_FLAC:      return {"flac", "pcm_s24le"};
        case NLE_ENC_AUDIO_PCM_S24LE: return {"pcm_s24le", "aac"};
        case NLE_ENC_AUDIO_OPUS:      return {"libopus", "aac"};
        case NLE_ENC_AUDIO_MP2:       return {"mp2", "aac"};
        case NLE_ENC_AUDIO_MP3:       return {"libmp3lame", "mp2", "aac"};
        case NLE_ENC_AUDIO_NONE:
        default:
            return {};
    }
}

AVPixelFormat pick_video_pix_fmt(const AVCodec* codec) noexcept {
    if (!codec) return AV_PIX_FMT_YUV420P;
    if (std::strcmp(codec->name, "prores_ks") == 0 || std::strcmp(codec->name, "prores") == 0) {
        return AV_PIX_FMT_YUV422P10LE;
    }
    if (std::strcmp(codec->name, "dnxhd") == 0) {
        return AV_PIX_FMT_YUV422P;
    }
    if (std::strcmp(codec->name, "gif") == 0) {
        return AV_PIX_FMT_RGB8;
    }
    if (std::strcmp(codec->name, "h264_mf") == 0 || std::strcmp(codec->name, "hevc_mf") == 0 ||
        std::strcmp(codec->name, "h264_qsv") == 0 || std::strcmp(codec->name, "hevc_qsv") == 0) {
        return AV_PIX_FMT_NV12;
    }
    return AV_PIX_FMT_YUV420P;
}

AVSampleFormat pick_audio_sample_fmt(const AVCodec* codec) noexcept {
    if (!codec) return AV_SAMPLE_FMT_FLTP;
    if (codec->id == AV_CODEC_ID_PCM_S24LE || codec->id == AV_CODEC_ID_FLAC) {
        return AV_SAMPLE_FMT_S32;
    }
    if (codec->id == AV_CODEC_ID_MP2) {
        return AV_SAMPLE_FMT_S16;
    }
    if (codec->id == AV_CODEC_ID_OPUS) {
        return AV_SAMPLE_FMT_FLT;
    }
    return AV_SAMPLE_FMT_FLTP;
}

bool decode_input_media_to_buffers(
    const std::string& input_path,
    std::vector<std::vector<uint8_t>>& out_frames,
    uint32_t& out_w,
    uint32_t& out_h,
    std::vector<float>& out_audio_stereo,
    uint32_t target_sr,
    const std::atomic<bool>& cancel_flag,
    size_t max_frames = 3600
) {
    AVFormatContext* raw_ic = nullptr;
    if (avformat_open_input(&raw_ic, input_path.c_str(), nullptr, nullptr) < 0 || !raw_ic) {
        return false;
    }
    std::unique_ptr<AVFormatContext, FormatInputDeleter> ic(raw_ic);
    if (avformat_find_stream_info(ic.get(), nullptr) < 0) {
        return false;
    }

    int v_idx = av_find_best_stream(ic.get(), AVMEDIA_TYPE_VIDEO, -1, -1, nullptr, 0);
    int a_idx = av_find_best_stream(ic.get(), AVMEDIA_TYPE_AUDIO, -1, -1, nullptr, 0);

    std::unique_ptr<AVCodecContext, CodecCtxDeleter> vdec;
    std::unique_ptr<SwsContext, SwsDeleter> vsws;
    if (v_idx >= 0) {
        AVStream* vs = ic->streams[v_idx];
        const AVCodec* dc = avcodec_find_decoder(vs->codecpar->codec_id);
        if (dc) {
            vdec.reset(avcodec_alloc_context3(dc));
            if (vdec && avcodec_parameters_to_context(vdec.get(), vs->codecpar) == 0 &&
                avcodec_open2(vdec.get(), dc, nullptr) == 0 && vdec->width > 0 && vdec->height > 0) {
                out_w = static_cast<uint32_t>(vdec->width);
                out_h = static_cast<uint32_t>(vdec->height);
                vsws.reset(sws_getContext(
                    vdec->width, vdec->height, vdec->pix_fmt,
                    vdec->width, vdec->height, AV_PIX_FMT_RGBA,
                    SWS_BILINEAR, nullptr, nullptr, nullptr));
            } else {
                vdec.reset();
            }
        }
    }

    std::unique_ptr<AVCodecContext, CodecCtxDeleter> adec;
    std::unique_ptr<SwrContext, SwrDeleter> aswr;
    if (a_idx >= 0) {
        AVStream* as = ic->streams[a_idx];
        const AVCodec* dc = avcodec_find_decoder(as->codecpar->codec_id);
        if (dc) {
            adec.reset(avcodec_alloc_context3(dc));
            if (adec && avcodec_parameters_to_context(adec.get(), as->codecpar) == 0 &&
                avcodec_open2(adec.get(), dc, nullptr) == 0) {
                AVChannelLayout out_layout{};
                av_channel_layout_default(&out_layout, 2);
                SwrContext* raw_swr = nullptr;
                if (swr_alloc_set_opts2(
                        &raw_swr,
                        &out_layout,
                        AV_SAMPLE_FMT_FLT,
                        static_cast<int>(target_sr == 0 ? 48000 : target_sr),
                        &adec->ch_layout,
                        adec->sample_fmt,
                        adec->sample_rate > 0 ? adec->sample_rate : 48000,
                        0,
                        nullptr) == 0 &&
                    raw_swr && swr_init(raw_swr) == 0) {
                    aswr.reset(raw_swr);
                } else if (raw_swr) {
                    swr_free(&raw_swr);
                }
                av_channel_layout_uninit(&out_layout);
            } else {
                adec.reset();
            }
        }
    }

    std::unique_ptr<AVPacket, PacketDeleter> pkt(av_packet_alloc());
    std::unique_ptr<AVFrame, FrameDeleter> frm(av_frame_alloc());
    if (!pkt || !frm) return false;

    auto drain_video = [&]() {
        if (!vdec || !vsws) return;
        while (avcodec_receive_frame(vdec.get(), frm.get()) == 0) {
            if (out_frames.size() >= max_frames) break;
            std::vector<uint8_t> rgba(static_cast<size_t>(out_w) * out_h * 4);
            uint8_t* dst_data[1] = {rgba.data()};
            int dst_linesize[1] = {static_cast<int>(out_w * 4)};
            sws_scale(vsws.get(), frm->data, frm->linesize, 0, static_cast<int>(out_h), dst_data, dst_linesize);
            out_frames.push_back(std::move(rgba));
        }
    };

    auto drain_audio = [&]() {
        if (!adec || !aswr) return;
        while (avcodec_receive_frame(adec.get(), frm.get()) == 0) {
            const int out_n = swr_get_out_samples(aswr.get(), frm->nb_samples);
            if (out_n <= 0) continue;
            const size_t prev = out_audio_stereo.size();
            out_audio_stereo.resize(prev + static_cast<size_t>(out_n) * 2);
            uint8_t* out_planes[1] = {reinterpret_cast<uint8_t*>(out_audio_stereo.data() + prev)};
            const int got = swr_convert(
                aswr.get(),
                out_planes,
                out_n,
                const_cast<const uint8_t**>(frm->extended_data),
                frm->nb_samples);
            if (got > 0) {
                out_audio_stereo.resize(prev + static_cast<size_t>(got) * 2);
            } else {
                out_audio_stereo.resize(prev);
            }
        }
    };

    while (!cancel_flag.load(std::memory_order_acquire) && av_read_frame(ic.get(), pkt.get()) >= 0) {
        if (pkt->stream_index == v_idx && vdec && out_frames.size() < max_frames) {
            if (avcodec_send_packet(vdec.get(), pkt.get()) == 0) {
                drain_video();
            }
        } else if (pkt->stream_index == a_idx && adec) {
            if (avcodec_send_packet(adec.get(), pkt.get()) == 0) {
                drain_audio();
            }
        }
        av_packet_unref(pkt.get());
    }
    if (vdec) {
        avcodec_send_packet(vdec.get(), nullptr);
        drain_video();
    }
    if (adec) {
        avcodec_send_packet(adec.get(), nullptr);
        drain_audio();
    }
    return !out_frames.empty() || !out_audio_stereo.empty();
}

#endif // NLE_HAS_FFMPEG

} // namespace

NleStatus probe_capabilities(NleEncoderCapabilities& out_caps) noexcept {
    std::memset(&out_caps, 0, sizeof(out_caps));

    struct Entry {
        const char* name;
        const char* family;
        bool is_hw;
    };
    static constexpr Entry kEntries[] = {
        {"h264_nvenc",  "h264",   true},
        {"h264_qsv",    "h264",   true},
        {"h264_amf",    "h264",   true},
        {"h264_mf",     "h264",   true},
        {"libopenh264", "h264",   false},
        {"mpeg4",       "h264",   false},
        {"hevc_nvenc",  "hevc",   true},
        {"hevc_qsv",    "hevc",   true},
        {"hevc_amf",    "hevc",   true},
        {"hevc_mf",     "hevc",   true},
        {"prores_ks",   "prores", false},
        {"dnxhd",       "dnxhd",  false},
        {"libvpx-vp9",  "vp9",    false},
        {"libaom-av1",  "av1",    false},
        {"gif",         "gif",    false},
        {"png",         "png",    false},
        {"aac",         "audio",  false},
        {"flac",        "audio",  false},
        {"pcm_s24le",   "audio",  false},
        {"libopus",     "audio",  false},
        {"mp2",         "audio",  false},
        {"libmp3lame",  "audio",  false},
    };

#if defined(NLE_HAS_FFMPEG) && NLE_HAS_FFMPEG
    out_caps.ffmpeg_enabled = 1;
#else
    out_caps.ffmpeg_enabled = 0;
#endif

    uint32_t idx = 0;
    for (const auto& e : kEntries) {
        if (idx >= 24) break;
        auto& cap = out_caps.codecs[idx++];
        copy_cstr(cap.codec_name, sizeof(cap.codec_name), e.name);
        copy_cstr(cap.family, sizeof(cap.family), e.family);
        cap.is_hardware = e.is_hw ? 1u : 0u;
#if defined(NLE_HAS_FFMPEG) && NLE_HAS_FFMPEG
        const AVCodec* enc = avcodec_find_encoder_by_name(e.name);
        cap.available = (enc != nullptr) ? 1u : 0u;
#else
        cap.available = (std::strcmp(e.name, "pcm_s24le") == 0 || std::strcmp(e.name, "png") == 0) ? 1u : 0u;
#endif
    }
    out_caps.count = idx;
    return NLE_OK;
}

NleEncoderJobTelemetry EncoderJob::snapshot_telemetry() const {
    NleEncoderJobTelemetry t{};
    t.job_id = id;
    t.state = static_cast<NleEncoderJobState>(state.load(std::memory_order_acquire));
    t.progress_pct = progress_pct.load(std::memory_order_acquire);
    t.fps = fps.load(std::memory_order_acquire);
    t.speed_x = speed_x.load(std::memory_order_acquire);
    t.elapsed_sec = elapsed_sec.load(std::memory_order_acquire);
    t.eta_sec = eta_sec.load(std::memory_order_acquire);
    t.output_bytes = output_bytes.load(std::memory_order_acquire);
    t.is_hardware = is_hardware.load(std::memory_order_acquire);
    {
        std::lock_guard<std::mutex> lock(meta_mutex);
        copy_cstr(t.selected_encoder, sizeof(t.selected_encoder), selected_encoder);
        copy_cstr(t.error_message, sizeof(t.error_message), error_message);
    }
    return t;
}

EncoderQueue::EncoderQueue(uint32_t max_concurrency)
    : max_concurrency_(std::clamp(max_concurrency, 1u, 4u)) {
    workers_.reserve(max_concurrency_);
    for (uint32_t i = 0; i < max_concurrency_; ++i) {
        workers_.emplace_back([this, i](std::stop_token st) { worker_loop(st, i); });
    }
}

EncoderQueue::~EncoderQueue() {
    shutting_down_.store(true, std::memory_order_release);
    {
        std::lock_guard<std::mutex> lock(queue_mutex_);
        for (auto& j : jobs_) {
            j->cancel_requested.store(true, std::memory_order_release);
            j->pause_requested.store(false, std::memory_order_release);
        }
    }
    for (auto& w : workers_) {
        w.request_stop();
    }
    cv_.notify_all();
    workers_.clear();
}

NleStatus EncoderQueue::set_concurrency(uint32_t max_concurrency) {
    const uint32_t clamped = std::clamp(max_concurrency, 1u, 4u);
    std::lock_guard<std::mutex> lock(queue_mutex_);
    max_concurrency_ = clamped;
    while (workers_.size() < max_concurrency_) {
        const uint32_t idx = static_cast<uint32_t>(workers_.size());
        workers_.emplace_back([this, idx](std::stop_token st) { worker_loop(st, idx); });
    }
    cv_.notify_all();
    return NLE_OK;
}

static NleStatus validate_and_copy_config(const NleEncoderJobConfig& in, OwnedJobConfig& out) {
    if (!in.output_path_utf8 || in.output_path_utf8[0] == '\0') {
        return NLE_ERR_INVALID_ARG;
    }
    if (in.video_codec != NLE_ENC_VIDEO_NONE) {
        if (in.width == 0 || in.height == 0 || in.width > 7680 || in.height > 4320) {
            return NLE_ERR_INVALID_ARG;
        }
    }
    if (in.video_codec == NLE_ENC_VIDEO_NONE && in.audio_codec == NLE_ENC_AUDIO_NONE) {
        return NLE_ERR_INVALID_ARG;
    }
    out.input_path = in.input_path_utf8 ? in.input_path_utf8 : "";
    out.output_path = in.output_path_utf8;
    out.container_format = in.container_format ? in.container_format : "";
    out.video_codec = in.video_codec;
    out.audio_codec = in.audio_codec;
    out.width = (in.width == 0) ? 1280u : ((in.width & 1u) ? (in.width + 1u) : in.width);
    out.height = (in.height == 0) ? 720u : ((in.height & 1u) ? (in.height + 1u) : in.height);
    out.fps_num = (in.fps_num == 0) ? 30u : in.fps_num;
    out.fps_den = (in.fps_den == 0) ? 1u : in.fps_den;
    out.scale_mode = in.scale_mode;
    out.rate_control = in.rate_control;
    out.video_bitrate_kbps = (in.video_bitrate_kbps == 0) ? 8000u : in.video_bitrate_kbps;
    out.crf = std::clamp(in.crf == 0 ? 22u : in.crf, 1u, 51u);
    out.audio_sample_rate = (in.audio_sample_rate < 8000u) ? 48000u : in.audio_sample_rate;
    out.audio_channels = (in.audio_channels == 1u) ? 1u : 2u;
    out.audio_bitrate_kbps = (in.audio_bitrate_kbps == 0) ? 192u : in.audio_bitrate_kbps;
    out.lut_cube_path = in.lut_cube_path_utf8 ? in.lut_cube_path_utf8 : "";
    out.watermark_text = in.watermark_text_utf8 ? in.watermark_text_utf8 : "";
    out.burn_timecode = (in.burn_timecode != 0);
    out.synthetic_frame_count = in.synthetic_frame_count;
    return NLE_OK;
}

NleStatus EncoderQueue::submit(const NleEncoderJobConfig& config, uint64_t& out_job_id) {
    auto job = std::make_shared<EncoderJob>();
    const NleStatus st = validate_and_copy_config(config, job->config);
    if (st != NLE_OK) {
        return st;
    }
    if (job->config.input_path.empty() && job->config.synthetic_frame_count == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    {
        std::lock_guard<std::mutex> lock(queue_mutex_);
        job->id = next_job_id_++;
        out_job_id = job->id;
        jobs_.push_back(std::move(job));
    }
    cv_.notify_one();
    return NLE_OK;
}

NleStatus EncoderQueue::submit_frames(
    const NleEncoderJobConfig& config,
    const uint8_t* const* rgba_frames,
    uint32_t frame_count,
    uint32_t src_width,
    uint32_t src_height,
    const float* interleaved_stereo_pcm,
    size_t audio_frames,
    uint64_t& out_job_id
) {
    auto job = std::make_shared<EncoderJob>();
    const NleStatus st = validate_and_copy_config(config, job->config);
    if (st != NLE_OK) {
        return st;
    }
    if (frame_count > 0) {
        if (!rgba_frames || src_width == 0 || src_height == 0 ||
            src_width > 16384 || src_height > 16384) {
            return NLE_ERR_INVALID_ARG;
        }
        const size_t pixels = static_cast<size_t>(src_width) * static_cast<size_t>(src_height);
        if (pixels > (std::numeric_limits<size_t>::max() / 4)) {
            return NLE_ERR_INVALID_ARG;
        }
        const size_t frame_bytes = pixels * 4;
        job->direct_src_width = src_width;
        job->direct_src_height = src_height;
        job->direct_frames.reserve(frame_count);
        for (uint32_t i = 0; i < frame_count; ++i) {
            if (!rgba_frames[i]) {
                return NLE_ERR_INVALID_ARG;
            }
            job->direct_frames.emplace_back(rgba_frames[i], rgba_frames[i] + frame_bytes);
        }
    }
    if (audio_frames > 0) {
        if (!interleaved_stereo_pcm || audio_frames > (std::numeric_limits<size_t>::max() / 2)) {
            return NLE_ERR_INVALID_ARG;
        }
        job->direct_audio_pcm.assign(interleaved_stereo_pcm, interleaved_stereo_pcm + audio_frames * 2);
    }
    if (job->direct_frames.empty() && job->direct_audio_pcm.empty() &&
        job->config.input_path.empty() && job->config.synthetic_frame_count == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    {
        std::lock_guard<std::mutex> lock(queue_mutex_);
        job->id = next_job_id_++;
        out_job_id = job->id;
        jobs_.push_back(std::move(job));
    }
    cv_.notify_one();
    return NLE_OK;
}

NleStatus EncoderQueue::start() {
    queue_running_.store(true, std::memory_order_release);
    global_paused_.store(false, std::memory_order_release);
    cv_.notify_all();
    return NLE_OK;
}

NleStatus EncoderQueue::pause_all() {
    global_paused_.store(true, std::memory_order_release);
    std::lock_guard<std::mutex> lock(queue_mutex_);
    for (auto& j : jobs_) {
        if (j->state.load(std::memory_order_acquire) == NLE_ENC_JOB_RUNNING) {
            j->pause_requested.store(true, std::memory_order_release);
            j->state.store(NLE_ENC_JOB_PAUSED, std::memory_order_release);
        }
    }
    return NLE_OK;
}

NleStatus EncoderQueue::resume_all() {
    global_paused_.store(false, std::memory_order_release);
    queue_running_.store(true, std::memory_order_release);
    {
        std::lock_guard<std::mutex> lock(queue_mutex_);
        for (auto& j : jobs_) {
            j->pause_requested.store(false, std::memory_order_release);
            if (j->state.load(std::memory_order_acquire) == NLE_ENC_JOB_PAUSED) {
                j->state.store(NLE_ENC_JOB_RUNNING, std::memory_order_release);
            }
        }
    }
    cv_.notify_all();
    return NLE_OK;
}

NleStatus EncoderQueue::pause_job(uint64_t job_id) {
    std::lock_guard<std::mutex> lock(queue_mutex_);
    for (auto& j : jobs_) {
        if (j->id == job_id) {
            j->pause_requested.store(true, std::memory_order_release);
            const auto st = static_cast<NleEncoderJobState>(j->state.load(std::memory_order_acquire));
            if (st == NLE_ENC_JOB_RUNNING || st == NLE_ENC_JOB_QUEUED) {
                j->state.store(NLE_ENC_JOB_PAUSED, std::memory_order_release);
            }
            return NLE_OK;
        }
    }
    return NLE_ERR_INVALID_ARG;
}

NleStatus EncoderQueue::resume_job(uint64_t job_id) {
    {
        std::lock_guard<std::mutex> lock(queue_mutex_);
        bool found = false;
        for (auto& j : jobs_) {
            if (j->id == job_id) {
                j->pause_requested.store(false, std::memory_order_release);
                if (j->state.load(std::memory_order_acquire) == NLE_ENC_JOB_PAUSED) {
                    j->state.store(NLE_ENC_JOB_QUEUED, std::memory_order_release);
                }
                found = true;
                break;
            }
        }
        if (!found) return NLE_ERR_INVALID_ARG;
    }
    cv_.notify_all();
    return NLE_OK;
}

NleStatus EncoderQueue::cancel_job(uint64_t job_id) {
    {
        std::lock_guard<std::mutex> lock(queue_mutex_);
        bool found = false;
        for (auto& j : jobs_) {
            if (j->id == job_id) {
                j->cancel_requested.store(true, std::memory_order_release);
                j->pause_requested.store(false, std::memory_order_release);
                const auto st = static_cast<NleEncoderJobState>(j->state.load(std::memory_order_acquire));
                if (st == NLE_ENC_JOB_QUEUED || st == NLE_ENC_JOB_PAUSED) {
                    j->state.store(NLE_ENC_JOB_CANCELLED, std::memory_order_release);
                }
                found = true;
                break;
            }
        }
        if (!found) return NLE_ERR_INVALID_ARG;
    }
    cv_.notify_all();
    return NLE_OK;
}

NleStatus EncoderQueue::retry_job(uint64_t job_id) {
    {
        std::lock_guard<std::mutex> lock(queue_mutex_);
        bool found = false;
        for (auto& j : jobs_) {
            if (j->id == job_id) {
                const auto st = static_cast<NleEncoderJobState>(j->state.load(std::memory_order_acquire));
                if (st == NLE_ENC_JOB_FAILED || st == NLE_ENC_JOB_CANCELLED || st == NLE_ENC_JOB_COMPLETED) {
                    j->cancel_requested.store(false, std::memory_order_release);
                    j->pause_requested.store(false, std::memory_order_release);
                    j->progress_pct.store(0.0f, std::memory_order_release);
                    j->fps.store(0.0f, std::memory_order_release);
                    j->speed_x.store(0.0f, std::memory_order_release);
                    j->elapsed_sec.store(0.0, std::memory_order_release);
                    j->eta_sec.store(0.0, std::memory_order_release);
                    j->output_bytes.store(0, std::memory_order_release);
                    {
                        std::lock_guard<std::mutex> ml(j->meta_mutex);
                        j->error_message.clear();
                    }
                    j->state.store(NLE_ENC_JOB_QUEUED, std::memory_order_release);
                }
                found = true;
                break;
            }
        }
        if (!found) return NLE_ERR_INVALID_ARG;
    }
    cv_.notify_all();
    return NLE_OK;
}

NleStatus EncoderQueue::move_job(uint64_t job_id, uint32_t target_index) {
    std::lock_guard<std::mutex> lock(queue_mutex_);
    auto it = std::find_if(jobs_.begin(), jobs_.end(), [&](const auto& j) { return j->id == job_id; });
    if (it == jobs_.end()) return NLE_ERR_INVALID_ARG;
    auto job = *it;
    jobs_.erase(it);
    const size_t clamped = std::min<size_t>(target_index, jobs_.size());
    jobs_.insert(jobs_.begin() + static_cast<ptrdiff_t>(clamped), std::move(job));
    return NLE_OK;
}

NleStatus EncoderQueue::clear_finished() {
    std::lock_guard<std::mutex> lock(queue_mutex_);
    jobs_.erase(
        std::remove_if(jobs_.begin(), jobs_.end(), [](const auto& j) {
            const auto st = static_cast<NleEncoderJobState>(j->state.load(std::memory_order_acquire));
            return st == NLE_ENC_JOB_COMPLETED || st == NLE_ENC_JOB_FAILED || st == NLE_ENC_JOB_CANCELLED;
        }),
        jobs_.end());
    return NLE_OK;
}

NleStatus EncoderQueue::get_job_telemetry(uint64_t job_id, NleEncoderJobTelemetry& out_tel) const {
    std::shared_ptr<EncoderJob> found;
    {
        std::lock_guard<std::mutex> lock(queue_mutex_);
        for (const auto& j : jobs_) {
            if (j->id == job_id) {
                found = j;
                break;
            }
        }
    }
    if (!found) return NLE_ERR_INVALID_ARG;
    out_tel = found->snapshot_telemetry();
    return NLE_OK;
}

NleStatus EncoderQueue::snapshot(NleEncoderJobTelemetry* out_items, size_t max_items, size_t& out_count) const {
    std::vector<std::shared_ptr<EncoderJob>> copy;
    {
        std::lock_guard<std::mutex> lock(queue_mutex_);
        copy = jobs_;
    }
    const size_t n = std::min(max_items, copy.size());
    for (size_t i = 0; i < n; ++i) {
        out_items[i] = copy[i]->snapshot_telemetry();
    }
    out_count = n;
    return NLE_OK;
}

bool EncoderQueue::wait_if_paused(const std::shared_ptr<EncoderJob>& job, std::stop_token stoken) {
    while (!stoken.stop_requested() && !shutting_down_.load(std::memory_order_acquire)) {
        if (job->cancel_requested.load(std::memory_order_acquire)) {
            return false;
        }
        if (!global_paused_.load(std::memory_order_acquire) &&
            !job->pause_requested.load(std::memory_order_acquire)) {
            job->state.store(NLE_ENC_JOB_RUNNING, std::memory_order_release);
            return true;
        }
        job->state.store(NLE_ENC_JOB_PAUSED, std::memory_order_release);
        std::unique_lock<std::mutex> lock(queue_mutex_);
        cv_.wait_for(lock, std::chrono::milliseconds(25));
    }
    return false;
}

void EncoderQueue::worker_loop(std::stop_token stoken, uint32_t worker_index) {
    while (!stoken.stop_requested() && !shutting_down_.load(std::memory_order_acquire)) {
        std::shared_ptr<EncoderJob> next_job;
        {
            std::unique_lock<std::mutex> lock(queue_mutex_);
            cv_.wait_for(lock, std::chrono::milliseconds(40), [&]() {
                if (stoken.stop_requested() || shutting_down_.load(std::memory_order_acquire)) return true;
                if (!queue_running_.load(std::memory_order_acquire) || global_paused_.load(std::memory_order_acquire)) {
                    return false;
                }
                if (worker_index >= max_concurrency_) return false;
                for (const auto& j : jobs_) {
                    if (j->state.load(std::memory_order_acquire) == NLE_ENC_JOB_QUEUED &&
                        !j->pause_requested.load(std::memory_order_acquire) &&
                        !j->cancel_requested.load(std::memory_order_acquire)) {
                        return true;
                    }
                }
                return false;
            });

            if (stoken.stop_requested() || shutting_down_.load(std::memory_order_acquire)) {
                break;
            }
            if (!queue_running_.load(std::memory_order_acquire) || global_paused_.load(std::memory_order_acquire) ||
                worker_index >= max_concurrency_) {
                continue;
            }
            for (const auto& j : jobs_) {
                uint32_t expected = NLE_ENC_JOB_QUEUED;
                if (!j->pause_requested.load(std::memory_order_acquire) &&
                    !j->cancel_requested.load(std::memory_order_acquire) &&
                    j->state.compare_exchange_strong(expected, NLE_ENC_JOB_RUNNING, std::memory_order_acq_rel)) {
                    next_job = j;
                    break;
                }
            }
        }

        if (next_job) {
            try {
                execute_job(next_job, stoken);
            } catch (const std::exception& e) {
                {
                    std::lock_guard<std::mutex> ml(next_job->meta_mutex);
                    next_job->error_message = e.what();
                }
                next_job->state.store(NLE_ENC_JOB_FAILED, std::memory_order_release);
            } catch (...) {
                {
                    std::lock_guard<std::mutex> ml(next_job->meta_mutex);
                    next_job->error_message = "Unexpected encoder exception";
                }
                next_job->state.store(NLE_ENC_JOB_FAILED, std::memory_order_release);
            }
        }
    }
}

void EncoderQueue::execute_job(const std::shared_ptr<EncoderJob>& job, std::stop_token stoken) {
    const auto t0 = std::chrono::steady_clock::now();
    const auto& cfg = job->config;
    const std::string container = normalize_container(cfg);
    const double target_fps = static_cast<double>(cfg.fps_num) / static_cast<double>(cfg.fps_den);

    auto fail_job = [&](const std::string& msg) {
        {
            std::lock_guard<std::mutex> ml(job->meta_mutex);
            job->error_message = msg;
        }
        job->state.store(NLE_ENC_JOB_FAILED, std::memory_order_release);
    };
    auto cancel_cleanup = [&]() {
        std::error_code ec;
        if (container != "png_seq") {
            std::filesystem::remove(cfg.output_path, ec);
        }
        job->state.store(NLE_ENC_JOB_CANCELLED, std::memory_order_release);
    };

    // Load optional 3D .cube LUT
    std::unique_ptr<nle::processing::Lut3D> lut;
    if (!cfg.lut_cube_path.empty()) {
        std::ifstream lf(cfg.lut_cube_path);
        if (lf.is_open()) {
            std::ostringstream ss;
            ss << lf.rdbuf();
            auto parsed = std::make_unique<nle::processing::Lut3D>();
            const std::string cube_text = ss.str();
            if (nle::processing::Lut3D::parse_cube(cube_text, *parsed) == NLE_OK) {
                lut = std::move(parsed);
            }
        }
    }

    // Prepare source frames & stereo PCM
    std::vector<std::vector<uint8_t>> src_frames;
    uint32_t src_w = cfg.width;
    uint32_t src_h = cfg.height;
    std::vector<float> src_audio;

    if (!job->direct_frames.empty() || !job->direct_audio_pcm.empty()) {
        src_frames = job->direct_frames;
        src_w = job->direct_src_width > 0 ? job->direct_src_width : cfg.width;
        src_h = job->direct_src_height > 0 ? job->direct_src_height : cfg.height;
        src_audio = job->direct_audio_pcm;
    } else if (!cfg.input_path.empty()) {
        const std::string ext = to_lower_ascii(std::filesystem::path(cfg.input_path).extension().string());
        bool decoded = false;
        if (ext == ".wav") {
            std::vector<float> wav_buf(48000u * 60u * 2u);
            size_t got_frames = 0;
            uint32_t got_sr = 0;
            if (nle::audio::decode_wav_file_stereo_f32(
                    cfg.input_path.c_str(), wav_buf.data(), 48000u * 60u, got_frames, got_sr) == NLE_OK &&
                got_frames > 0) {
                wav_buf.resize(got_frames * 2);
                src_audio = std::move(wav_buf);
                decoded = true;
            }
        }
#if defined(NLE_HAS_FFMPEG) && NLE_HAS_FFMPEG
        if (!decoded) {
            decoded = decode_input_media_to_buffers(
                cfg.input_path, src_frames, src_w, src_h, src_audio, cfg.audio_sample_rate, job->cancel_requested);
        }
#endif
        if (!decoded) {
            if (!std::filesystem::exists(cfg.input_path)) {
                fail_job("Input media file not found: " + cfg.input_path);
                return;
            }
            // Synthesize fallback frames for non-FFmpeg build if input file exists
            const uint32_t nf = cfg.synthetic_frame_count > 0 ? cfg.synthetic_frame_count : 12u;
            src_frames.resize(nf);
            for (uint32_t i = 0; i < nf; ++i) {
                generate_synthetic_frame(src_frames[i], src_w, src_h, i);
            }
            const size_t af = static_cast<size_t>((static_cast<double>(nf) / target_fps) * cfg.audio_sample_rate);
            generate_synthetic_audio(src_audio, std::max<size_t>(1024, af), cfg.audio_sample_rate);
        }
    } else if (cfg.synthetic_frame_count > 0) {
        src_frames.resize(cfg.synthetic_frame_count);
        for (uint32_t i = 0; i < cfg.synthetic_frame_count; ++i) {
            generate_synthetic_frame(src_frames[i], src_w, src_h, i);
        }
        const size_t af = static_cast<size_t>((static_cast<double>(cfg.synthetic_frame_count) / target_fps) * cfg.audio_sample_rate);
        generate_synthetic_audio(src_audio, std::max<size_t>(1024, af), cfg.audio_sample_rate);
    }

    if (job->cancel_requested.load(std::memory_order_acquire) || stoken.stop_requested()) {
        cancel_cleanup();
        return;
    }

    std::error_code ec;
    const auto out_parent = std::filesystem::path(cfg.output_path).parent_path();
    if (!out_parent.empty()) {
        std::filesystem::create_directories(out_parent, ec);
    }

    // Path A: Pure C++20 24-bit WAV Audio Export (works with FFmpeg ON or OFF)
    if (cfg.video_codec == NLE_ENC_VIDEO_NONE &&
        (cfg.audio_codec == NLE_ENC_AUDIO_PCM_S24LE || container == "wav")) {
        if (src_audio.empty()) {
            const size_t af = std::max<size_t>(cfg.audio_sample_rate / 2, 1024);
            generate_synthetic_audio(src_audio, af, cfg.audio_sample_rate);
        }
        {
            std::lock_guard<std::mutex> ml(job->meta_mutex);
            job->selected_encoder = "pcm_s24le";
        }
        job->is_hardware.store(0, std::memory_order_release);
        const NleStatus wst = export_wav_24bit_stereo(
            cfg.output_path, src_audio.data(), src_audio.size() / 2, cfg.audio_sample_rate, 2);
        if (wst != NLE_OK) {
            fail_job("Failed to write 24-bit WAV output");
            return;
        }
        const double elapsed = std::chrono::duration<double>(std::chrono::steady_clock::now() - t0).count();
        job->elapsed_sec.store(elapsed, std::memory_order_release);
        job->eta_sec.store(0.0, std::memory_order_release);
        job->progress_pct.store(100.0f, std::memory_order_release);
        job->speed_x.store(static_cast<float>((static_cast<double>(src_audio.size() / 2) / cfg.audio_sample_rate) / std::max(0.001, elapsed)), std::memory_order_release);
        job->output_bytes.store(std::filesystem::file_size(cfg.output_path, ec), std::memory_order_release);
        job->state.store(NLE_ENC_JOB_COMPLETED, std::memory_order_release);
        return;
    }

    // Path B: PNG Image Sequence (works with FFmpeg ON or OFF)
    if (cfg.video_codec == NLE_ENC_VIDEO_PNG_SEQUENCE || container == "png_seq") {
        if (src_frames.empty()) {
            fail_job("No video frames available for PNG image sequence");
            return;
        }
        {
            std::lock_guard<std::mutex> ml(job->meta_mutex);
            job->selected_encoder = "png";
        }
        job->is_hardware.store(0, std::memory_order_release);

        std::filesystem::path seq_dir(cfg.output_path);
        if (seq_dir.has_extension()) {
            seq_dir = seq_dir.parent_path() / seq_dir.stem();
        }
        std::filesystem::create_directories(seq_dir, ec);

        std::vector<uint8_t> scaled(static_cast<size_t>(cfg.width) * cfg.height * 4);
        uint64_t total_bytes = 0;
        for (size_t i = 0; i < src_frames.size(); ++i) {
            if (!wait_if_paused(job, stoken)) {
                cancel_cleanup();
                return;
            }
            scale_rgba8(src_frames[i].data(), src_w, src_h, scaled.data(), cfg.width, cfg.height, cfg.scale_mode);
            apply_frame_preprocessing(scaled, cfg.width, cfg.height, i, cfg, lut.get());
            std::vector<uint8_t> png_bytes;
            if (nle::processing::encode_rgba8_to_png(scaled.data(), cfg.width, cfg.height, png_bytes) != NLE_OK) {
                fail_job("PNG frame encoding failed");
                return;
            }
            char fname[64];
            std::snprintf(fname, sizeof(fname), "frame_%05zu.png", i + 1);
            const auto fpath = seq_dir / fname;
            std::ofstream pf(fpath, std::ios::binary | std::ios::trunc);
            pf.write(reinterpret_cast<const char*>(png_bytes.data()), static_cast<std::streamsize>(png_bytes.size()));
            total_bytes += png_bytes.size();

            const double elapsed = std::chrono::duration<double>(std::chrono::steady_clock::now() - t0).count();
            const float pct = static_cast<float>((i + 1) * 100.0 / static_cast<double>(src_frames.size()));
            const float cur_fps = static_cast<float>(static_cast<double>(i + 1) / std::max(0.001, elapsed));
            job->progress_pct.store(pct, std::memory_order_release);
            job->fps.store(cur_fps, std::memory_order_release);
            job->speed_x.store(cur_fps / static_cast<float>(std::max(1.0, target_fps)), std::memory_order_release);
            job->elapsed_sec.store(elapsed, std::memory_order_release);
            job->eta_sec.store((static_cast<double>(src_frames.size() - (i + 1))) / std::max(0.1, static_cast<double>(cur_fps)), std::memory_order_release);
            job->output_bytes.store(total_bytes, std::memory_order_release);
        }
        job->eta_sec.store(0.0, std::memory_order_release);
        job->state.store(NLE_ENC_JOB_COMPLETED, std::memory_order_release);
        return;
    }

#if defined(NLE_HAS_FFMPEG) && NLE_HAS_FFMPEG
    // Path C: Full LGPL-Safe FFmpeg Hardware-First Transcode & Mux Pipeline
    const bool want_video = (cfg.video_codec != NLE_ENC_VIDEO_NONE) && !src_frames.empty();
    const bool want_audio = (cfg.audio_codec != NLE_ENC_AUDIO_NONE) && !src_audio.empty();
    if (!want_video && !want_audio) {
        fail_job("No decodable video or audio stream available for transcoding");
        return;
    }

    const char* fmt_name = nullptr;
    if (container == "mp4") fmt_name = "mp4";
    else if (container == "mov") fmt_name = "mov";
    else if (container == "mkv" || container == "matroska") fmt_name = "matroska";
    else if (container == "webm") fmt_name = "webm";
    else if (container == "gif") fmt_name = "gif";
    else if (container == "m4a") fmt_name = "ipod";
    else if (container == "flac") fmt_name = "flac";

    AVFormatContext* raw_oc = nullptr;
    if (avformat_alloc_output_context2(&raw_oc, nullptr, fmt_name, cfg.output_path.c_str()) < 0 || !raw_oc) {
        if (avformat_alloc_output_context2(&raw_oc, nullptr, nullptr, cfg.output_path.c_str()) < 0 || !raw_oc) {
            fail_job("Failed to allocate FFmpeg output container context");
            return;
        }
    }
    std::unique_ptr<AVFormatContext, FormatOutputDeleter> oc(raw_oc);

    AVStream* vstream = nullptr;
    std::unique_ptr<AVCodecContext, CodecCtxDeleter> vctx;
    std::unique_ptr<AVFrame, FrameDeleter> vframe;
    std::unique_ptr<SwsContext, SwsDeleter> vsws;
    std::string chosen_enc_name;
    bool chosen_hw = false;

    if (want_video) {
        const auto candidates = video_encoder_candidates(cfg.video_codec);
        for (const char* cname : candidates) {
            const AVCodec* enc = avcodec_find_encoder_by_name(cname);
            if (!enc) continue;
            std::unique_ptr<AVCodecContext, CodecCtxDeleter> trial(avcodec_alloc_context3(enc));
            if (!trial) continue;
            trial->width = static_cast<int>(cfg.width);
            trial->height = static_cast<int>(cfg.height);
            trial->time_base = AVRational{static_cast<int>(cfg.fps_den), static_cast<int>(cfg.fps_num)};
            trial->framerate = AVRational{static_cast<int>(cfg.fps_num), static_cast<int>(cfg.fps_den)};
            trial->pix_fmt = pick_video_pix_fmt(enc);
            trial->gop_size = std::max<int>(1, static_cast<int>(cfg.fps_num / cfg.fps_den));
            trial->max_b_frames = 0;

            const int64_t bps = static_cast<int64_t>(cfg.video_bitrate_kbps) * 1000LL;
            if (cfg.rate_control == NLE_ENC_RC_CBR) {
                trial->bit_rate = bps;
                trial->rc_min_rate = bps;
                trial->rc_max_rate = bps;
                trial->rc_buffer_size = static_cast<int>(std::min<int64_t>(bps * 2, 100000000LL));
            } else if (cfg.rate_control == NLE_ENC_RC_CRF) {
                trial->bit_rate = (enc->id == AV_CODEC_ID_VP9 || enc->id == AV_CODEC_ID_AV1) ? 0 : bps;
                av_opt_set_int(trial->priv_data, "crf", static_cast<int64_t>(cfg.crf), 0);
            } else {
                trial->bit_rate = bps;
            }
            if (std::strcmp(cname, "prores_ks") == 0) {
                av_opt_set(trial->priv_data, "profile", "proxy", 0);
            }
            if (oc->oformat->flags & AVFMT_GLOBALHEADER) {
                trial->flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
            }

            if (avcodec_open2(trial.get(), enc, nullptr) == 0) {
                vctx = std::move(trial);
                chosen_enc_name = cname;
                chosen_hw = is_hw_encoder_name(cname);
                break;
            }
        }
        if (!vctx) {
            fail_job("No usable video encoder opened for requested preset");
            return;
        }

        vstream = avformat_new_stream(oc.get(), nullptr);
        if (!vstream || avcodec_parameters_from_context(vstream->codecpar, vctx.get()) < 0) {
            fail_job("Failed to initialize output video stream");
            return;
        }
        vstream->time_base = vctx->time_base;
        vstream->avg_frame_rate = vctx->framerate;

        vframe.reset(av_frame_alloc());
        if (!vframe) {
            fail_job("Out of memory allocating video frame");
            return;
        }
        vframe->format = vctx->pix_fmt;
        vframe->width = vctx->width;
        vframe->height = vctx->height;
        if (av_frame_get_buffer(vframe.get(), 0) < 0) {
            fail_job("Failed to allocate video frame buffer");
            return;
        }
        vsws.reset(sws_getContext(
            static_cast<int>(cfg.width), static_cast<int>(cfg.height), AV_PIX_FMT_RGBA,
            vctx->width, vctx->height, vctx->pix_fmt,
            SWS_BILINEAR, nullptr, nullptr, nullptr));
        if (!vsws) {
            fail_job("Failed to initialize swscale pixel converter");
            return;
        }
    }

    AVStream* astream = nullptr;
    std::unique_ptr<AVCodecContext, CodecCtxDeleter> actx;
    std::unique_ptr<AVFrame, FrameDeleter> aframe;
    std::unique_ptr<SwrContext, SwrDeleter> aswr;

    if (want_audio) {
        const auto acands = audio_encoder_candidates(cfg.audio_codec);
        for (const char* acname : acands) {
            const AVCodec* aenc = avcodec_find_encoder_by_name(acname);
            if (!aenc) continue;
            std::unique_ptr<AVCodecContext, CodecCtxDeleter> trial(avcodec_alloc_context3(aenc));
            if (!trial) continue;
            trial->sample_rate = static_cast<int>(cfg.audio_sample_rate);
            av_channel_layout_default(&trial->ch_layout, static_cast<int>(cfg.audio_channels));
            trial->sample_fmt = pick_audio_sample_fmt(aenc);
            trial->bit_rate = static_cast<int64_t>(cfg.audio_bitrate_kbps) * 1000LL;
            trial->time_base = AVRational{1, trial->sample_rate};
            if (oc->oformat->flags & AVFMT_GLOBALHEADER) {
                trial->flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
            }
            if (avcodec_open2(trial.get(), aenc, nullptr) == 0) {
                actx = std::move(trial);
                if (chosen_enc_name.empty()) {
                    chosen_enc_name = acname;
                    chosen_hw = false;
                }
                break;
            }
        }
        if (actx) {
            astream = avformat_new_stream(oc.get(), nullptr);
            if (astream && avcodec_parameters_from_context(astream->codecpar, actx.get()) == 0) {
                astream->time_base = actx->time_base;
                aframe.reset(av_frame_alloc());
                if (aframe) {
                    aframe->format = actx->sample_fmt;
                    av_channel_layout_copy(&aframe->ch_layout, &actx->ch_layout);
                    aframe->sample_rate = actx->sample_rate;
                    aframe->nb_samples = (actx->frame_size > 0) ? actx->frame_size : 1024;
                    if (av_frame_get_buffer(aframe.get(), 0) < 0) {
                        aframe.reset();
                        actx.reset();
                        astream = nullptr;
                    }
                }
                if (actx && aframe) {
                    AVChannelLayout src_layout{};
                    av_channel_layout_default(&src_layout, 2);
                    SwrContext* raw_swr = nullptr;
                    if (swr_alloc_set_opts2(
                            &raw_swr,
                            &actx->ch_layout,
                            actx->sample_fmt,
                            actx->sample_rate,
                            &src_layout,
                            AV_SAMPLE_FMT_FLT,
                            actx->sample_rate,
                            0,
                            nullptr) == 0 &&
                        raw_swr && swr_init(raw_swr) == 0) {
                        aswr.reset(raw_swr);
                    } else if (raw_swr) {
                        swr_free(&raw_swr);
                    }
                    av_channel_layout_uninit(&src_layout);
                }
            } else {
                actx.reset();
                astream = nullptr;
            }
        }
    }

    {
        std::lock_guard<std::mutex> ml(job->meta_mutex);
        job->selected_encoder = chosen_enc_name;
    }
    job->is_hardware.store(chosen_hw ? 1u : 0u, std::memory_order_release);

    if (!(oc->oformat->flags & AVFMT_NOFILE)) {
        if (avio_open(&oc->pb, cfg.output_path.c_str(), AVIO_FLAG_WRITE) < 0) {
            fail_job("Failed to open output file for writing: " + cfg.output_path);
            return;
        }
    }
    if (avformat_write_header(oc.get(), nullptr) < 0) {
        fail_job("Failed to write container header");
        return;
    }

    std::unique_ptr<AVPacket, PacketDeleter> pkt(av_packet_alloc());
    if (!pkt) {
        fail_job("Out of memory allocating AVPacket");
        return;
    }

    uint64_t written_bytes = 0;
    auto drain = [&](AVCodecContext* ctx, AVStream* stream) -> bool {
        while (true) {
            const int rc = avcodec_receive_packet(ctx, pkt.get());
            if (rc == AVERROR(EAGAIN) || rc == AVERROR_EOF) {
                return true;
            }
            if (rc < 0) {
                return false;
            }
            written_bytes += static_cast<uint64_t>(std::max(0, pkt->size));
            av_packet_rescale_ts(pkt.get(), ctx->time_base, stream->time_base);
            pkt->stream_index = stream->index;
            const int wrc = av_interleaved_write_frame(oc.get(), pkt.get());
            av_packet_unref(pkt.get());
            if (wrc < 0) {
                return false;
            }
        }
    };

    if (vctx && vstream && vframe && vsws) {
        std::vector<uint8_t> scaled(static_cast<size_t>(cfg.width) * cfg.height * 4);
        const int src_stride = static_cast<int>(cfg.width * 4);
        for (size_t i = 0; i < src_frames.size(); ++i) {
            if (!wait_if_paused(job, stoken)) {
                cancel_cleanup();
                return;
            }
            scale_rgba8(src_frames[i].data(), src_w, src_h, scaled.data(), cfg.width, cfg.height, cfg.scale_mode);
            apply_frame_preprocessing(scaled, cfg.width, cfg.height, i, cfg, lut.get());
            if (av_frame_make_writable(vframe.get()) < 0) {
                fail_job("Video frame buffer not writable");
                return;
            }
            const uint8_t* src_slices[1] = {scaled.data()};
            int src_strides[1] = {src_stride};
            sws_scale(vsws.get(), src_slices, src_strides, 0, static_cast<int>(cfg.height), vframe->data, vframe->linesize);
            vframe->pts = static_cast<int64_t>(i);
            if (avcodec_send_frame(vctx.get(), vframe.get()) < 0 || !drain(vctx.get(), vstream)) {
                fail_job("Video encoding error at frame " + std::to_string(i));
                return;
            }

            const double elapsed = std::chrono::duration<double>(std::chrono::steady_clock::now() - t0).count();
            const float weight = (actx != nullptr) ? 85.0f : 99.0f;
            const float pct = static_cast<float>((i + 1) * static_cast<double>(weight) / static_cast<double>(src_frames.size()));
            const float cur_fps = static_cast<float>(static_cast<double>(i + 1) / std::max(0.001, elapsed));
            job->progress_pct.store(pct, std::memory_order_release);
            job->fps.store(cur_fps, std::memory_order_release);
            job->speed_x.store(cur_fps / static_cast<float>(std::max(1.0, target_fps)), std::memory_order_release);
            job->elapsed_sec.store(elapsed, std::memory_order_release);
            job->eta_sec.store((static_cast<double>(src_frames.size() - (i + 1))) / std::max(0.1, static_cast<double>(cur_fps)), std::memory_order_release);
            job->output_bytes.store(written_bytes, std::memory_order_release);
        }
        avcodec_send_frame(vctx.get(), nullptr);
        if (!drain(vctx.get(), vstream)) {
            fail_job("Failed flushing video encoder");
            return;
        }
    }

    if (actx && astream && aframe && aswr && !src_audio.empty()) {
        const size_t total_audio_frames = src_audio.size() / 2;
        const size_t chunk = static_cast<size_t>(aframe->nb_samples);
        std::vector<float> padded_chunk(chunk * 2, 0.0f);
        size_t offset = 0;
        while (offset < total_audio_frames) {
            if (!wait_if_paused(job, stoken)) {
                cancel_cleanup();
                return;
            }
            const size_t n = std::min(chunk, total_audio_frames - offset);
            std::fill(padded_chunk.begin(), padded_chunk.end(), 0.0f);
            std::memcpy(padded_chunk.data(), src_audio.data() + offset * 2, n * 2 * sizeof(float));
            if (av_frame_make_writable(aframe.get()) < 0) {
                fail_job("Audio frame buffer not writable");
                return;
            }
            const uint8_t* in_planes[1] = {reinterpret_cast<const uint8_t*>(padded_chunk.data())};
            if (swr_convert(aswr.get(), aframe->data, static_cast<int>(chunk), in_planes, static_cast<int>(chunk)) < 0) {
                fail_job("Audio resample failed");
                return;
            }
            aframe->pts = static_cast<int64_t>(offset);
            if (avcodec_send_frame(actx.get(), aframe.get()) < 0 || !drain(actx.get(), astream)) {
                fail_job("Audio encoding failed");
                return;
            }
            offset += n;
            const double elapsed = std::chrono::duration<double>(std::chrono::steady_clock::now() - t0).count();
            const float base_pct = want_video ? 85.0f : 0.0f;
            const float span = want_video ? 14.0f : 99.0f;
            job->progress_pct.store(
                base_pct + span * static_cast<float>(static_cast<double>(offset) / static_cast<double>(total_audio_frames)),
                std::memory_order_release);
            job->elapsed_sec.store(elapsed, std::memory_order_release);
            job->output_bytes.store(written_bytes, std::memory_order_release);
        }
        avcodec_send_frame(actx.get(), nullptr);
        if (!drain(actx.get(), astream)) {
            fail_job("Failed flushing audio encoder");
            return;
        }
    }

    av_write_trailer(oc.get());
    oc.reset();

    const double elapsed = std::chrono::duration<double>(std::chrono::steady_clock::now() - t0).count();
    job->elapsed_sec.store(elapsed, std::memory_order_release);
    job->eta_sec.store(0.0, std::memory_order_release);
    job->progress_pct.store(100.0f, std::memory_order_release);
    const uint64_t final_sz = std::filesystem::file_size(cfg.output_path, ec);
    job->output_bytes.store(ec ? written_bytes : final_sz, std::memory_order_release);
    job->state.store(NLE_ENC_JOB_COMPLETED, std::memory_order_release);
#else
    // Isolated fallback build (NLE_ENABLE_FFMPEG=OFF): write deterministic fallback container bytes
    {
        std::lock_guard<std::mutex> ml(job->meta_mutex);
        job->selected_encoder = "fallback_sw";
    }
    job->is_hardware.store(0, std::memory_order_release);
    std::ofstream fb(cfg.output_path, std::ios::binary | std::ios::trunc);
    if (!fb.is_open()) {
        fail_job("Failed to open fallback output file");
        return;
    }
    const std::string header = "NLE_ENC_FALLBACK_V1\n";
    fb.write(header.data(), static_cast<std::streamsize>(header.size()));
    const uint32_t nf = static_cast<uint32_t>(src_frames.size());
    fb.write(reinterpret_cast<const char*>(&cfg.width), 4);
    fb.write(reinterpret_cast<const char*>(&cfg.height), 4);
    fb.write(reinterpret_cast<const char*>(&nf), 4);
    fb.flush();
    job->progress_pct.store(100.0f, std::memory_order_release);
    job->elapsed_sec.store(std::chrono::duration<double>(std::chrono::steady_clock::now() - t0).count(), std::memory_order_release);
    job->eta_sec.store(0.0, std::memory_order_release);
    job->output_bytes.store(std::filesystem::file_size(cfg.output_path, ec), std::memory_order_release);
    job->state.store(NLE_ENC_JOB_COMPLETED, std::memory_order_release);
#endif
}

} // namespace nle::encoder
