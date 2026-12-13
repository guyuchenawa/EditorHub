#include "media/media_engine.hpp"

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <thread>

#ifdef NLE_HAS_FFMPEG
extern "C" {
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/hwcontext.h>
#include <libavutil/imgutils.h>
#include <libswscale/swscale.h>
}
#else
#include "media/native_mf_decoder.hpp"
#endif

namespace nle::media {

namespace {

template <size_t N>
void copy_cstr(char (&dst)[N], const char* src) noexcept {
    std::snprintf(dst, N, "%s", src ? src : "");
}

#ifdef NLE_HAS_FFMPEG
constexpr size_t kMaxDecoderSessions = 8;
struct AVFormatDeleter {
    void operator()(AVFormatContext* ctx) const noexcept {
        if (ctx) {
            avformat_close_input(&ctx);
        }
    }
};

struct AVCodecCtxDeleter {
    void operator()(AVCodecContext* ctx) const noexcept {
        if (ctx) {
            avcodec_free_context(&ctx);
        }
    }
};

struct AVFrameDeleter {
    void operator()(AVFrame* frame) const noexcept {
        if (frame) {
            av_frame_free(&frame);
        }
    }
};

struct AVPacketDeleter {
    void operator()(AVPacket* pkt) const noexcept {
        if (pkt) {
            av_packet_free(&pkt);
        }
    }
};

struct SwsCtxDeleter {
    void operator()(SwsContext* ctx) const noexcept {
        if (ctx) {
            sws_freeContext(ctx);
        }
    }
};

struct AVBufferRefDeleter {
    void operator()(AVBufferRef* ref) const noexcept {
        if (ref) {
            av_buffer_unref(&ref);
        }
    }
};

AVHWDeviceType preferred_hw_device_type() noexcept {
#if defined(_WIN32)
    return AV_HWDEVICE_TYPE_D3D11VA;
#elif defined(__APPLE__)
    return AV_HWDEVICE_TYPE_VIDEOTOOLBOX;
#else
    return AV_HWDEVICE_TYPE_VAAPI;
#endif
}

const char* hw_device_backend_name(AVHWDeviceType type) noexcept {
    switch (type) {
        case AV_HWDEVICE_TYPE_D3D11VA: return "d3d11va";
        case AV_HWDEVICE_TYPE_VIDEOTOOLBOX: return "videotoolbox";
        case AV_HWDEVICE_TYPE_VAAPI: return "vaapi";
        default: return "hardware";
    }
}

bool decoder_supports_hw_type(const AVCodec* decoder, AVHWDeviceType hw_type) noexcept {
    if (!decoder || hw_type == AV_HWDEVICE_TYPE_NONE) {
        return false;
    }
    for (int i = 0;; ++i) {
        const AVCodecHWConfig* cfg = avcodec_get_hw_config(decoder, i);
        if (!cfg) {
            break;
        }
        if ((cfg->methods & AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX) != 0 &&
            cfg->device_type == hw_type) {
            return true;
        }
    }
    return false;
}

uint32_t detect_color_matrix(const AVFrame* src, uint32_t width, uint32_t height) noexcept {
    if (!src) {
        return 1;
    }
    switch (src->colorspace) {
        case AVCOL_SPC_BT470BG:
        case AVCOL_SPC_SMPTE170M:
        case AVCOL_SPC_SMPTE240M:
            return 0; // BT.601
        case AVCOL_SPC_BT2020_NCL:
        case AVCOL_SPC_BT2020_CL:
            return 2; // BT.2020
        case AVCOL_SPC_BT709:
            return 1; // BT.709
        default:
            return (width >= 1280 || height >= 720) ? 1u : 0u;
    }
}

uint32_t detect_color_range(const AVFrame* src) noexcept {
    if (!src) {
        return 1;
    }
    if (src->color_range == AVCOL_RANGE_JPEG ||
        src->format == AV_PIX_FMT_YUVJ420P ||
        src->format == AV_PIX_FMT_YUVJ422P ||
        src->format == AV_PIX_FMT_YUVJ444P) {
        return 0; // Full range
    }
    return 1; // Limited (TV/studio) range
}
#endif

} // namespace

struct DecoderSession {
    std::string path;
    NleDecodeBackendInfo backend_info{};
    bool active_hw = false;
    bool has_decoded_any = false;
    bool has_last_sw_frame = false;
    bool eof_reached = false;
    int64_t last_decoded_pts_ticks = -1;
    int64_t approx_frame_duration_ticks = kTicksPerSecond / 30;
    int64_t stream_start_ts = 0;
    bool has_stream_start_ts = false;
    int video_idx = -1;
#ifdef NLE_HAS_FFMPEG
    std::unique_ptr<AVFormatContext, AVFormatDeleter> fmt;
    std::unique_ptr<AVCodecContext, AVCodecCtxDeleter> codec_ctx;
    std::unique_ptr<AVPacket, AVPacketDeleter> pkt;
    std::unique_ptr<AVFrame, AVFrameDeleter> frame;
    std::unique_ptr<AVFrame, AVFrameDeleter> best_frame;
    std::unique_ptr<AVFrame, AVFrameDeleter> sw_frame;
    std::unique_ptr<AVFrame, AVFrameDeleter> last_frame;
    std::unique_ptr<SwsContext, SwsCtxDeleter> sws_rgba;
    int sws_rgba_w = 0;
    int sws_rgba_h = 0;
    int sws_rgba_fmt = AV_PIX_FMT_NONE;
    std::unique_ptr<SwsContext, SwsCtxDeleter> sws_nv12;
    int sws_nv12_w = 0;
    int sws_nv12_h = 0;
    int sws_nv12_fmt = AV_PIX_FMT_NONE;
#endif
};

namespace {

#ifdef NLE_HAS_FFMPEG
NleStatus open_decoder_session(
    const std::string& path,
    uint32_t decode_threads,
    bool use_hw,
    std::unique_ptr<DecoderSession>& out_session
) {
    AVFormatContext* raw_fmt = nullptr;
    if (avformat_open_input(&raw_fmt, path.c_str(), nullptr, nullptr) < 0 || !raw_fmt) {
        return NLE_ERR_IO;
    }
    auto session = std::make_unique<DecoderSession>();
    session->path = path;
    session->fmt.reset(raw_fmt);

    if (avformat_find_stream_info(session->fmt.get(), nullptr) < 0) {
        return NLE_ERR_DECODE;
    }

    const AVCodec* decoder = nullptr;
    const int video_idx = av_find_best_stream(
        session->fmt.get(), AVMEDIA_TYPE_VIDEO, -1, -1, &decoder, 0
    );
    if (video_idx < 0 || !decoder) {
        return NLE_ERR_DECODE;
    }
    session->video_idx = video_idx;

    AVStream* st = session->fmt->streams[video_idx];
    const AVHWDeviceType hw_type = preferred_hw_device_type();
    if (use_hw && !decoder_supports_hw_type(decoder, hw_type)) {
        return NLE_ERR_UNSUPPORTED;
    }

    session->codec_ctx.reset(avcodec_alloc_context3(decoder));
    if (!session->codec_ctx) {
        return NLE_ERR_OUT_OF_MEMORY;
    }
    if (avcodec_parameters_to_context(session->codec_ctx.get(), st->codecpar) < 0) {
        return NLE_ERR_DECODE;
    }

    // decode_threads == 0 lets FFmpeg automatically match optimal thread count.
    session->codec_ctx->thread_count = static_cast<int>(decode_threads);
    if (!use_hw) {
        session->codec_ctx->thread_type = FF_THREAD_FRAME | FF_THREAD_SLICE;
    }

    if (use_hw) {
        AVBufferRef* raw_hw_ctx = nullptr;
        if (av_hwdevice_ctx_create(&raw_hw_ctx, hw_type, nullptr, nullptr, 0) < 0 || !raw_hw_ctx) {
            return NLE_ERR_DECODE;
        }
        std::unique_ptr<AVBufferRef, AVBufferRefDeleter> hw_ctx(raw_hw_ctx);
        session->codec_ctx->hw_device_ctx = av_buffer_ref(hw_ctx.get());
        if (!session->codec_ctx->hw_device_ctx) {
            return NLE_ERR_OUT_OF_MEMORY;
        }
    }

    if (avcodec_open2(session->codec_ctx.get(), decoder, nullptr) < 0) {
        return NLE_ERR_DECODE;
    }

    session->pkt.reset(av_packet_alloc());
    session->frame.reset(av_frame_alloc());
    session->best_frame.reset(av_frame_alloc());
    session->sw_frame.reset(av_frame_alloc());
    session->last_frame.reset(av_frame_alloc());
    if (!session->pkt || !session->frame || !session->best_frame ||
        !session->sw_frame || !session->last_frame) {
        return NLE_ERR_OUT_OF_MEMORY;
    }

    const AVRational rate = av_guess_frame_rate(session->fmt.get(), st, nullptr);
    if (rate.num > 0 && rate.den > 0) {
        session->approx_frame_duration_ticks = std::max<int64_t>(
            1,
            (kTicksPerSecond * static_cast<int64_t>(rate.den)) / static_cast<int64_t>(rate.num)
        );
    }
    if (st->start_time != AV_NOPTS_VALUE) {
        session->stream_start_ts = st->start_time;
        session->has_stream_start_ts = true;
    }

    session->active_hw = use_hw;
    session->backend_info = NleDecodeBackendInfo{};
    session->backend_info.is_hardware = use_hw ? 1u : 0u;
    session->backend_info.decode_threads = decode_threads;
    copy_cstr(
        session->backend_info.backend_name,
        use_hw ? hw_device_backend_name(hw_type) : "software"
    );
    copy_cstr(session->backend_info.codec_name, decoder->name ? decoder->name : "");

    out_session = std::move(session);
    return NLE_OK;
}

int receive_next_raw_frame(DecoderSession& session, bool& out_hw_error) {
    AVCodecContext* codec_ctx = session.codec_ctx.get();
    AVFormatContext* fmt = session.fmt.get();
    AVPacket* pkt = session.pkt.get();
    AVFrame* frame = session.frame.get();

    // First drain any already-buffered decoded frames from multi-threaded/B-frame queue.
    int rx = avcodec_receive_frame(codec_ctx, frame);
    if (rx == 0) {
        return 1;
    }
    if (rx != AVERROR(EAGAIN) && rx != AVERROR_EOF) {
        if (session.active_hw) {
            out_hw_error = true;
        }
        return -1;
    }

    while (!session.eof_reached) {
        const int rr = av_read_frame(fmt, pkt);
        if (rr < 0) {
            session.eof_reached = true;
            avcodec_send_packet(codec_ctx, nullptr);
            break;
        }
        if (pkt->stream_index != session.video_idx) {
            av_packet_unref(pkt);
            continue;
        }

        int sr = avcodec_send_packet(codec_ctx, pkt);
        if (sr == AVERROR(EAGAIN)) {
            rx = avcodec_receive_frame(codec_ctx, frame);
            if (rx == 0) {
                av_packet_unref(pkt);
                return 1;
            }
            sr = avcodec_send_packet(codec_ctx, pkt);
        }
        av_packet_unref(pkt);
        if (sr < 0) {
            if (session.active_hw && !session.has_decoded_any) {
                out_hw_error = true;
                return -1;
            }
            continue;
        }

        rx = avcodec_receive_frame(codec_ctx, frame);
        if (rx == 0) {
            return 1;
        }
        if (rx != AVERROR(EAGAIN) && rx != AVERROR_EOF) {
            if (session.active_hw) {
                out_hw_error = true;
            }
            return -1;
        }
    }

    // Drain remaining frames after EOF
    rx = avcodec_receive_frame(codec_ctx, frame);
    if (rx == 0) {
        return 1;
    }
    return 0;
}

NleStatus decode_session_to_avframe(
    DecoderSession& session,
    int64_t pts_ticks,
    const AVFrame*& out_sw_frame,
    bool& out_hw_failed
) {
    out_sw_frame = nullptr;
    out_hw_failed = false;

    const int64_t half_step = std::max<int64_t>(1, session.approx_frame_duration_ticks / 2);
    if (session.has_last_sw_frame && session.has_decoded_any &&
        std::abs(pts_ticks - session.last_decoded_pts_ticks) <= half_step) {
        out_sw_frame = session.last_frame.get();
        return NLE_OK;
    }

    AVStream* st = session.fmt->streams[session.video_idx];
    const int64_t seq_window = std::max<int64_t>(
        2 * kTicksPerSecond,
        session.approx_frame_duration_ticks * 64
    );

    bool need_seek = false;
    if (!session.has_decoded_any) {
        need_seek = (pts_ticks > session.approx_frame_duration_ticks);
    } else if (pts_ticks < session.last_decoded_pts_ticks - half_step) {
        need_seek = true;
    } else if ((pts_ticks - session.last_decoded_pts_ticks) > seq_window) {
        need_seek = true;
    }

    if (need_seek && st->time_base.num > 0 && st->time_base.den > 0) {
        const int64_t rel_ts = av_rescale_q(
            pts_ticks,
            AVRational{1, static_cast<int>(kTicksPerSecond)},
            st->time_base
        );
        const int64_t target_ts = session.has_stream_start_ts
            ? (rel_ts + session.stream_start_ts)
            : rel_ts;
        av_seek_frame(session.fmt.get(), session.video_idx, target_ts, AVSEEK_FLAG_BACKWARD);
        avcodec_flush_buffers(session.codec_ctx.get());
        session.has_last_sw_frame = false;
        session.eof_reached = false;
    }

    av_frame_unref(session.best_frame.get());
    bool got_candidate = false;
    int64_t candidate_pts_ticks = pts_ticks;
    int64_t running_pts_ticks = session.has_decoded_any ? session.last_decoded_pts_ticks : 0;

    constexpr int kMaxAdvanceFrames = 512;
    for (int step = 0; step < kMaxAdvanceFrames; ++step) {
        const int rx = receive_next_raw_frame(session, out_hw_failed);
        if (rx < 0) {
            return NLE_ERR_DECODE;
        }
        if (rx == 0) {
            break; // EOF
        }

        int64_t frame_pts_ticks = running_pts_ticks + (session.has_decoded_any || got_candidate
            ? session.approx_frame_duration_ticks
            : 0);
        int64_t raw_ts = session.frame->best_effort_timestamp;
        if (raw_ts == AV_NOPTS_VALUE) {
            raw_ts = session.frame->pts;
        }
        if (raw_ts != AV_NOPTS_VALUE && st->time_base.num > 0 && st->time_base.den > 0) {
            if (!session.has_stream_start_ts && !session.has_decoded_any && !got_candidate &&
                pts_ticks == 0 && raw_ts > 0) {
                session.stream_start_ts = raw_ts;
                session.has_stream_start_ts = true;
            }
            const int64_t rel = session.has_stream_start_ts
                ? (raw_ts - session.stream_start_ts)
                : raw_ts;
            const int64_t scaled = av_rescale_q(
                rel,
                st->time_base,
                AVRational{1, static_cast<int>(kTicksPerSecond)}
            );
            frame_pts_ticks = std::max<int64_t>(0, scaled);
        }

        av_frame_unref(session.best_frame.get());
        av_frame_move_ref(session.best_frame.get(), session.frame.get());
        got_candidate = true;
        candidate_pts_ticks = frame_pts_ticks;
        running_pts_ticks = frame_pts_ticks;

        if (frame_pts_ticks >= pts_ticks - half_step) {
            break;
        }
    }

    if (!got_candidate) {
        if (session.has_last_sw_frame) {
            out_sw_frame = session.last_frame.get();
            return NLE_OK;
        }
        return NLE_ERR_DECODE;
    }

    AVFrame* src = session.best_frame.get();
    if (session.codec_ctx->hw_device_ctx && src->hw_frames_ctx) {
        av_frame_unref(session.sw_frame.get());
        if (av_hwframe_transfer_data(session.sw_frame.get(), src, 0) < 0) {
            out_hw_failed = true;
            return NLE_ERR_DECODE;
        }
        session.sw_frame->colorspace = src->colorspace;
        session.sw_frame->color_range = src->color_range;
        src = session.sw_frame.get();
    }

    if (src->width <= 0 || src->height <= 0 || src->format == AV_PIX_FMT_NONE) {
        if (session.active_hw) {
            out_hw_failed = true;
        }
        return NLE_ERR_DECODE;
    }

    av_frame_unref(session.last_frame.get());
    if (av_frame_ref(session.last_frame.get(), src) < 0) {
        return NLE_ERR_OUT_OF_MEMORY;
    }
    session.last_decoded_pts_ticks = candidate_pts_ticks;
    session.has_decoded_any = true;
    session.has_last_sw_frame = true;
    out_sw_frame = session.last_frame.get();
    return NLE_OK;
}

NleStatus convert_avframe_to_rgba8(
    DecoderSession& session,
    const AVFrame* src,
    int64_t pts_ticks,
    std::shared_ptr<const FrameData>& out_frame
) {
    const uint32_t w = static_cast<uint32_t>(std::max(0, src->width));
    const uint32_t h = static_cast<uint32_t>(std::max(0, src->height));
    if (w == 0 || h == 0 || src->format == AV_PIX_FMT_NONE) {
        return NLE_ERR_DECODE;
    }

    if (!session.sws_rgba ||
        session.sws_rgba_w != src->width ||
        session.sws_rgba_h != src->height ||
        session.sws_rgba_fmt != src->format) {
        session.sws_rgba.reset(sws_getContext(
            src->width, src->height, static_cast<AVPixelFormat>(src->format),
            src->width, src->height, AV_PIX_FMT_RGBA,
            SWS_BILINEAR, nullptr, nullptr, nullptr
        ));
        if (!session.sws_rgba) {
            return NLE_ERR_DECODE;
        }
        session.sws_rgba_w = src->width;
        session.sws_rgba_h = src->height;
        session.sws_rgba_fmt = src->format;
    }

    auto result = std::make_shared<FrameData>();
    result->width = w;
    result->height = h;
    result->stride_bytes = w * 4;
    result->pts_ticks = pts_ticks;
    result->rgba.resize(static_cast<size_t>(result->stride_bytes) * h);

    uint8_t* dst_data[4] = {result->rgba.data(), nullptr, nullptr, nullptr};
    int dst_linesize[4] = {static_cast<int>(result->stride_bytes), 0, 0, 0};
    const int scaled_h = sws_scale(
        session.sws_rgba.get(),
        src->data,
        src->linesize,
        0,
        src->height,
        dst_data,
        dst_linesize
    );
    if (scaled_h <= 0) {
        return NLE_ERR_DECODE;
    }

    out_frame = std::move(result);
    return NLE_OK;
}

NleStatus convert_avframe_to_nv12(
    DecoderSession& session,
    const AVFrame* src,
    int64_t pts_ticks,
    std::shared_ptr<const Nv12FrameData>& out_frame
) {
    const uint32_t w = static_cast<uint32_t>(std::max(0, src->width)) & ~1u;
    const uint32_t h = static_cast<uint32_t>(std::max(0, src->height)) & ~1u;
    if (w < 2 || h < 2 || src->format == AV_PIX_FMT_NONE) {
        return NLE_ERR_DECODE;
    }

    const uint32_t half_w = w / 2;
    const uint32_t half_h = h / 2;

    auto result = std::make_shared<Nv12FrameData>();
    result->width = w;
    result->height = h;
    result->y_stride = w;
    result->uv_stride = w;
    result->color_matrix = detect_color_matrix(src, w, h);
    result->color_range = detect_color_range(src);
    result->pts_ticks = pts_ticks;
    result->y_plane.resize(static_cast<size_t>(w) * h);
    result->uv_plane.resize(static_cast<size_t>(w) * half_h);

    if (src->format == AV_PIX_FMT_NV12) {
        // Direct plane copy: zero sws_scale, zero RGBA detour.
        for (uint32_t y = 0; y < h; ++y) {
            std::memcpy(
                result->y_plane.data() + static_cast<size_t>(y) * w,
                src->data[0] + static_cast<size_t>(y) * static_cast<size_t>(src->linesize[0]),
                w
            );
        }
        for (uint32_t y = 0; y < half_h; ++y) {
            std::memcpy(
                result->uv_plane.data() + static_cast<size_t>(y) * w,
                src->data[1] + static_cast<size_t>(y) * static_cast<size_t>(src->linesize[1]),
                w
            );
        }
        out_frame = std::move(result);
        return NLE_OK;
    }

    if (src->format == AV_PIX_FMT_YUV420P || src->format == AV_PIX_FMT_YUVJ420P) {
        // Fast planar YUV420P -> NV12 interleave: zero sws_scale, zero RGBA detour.
        for (uint32_t y = 0; y < h; ++y) {
            std::memcpy(
                result->y_plane.data() + static_cast<size_t>(y) * w,
                src->data[0] + static_cast<size_t>(y) * static_cast<size_t>(src->linesize[0]),
                w
            );
        }
        for (uint32_t y = 0; y < half_h; ++y) {
            const uint8_t* u_row =
                src->data[1] + static_cast<size_t>(y) * static_cast<size_t>(src->linesize[1]);
            const uint8_t* v_row =
                src->data[2] + static_cast<size_t>(y) * static_cast<size_t>(src->linesize[2]);
            uint8_t* uv_dst = result->uv_plane.data() + static_cast<size_t>(y) * w;
            for (uint32_t x = 0; x < half_w; ++x) {
                uv_dst[x * 2 + 0] = u_row[x];
                uv_dst[x * 2 + 1] = v_row[x];
            }
        }
        out_frame = std::move(result);
        return NLE_OK;
    }

    // Lightweight direct YUV/source -> NV12 conversion (never detours through RGBA).
    if (!session.sws_nv12 ||
        session.sws_nv12_w != static_cast<int>(w) ||
        session.sws_nv12_h != static_cast<int>(h) ||
        session.sws_nv12_fmt != src->format) {
        session.sws_nv12.reset(sws_getContext(
            src->width, src->height, static_cast<AVPixelFormat>(src->format),
            static_cast<int>(w), static_cast<int>(h), AV_PIX_FMT_NV12,
            SWS_FAST_BILINEAR, nullptr, nullptr, nullptr
        ));
        if (!session.sws_nv12) {
            return NLE_ERR_DECODE;
        }
        session.sws_nv12_w = static_cast<int>(w);
        session.sws_nv12_h = static_cast<int>(h);
        session.sws_nv12_fmt = src->format;
    }

    uint8_t* dst_data[4] = {result->y_plane.data(), result->uv_plane.data(), nullptr, nullptr};
    int dst_linesize[4] = {static_cast<int>(w), static_cast<int>(w), 0, 0};
    const int scaled_h = sws_scale(
        session.sws_nv12.get(),
        src->data,
        src->linesize,
        0,
        src->height,
        dst_data,
        dst_linesize
    );
    if (scaled_h <= 0) {
        return NLE_ERR_DECODE;
    }

    out_frame = std::move(result);
    return NLE_OK;
}
#endif

} // namespace

MediaEngine::MediaEngine(const NleEngineConfig& config) {
    if (config.frame_cache_max_bytes > 0) {
        max_cache_bytes_ = config.frame_cache_max_bytes;
    }
    // Preserve decode_threads == 0 so FFmpeg automatically matches hardware thread count.
    decode_threads_ = config.decode_threads;
    prefer_hw_decode_ = (config.prefer_hw_decode != 0);

    last_backend_info_ = NleDecodeBackendInfo{};
    last_backend_info_.is_hardware = 0;
    last_backend_info_.decode_threads = decode_threads_;
    copy_cstr(last_backend_info_.backend_name, "none");
    copy_cstr(last_backend_info_.codec_name, "");
}

MediaEngine::~MediaEngine() = default;

bool MediaEngine::is_synthetic_uri(const std::string& path) noexcept {
    constexpr const char* kPrefix = "synthetic://";
    return path.rfind(kPrefix, 0) == 0;
}

NleStatus MediaEngine::parse_synthetic_spec(const std::string& path, NleMediaInfo& out_info) {
    // Supported format: "synthetic://bars" or "synthetic://bars?w=320&h=180&fps=30&dur=5"
    out_info = NleMediaInfo{};
    out_info.width = 640;
    out_info.height = 360;
    out_info.fps_num = 30;
    out_info.fps_den = 1;
    out_info.duration_ticks = 10 * kTicksPerSecond;
    out_info.audio_sample_rate = 48000;
    out_info.audio_channels = 2;
    out_info.has_video = 1;
    out_info.has_audio = 1;

    const auto qpos = path.find('?');
    if (qpos == std::string::npos) {
        return NLE_OK;
    }

    size_t pos = qpos + 1;
    while (pos < path.size()) {
        size_t amp = path.find('&', pos);
        if (amp == std::string::npos) {
            amp = path.size();
        }
        const std::string kv = path.substr(pos, amp - pos);
        const auto eq = kv.find('=');
        if (eq != std::string::npos) {
            const std::string key = kv.substr(0, eq);
            const std::string val = kv.substr(eq + 1);
            try {
                const long parsed = std::stol(val);
                if (parsed <= 0) {
                    return NLE_ERR_INVALID_ARG;
                }
                if (key == "w") {
                    out_info.width = static_cast<uint32_t>(std::min<long>(parsed, 7680));
                } else if (key == "h") {
                    out_info.height = static_cast<uint32_t>(std::min<long>(parsed, 4320));
                } else if (key == "fps") {
                    out_info.fps_num = static_cast<uint32_t>(std::min<long>(parsed, 240));
                } else if (key == "dur") {
                    out_info.duration_ticks = static_cast<int64_t>(parsed) * kTicksPerSecond;
                }
            } catch (...) {
                return NLE_ERR_PARSE;
            }
        }
        pos = amp + 1;
    }

    return NLE_OK;
}

std::shared_ptr<const FrameData> MediaEngine::render_synthetic_frame(
    const NleMediaInfo& info,
    int64_t pts_ticks
) {
    auto frame = std::make_shared<FrameData>();
    frame->width = info.width;
    frame->height = info.height;
    frame->stride_bytes = info.width * 4;
    frame->pts_ticks = pts_ticks;
    frame->rgba.resize(static_cast<size_t>(frame->stride_bytes) * info.height);

    // Classic 7-bar SMPTE color bars + animated playhead sweep bar at bottom 15%
    static constexpr uint8_t kBars[7][3] = {
        {235, 235, 235}, // White
        {235, 235, 16},  // Yellow
        {16, 235, 235},  // Cyan
        {16, 235, 16},   // Green
        {235, 16, 235},  // Magenta
        {235, 16, 16},   // Red
        {16, 16, 235},   // Blue
    };

    const double secs = static_cast<double>(std::max<int64_t>(0, pts_ticks)) /
                        static_cast<double>(kTicksPerSecond);
    const double phase = std::fmod(secs * 0.5, 1.0);
    const uint32_t sweep_x = static_cast<uint32_t>(phase * static_cast<double>(info.width));
    const uint32_t bar_band_h = (info.height * 85) / 100;

    for (uint32_t y = 0; y < info.height; ++y) {
        uint8_t* row = frame->rgba.data() + static_cast<size_t>(y) * frame->stride_bytes;
        for (uint32_t x = 0; x < info.width; ++x) {
            uint8_t r = 18;
            uint8_t g = 18;
            uint8_t b = 22;
            if (y < bar_band_h) {
                const uint32_t idx = std::min<uint32_t>((x * 7) / std::max<uint32_t>(1, info.width), 6);
                r = kBars[idx][0];
                g = kBars[idx][1];
                b = kBars[idx][2];
            } else {
                const uint32_t dist = (x > sweep_x) ? (x - sweep_x) : (sweep_x - x);
                if (dist < std::max<uint32_t>(4, info.width / 40)) {
                    r = 255;
                    g = 196;
                    b = 48;
                } else {
                    const uint8_t ramp = static_cast<uint8_t>((x * 255) / std::max<uint32_t>(1, info.width));
                    r = ramp;
                    g = ramp;
                    b = ramp;
                }
            }
            row[x * 4 + 0] = r;
            row[x * 4 + 1] = g;
            row[x * 4 + 2] = b;
            row[x * 4 + 3] = 255;
        }
    }

    return frame;
}

std::shared_ptr<const Nv12FrameData> MediaEngine::render_synthetic_frame_nv12(
    const NleMediaInfo& info,
    int64_t pts_ticks
) {
    const auto rgba = render_synthetic_frame(info, pts_ticks);
    const uint32_t w = std::max<uint32_t>(2, rgba->width & ~1u);
    const uint32_t h = std::max<uint32_t>(2, rgba->height & ~1u);
    const uint32_t half_w = w / 2;
    const uint32_t half_h = h / 2;

    auto out = std::make_shared<Nv12FrameData>();
    out->width = w;
    out->height = h;
    out->y_stride = w;
    out->uv_stride = w;
    out->color_matrix = 1; // BT.709
    out->color_range = 1;  // Limited
    out->pts_ticks = pts_ticks;
    out->y_plane.resize(static_cast<size_t>(w) * h);
    out->uv_plane.resize(static_cast<size_t>(half_w) * half_h * 2);

    constexpr float kr = 0.2126f;
    constexpr float kg = 0.7152f;
    constexpr float kb = 0.0722f;
    for (uint32_t y = 0; y < h; ++y) {
        const uint8_t* row = rgba->rgba.data() + static_cast<size_t>(y) * rgba->stride_bytes;
        uint8_t* y_dst = out->y_plane.data() + static_cast<size_t>(y) * w;
        for (uint32_t x = 0; x < w; ++x) {
            const float r = static_cast<float>(row[x * 4 + 0]) / 255.0f;
            const float g = static_cast<float>(row[x * 4 + 1]) / 255.0f;
            const float b = static_cast<float>(row[x * 4 + 2]) / 255.0f;
            const float luma = kr * r + kg * g + kb * b;
            y_dst[x] = static_cast<uint8_t>(std::clamp(std::lround(16.0f + 219.0f * luma), 0L, 255L));
            if ((y & 1u) == 0 && (x & 1u) == 0) {
                const float cb = (b - luma) / (2.0f * (1.0f - kb));
                const float cr = (r - luma) / (2.0f * (1.0f - kr));
                uint8_t* uv_dst = out->uv_plane.data() + static_cast<size_t>(y / 2) * w + (x / 2) * 2;
                uv_dst[0] = static_cast<uint8_t>(std::clamp(std::lround(128.0f + 224.0f * cb), 0L, 255L));
                uv_dst[1] = static_cast<uint8_t>(std::clamp(std::lround(128.0f + 224.0f * cr), 0L, 255L));
            }
        }
    }
    return out;
}

NleStatus MediaEngine::probe(const std::string& path, NleMediaInfo& out_info) {
    if (path.empty()) {
        return NLE_ERR_INVALID_ARG;
    }
    if (is_synthetic_uri(path)) {
        return parse_synthetic_spec(path, out_info);
    }

#ifdef NLE_HAS_FFMPEG
    AVFormatContext* raw_fmt = nullptr;
    if (avformat_open_input(&raw_fmt, path.c_str(), nullptr, nullptr) < 0 || !raw_fmt) {
        return NLE_ERR_IO;
    }
    std::unique_ptr<AVFormatContext, AVFormatDeleter> fmt(raw_fmt);
    if (avformat_find_stream_info(fmt.get(), nullptr) < 0) {
        return NLE_ERR_DECODE;
    }

    out_info = NleMediaInfo{};
    if (fmt->duration != AV_NOPTS_VALUE && fmt->duration > 0) {
        out_info.duration_ticks = (fmt->duration * kTicksPerSecond) / AV_TIME_BASE;
    }

    for (unsigned i = 0; i < fmt->nb_streams; ++i) {
        const AVStream* st = fmt->streams[i];
        if (!st || !st->codecpar) {
            continue;
        }
        if (st->codecpar->codec_type == AVMEDIA_TYPE_VIDEO && out_info.has_video == 0) {
            out_info.has_video = 1;
            out_info.width = static_cast<uint32_t>(std::max(0, st->codecpar->width));
            out_info.height = static_cast<uint32_t>(std::max(0, st->codecpar->height));
            AVRational rate = av_guess_frame_rate(fmt.get(), const_cast<AVStream*>(st), nullptr);
            if (rate.num > 0 && rate.den > 0) {
                out_info.fps_num = static_cast<uint32_t>(rate.num);
                out_info.fps_den = static_cast<uint32_t>(rate.den);
            } else {
                out_info.fps_num = 30;
                out_info.fps_den = 1;
            }
        } else if (st->codecpar->codec_type == AVMEDIA_TYPE_AUDIO && out_info.has_audio == 0) {
            out_info.has_audio = 1;
            out_info.audio_sample_rate = static_cast<uint32_t>(std::max(0, st->codecpar->sample_rate));
            out_info.audio_channels = static_cast<uint32_t>(std::max(0, st->codecpar->ch_layout.nb_channels));
        }
    }

    return NLE_OK;
#else
    std::unique_ptr<NativeMfDecoder> dec;
    const NleStatus st = NativeMfDecoder::open(path, dec);
    if (st != NLE_OK || !dec) {
        return st;
    }
    const auto& info = dec->info();
    out_info = {};
    out_info.width = info.width;
    out_info.height = info.height;
    out_info.duration_ticks = info.duration_ticks;
    out_info.fps_num = info.fps_num;
    out_info.fps_den = info.fps_den;
    out_info.has_video = info.has_video;
    out_info.has_audio = info.has_audio;
    out_info.audio_sample_rate = info.audio_sample_rate;
    out_info.audio_channels = info.audio_channels;
    return NLE_OK;
#endif
}

NleStatus MediaEngine::decode_via_ffmpeg_rgba8(
    const std::string& path,
    int64_t pts_ticks,
    std::shared_ptr<const FrameData>& out_frame
) {
#ifdef NLE_HAS_FFMPEG
    std::lock_guard<std::mutex> lock(session_mutex_);
    auto get_or_open = [&](bool allow_hw, DecoderSession*& out_ptr) -> NleStatus {
        auto it = decoder_sessions_.find(path);
        if (it != decoder_sessions_.end() && it->second) {
            session_lru_.remove(path);
            session_lru_.push_front(path);
            out_ptr = it->second.get();
            return NLE_OK;
        }
        std::unique_ptr<DecoderSession> created;
        NleStatus st = NLE_ERR_DECODE;
        bool fell_back = false;
        if (allow_hw && prefer_hw_decode_) {
            st = open_decoder_session(path, decode_threads_, true, created);
            if (st == NLE_ERR_IO || st == NLE_ERR_OUT_OF_MEMORY) {
                return st;
            }
            if (st != NLE_OK) {
                fell_back = true;
            }
        }
        if (!created) {
            st = open_decoder_session(path, decode_threads_, false, created);
            if (st != NLE_OK) {
                return st;
            }
        }
        std::fprintf(
            stderr,
            "[nle-media] decoder session opened: backend=%s (%s%s) codec=%s threads=%u path=%s\n",
            created->backend_info.backend_name,
            created->backend_info.is_hardware ? "hw" : "sw",
            fell_back ? ", fallback from hw" : "",
            created->backend_info.codec_name,
            created->backend_info.decode_threads,
            path.c_str()
        );
        while (session_lru_.size() >= kMaxDecoderSessions) {
            const std::string victim = session_lru_.back();
            session_lru_.pop_back();
            decoder_sessions_.erase(victim);
        }
        last_backend_info_ = created->backend_info;
        out_ptr = created.get();
        decoder_sessions_[path] = std::move(created);
        session_lru_.push_front(path);
        return NLE_OK;
    };

    DecoderSession* session = nullptr;
    NleStatus st = get_or_open(true, session);
    if (st != NLE_OK || !session) {
        return st;
    }

    const AVFrame* sw_frame = nullptr;
    bool hw_failed = false;
    st = decode_session_to_avframe(*session, pts_ticks, sw_frame, hw_failed);
    if ((st != NLE_OK || !sw_frame) && session->active_hw && hw_failed) {
        std::fprintf(
            stderr,
            "[nle-media] hw decode (%s) failed on frame; reopening software decoder for path=%s\n",
            session->backend_info.backend_name,
            path.c_str()
        );
        decoder_sessions_.erase(path);
        session_lru_.remove(path);
        session = nullptr;
        st = get_or_open(false, session);
        if (st != NLE_OK || !session) {
            return st;
        }
        hw_failed = false;
        st = decode_session_to_avframe(*session, pts_ticks, sw_frame, hw_failed);
    }
    if (st != NLE_OK || !sw_frame) {
        return st == NLE_OK ? NLE_ERR_DECODE : st;
    }
    last_backend_info_ = session->backend_info;
    return convert_avframe_to_rgba8(*session, sw_frame, pts_ticks, out_frame);
#else
    std::unique_ptr<NativeMfDecoder> dec;
    NleStatus st = NativeMfDecoder::open(path, dec);
    if (st != NLE_OK || !dec) {
        return st;
    }
    auto frame = std::make_shared<FrameData>();
    st = dec->decode_rgba8(pts_ticks, frame->rgba, frame->width, frame->height);
    if (st != NLE_OK) {
        return st;
    }
    frame->pts_ticks = pts_ticks;
    out_frame = std::move(frame);
    return NLE_OK;
#endif
}

NleStatus MediaEngine::decode_via_ffmpeg_nv12(
    const std::string& path,
    int64_t pts_ticks,
    std::shared_ptr<const Nv12FrameData>& out_frame
) {
#ifdef NLE_HAS_FFMPEG
    std::lock_guard<std::mutex> lock(session_mutex_);
    auto get_or_open = [&](bool allow_hw, DecoderSession*& out_ptr) -> NleStatus {
        auto it = decoder_sessions_.find(path);
        if (it != decoder_sessions_.end() && it->second) {
            session_lru_.remove(path);
            session_lru_.push_front(path);
            out_ptr = it->second.get();
            return NLE_OK;
        }
        std::unique_ptr<DecoderSession> created;
        NleStatus st = NLE_ERR_DECODE;
        bool fell_back = false;
        if (allow_hw && prefer_hw_decode_) {
            st = open_decoder_session(path, decode_threads_, true, created);
            if (st == NLE_ERR_IO || st == NLE_ERR_OUT_OF_MEMORY) {
                return st;
            }
            if (st != NLE_OK) {
                fell_back = true;
            }
        }
        if (!created) {
            st = open_decoder_session(path, decode_threads_, false, created);
            if (st != NLE_OK) {
                return st;
            }
        }
        std::fprintf(
            stderr,
            "[nle-media] decoder session opened: backend=%s (%s%s) codec=%s threads=%u path=%s\n",
            created->backend_info.backend_name,
            created->backend_info.is_hardware ? "hw" : "sw",
            fell_back ? ", fallback from hw" : "",
            created->backend_info.codec_name,
            created->backend_info.decode_threads,
            path.c_str()
        );
        while (session_lru_.size() >= kMaxDecoderSessions) {
            const std::string victim = session_lru_.back();
            session_lru_.pop_back();
            decoder_sessions_.erase(victim);
        }
        last_backend_info_ = created->backend_info;
        out_ptr = created.get();
        decoder_sessions_[path] = std::move(created);
        session_lru_.push_front(path);
        return NLE_OK;
    };

    DecoderSession* session = nullptr;
    NleStatus st = get_or_open(true, session);
    if (st != NLE_OK || !session) {
        return st;
    }

    const AVFrame* sw_frame = nullptr;
    bool hw_failed = false;
    st = decode_session_to_avframe(*session, pts_ticks, sw_frame, hw_failed);
    if ((st != NLE_OK || !sw_frame) && session->active_hw && hw_failed) {
        std::fprintf(
            stderr,
            "[nle-media] hw decode (%s) failed on frame; reopening software decoder for path=%s\n",
            session->backend_info.backend_name,
            path.c_str()
        );
        decoder_sessions_.erase(path);
        session_lru_.remove(path);
        session = nullptr;
        st = get_or_open(false, session);
        if (st != NLE_OK || !session) {
            return st;
        }
        hw_failed = false;
        st = decode_session_to_avframe(*session, pts_ticks, sw_frame, hw_failed);
    }
    if (st != NLE_OK || !sw_frame) {
        return st == NLE_OK ? NLE_ERR_DECODE : st;
    }
    last_backend_info_ = session->backend_info;
    return convert_avframe_to_nv12(*session, sw_frame, pts_ticks, out_frame);
#else
    std::unique_ptr<NativeMfDecoder> dec;
    NleStatus st = NativeMfDecoder::open(path, dec);
    if (st != NLE_OK || !dec) {
        return st;
    }
    const auto& info = dec->info();
    if (info.width == 0 || info.height == 0) {
        return NLE_ERR_UNSUPPORTED;
    }
    auto frame = std::make_shared<Nv12FrameData>();
    frame->width = info.width;
    frame->height = info.height;
    frame->pts_ticks = pts_ticks;
    frame->y_plane.resize(static_cast<size_t>(info.width) * info.height);
    frame->uv_plane.resize(static_cast<size_t>(info.width) * (info.height / 2));
    NleNativeNv12Frame nf{};
    st = dec->decode_nv12(
        pts_ticks,
        frame->y_plane.data(),
        frame->y_plane.size(),
        frame->uv_plane.data(),
        frame->uv_plane.size(),
        nf);
    if (st != NLE_OK) {
        return st;
    }
    frame->pts_ticks = nf.pts_ticks;
    out_frame = std::move(frame);
    return NLE_OK;
#endif
}

void MediaEngine::evict_caches_locked(size_t incoming_bytes) {
    while ((current_cache_bytes_ + incoming_bytes) > max_cache_bytes_ &&
           (!lru_list_.empty() || !nv12_lru_list_.empty())) {
        if (!lru_list_.empty()) {
            const auto& victim = lru_list_.back();
            current_cache_bytes_ -= victim.bytes;
            lru_map_.erase(victim.key);
            lru_list_.pop_back();
        } else if (!nv12_lru_list_.empty()) {
            const auto& victim = nv12_lru_list_.back();
            current_cache_bytes_ -= victim.bytes;
            nv12_lru_map_.erase(victim.key);
            nv12_lru_list_.pop_back();
        }
    }
}

std::shared_ptr<const FrameData> MediaEngine::lookup_cache(const CacheKey& key) {
    std::lock_guard<std::mutex> lock(cache_mutex_);
    auto it = lru_map_.find(key);
    if (it == lru_map_.end()) {
        return nullptr;
    }
    // Move accessed entry to front (most recently used)
    lru_list_.splice(lru_list_.begin(), lru_list_, it->second);
    cache_hits_.fetch_add(1, std::memory_order_relaxed);
    return it->second->frame;
}

void MediaEngine::insert_cache(const CacheKey& key, std::shared_ptr<const FrameData> frame) {
    if (!frame) {
        return;
    }
    const size_t entry_bytes = frame->rgba.size();
    if (entry_bytes > max_cache_bytes_) {
        return;
    }

    std::lock_guard<std::mutex> lock(cache_mutex_);
    auto existing = lru_map_.find(key);
    if (existing != lru_map_.end()) {
        current_cache_bytes_ -= existing->second->bytes;
        lru_list_.erase(existing->second);
        lru_map_.erase(existing);
    }

    evict_caches_locked(entry_bytes);

    lru_list_.push_front(CacheEntry{key, std::move(frame), entry_bytes});
    lru_map_[key] = lru_list_.begin();
    current_cache_bytes_ += entry_bytes;
}

std::shared_ptr<const Nv12FrameData> MediaEngine::lookup_nv12_cache(const CacheKey& key) {
    std::lock_guard<std::mutex> lock(cache_mutex_);
    auto it = nv12_lru_map_.find(key);
    if (it == nv12_lru_map_.end()) {
        return nullptr;
    }
    nv12_lru_list_.splice(nv12_lru_list_.begin(), nv12_lru_list_, it->second);
    cache_hits_.fetch_add(1, std::memory_order_relaxed);
    return it->second->frame;
}

void MediaEngine::insert_nv12_cache(
    const CacheKey& key,
    std::shared_ptr<const Nv12FrameData> frame
) {
    if (!frame) {
        return;
    }
    const size_t entry_bytes = frame->y_plane.size() + frame->uv_plane.size();
    if (entry_bytes > max_cache_bytes_) {
        return;
    }

    std::lock_guard<std::mutex> lock(cache_mutex_);
    auto existing = nv12_lru_map_.find(key);
    if (existing != nv12_lru_map_.end()) {
        current_cache_bytes_ -= existing->second->bytes;
        nv12_lru_list_.erase(existing->second);
        nv12_lru_map_.erase(existing);
    }

    evict_caches_locked(entry_bytes);

    nv12_lru_list_.push_front(Nv12CacheEntry{key, std::move(frame), entry_bytes});
    nv12_lru_map_[key] = nv12_lru_list_.begin();
    current_cache_bytes_ += entry_bytes;
}

NleStatus MediaEngine::decode_frame_rgba8(
    const std::string& path,
    int64_t pts_ticks,
    std::shared_ptr<const FrameData>& out_frame
) {
    if (path.empty() || pts_ticks < 0) {
        return NLE_ERR_INVALID_ARG;
    }

    // Quantize cache key to 1ms buckets (600 ticks) for stable cache hits
    const int64_t quantized = (pts_ticks / 600) * 600;
    const CacheKey key{path, quantized};

    if (auto cached = lookup_cache(key)) {
        out_frame = std::move(cached);
        return NLE_OK;
    }

    std::shared_ptr<const FrameData> decoded;
    if (is_synthetic_uri(path)) {
        NleMediaInfo info{};
        const NleStatus st = parse_synthetic_spec(path, info);
        if (st != NLE_OK) {
            return st;
        }
        decoded = render_synthetic_frame(info, pts_ticks);
        std::lock_guard<std::mutex> lock(session_mutex_);
        last_backend_info_ = NleDecodeBackendInfo{};
        last_backend_info_.is_hardware = 0;
        last_backend_info_.decode_threads = decode_threads_;
        copy_cstr(last_backend_info_.backend_name, "synthetic");
        copy_cstr(last_backend_info_.codec_name, "synthetic");
    } else {
        const NleStatus st = decode_via_ffmpeg_rgba8(path, pts_ticks, decoded);
        if (st != NLE_OK) {
            return st;
        }
    }

    insert_cache(key, decoded);
    out_frame = std::move(decoded);
    return NLE_OK;
}

NleStatus MediaEngine::decode_frame_nv12(
    const std::string& path,
    int64_t pts_ticks,
    std::shared_ptr<const Nv12FrameData>& out_frame
) {
    if (path.empty() || pts_ticks < 0) {
        return NLE_ERR_INVALID_ARG;
    }

    const int64_t quantized = (pts_ticks / 600) * 600;
    const CacheKey key{path, quantized};

    if (auto cached = lookup_nv12_cache(key)) {
        out_frame = std::move(cached);
        return NLE_OK;
    }

    std::shared_ptr<const Nv12FrameData> decoded;
    if (is_synthetic_uri(path)) {
        NleMediaInfo info{};
        const NleStatus st = parse_synthetic_spec(path, info);
        if (st != NLE_OK) {
            return st;
        }
        decoded = render_synthetic_frame_nv12(info, pts_ticks);
        std::lock_guard<std::mutex> lock(session_mutex_);
        last_backend_info_ = NleDecodeBackendInfo{};
        last_backend_info_.is_hardware = 0;
        last_backend_info_.decode_threads = decode_threads_;
        copy_cstr(last_backend_info_.backend_name, "synthetic");
        copy_cstr(last_backend_info_.codec_name, "synthetic");
    } else {
        const NleStatus st = decode_via_ffmpeg_nv12(path, pts_ticks, decoded);
        if (st != NLE_OK) {
            return st;
        }
    }

    insert_nv12_cache(key, decoded);
    out_frame = std::move(decoded);
    return NLE_OK;
}

NleStatus MediaEngine::decode_backend_info(
    const std::string& path,
    NleDecodeBackendInfo& out_info
) const {
    std::lock_guard<std::mutex> lock(session_mutex_);
    if (!path.empty()) {
        auto it = decoder_sessions_.find(path);
        if (it != decoder_sessions_.end() && it->second) {
            out_info = it->second->backend_info;
            return NLE_OK;
        }
        if (is_synthetic_uri(path)) {
            out_info = NleDecodeBackendInfo{};
            out_info.is_hardware = 0;
            out_info.decode_threads = decode_threads_;
            copy_cstr(out_info.backend_name, "synthetic");
            copy_cstr(out_info.codec_name, "synthetic");
            return NLE_OK;
        }
    }
    out_info = last_backend_info_;
    return NLE_OK;
}

NleStatus MediaEngine::extract_frame_ppm(
    const std::string& media_path,
    int64_t pts_ticks,
    const std::string& output_ppm_path
) {
    if (output_ppm_path.empty()) {
        return NLE_ERR_INVALID_ARG;
    }
    std::shared_ptr<const FrameData> frame;
    const NleStatus st = decode_frame_rgba8(media_path, pts_ticks, frame);
    if (st != NLE_OK || !frame) {
        return st == NLE_OK ? NLE_ERR_INTERNAL : st;
    }

    std::ofstream out(output_ppm_path, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) {
        return NLE_ERR_IO;
    }

    out << "P6\n" << frame->width << ' ' << frame->height << "\n255\n";
    std::vector<uint8_t> rgb_row(static_cast<size_t>(frame->width) * 3);
    for (uint32_t y = 0; y < frame->height; ++y) {
        const uint8_t* src = frame->rgba.data() + static_cast<size_t>(y) * frame->stride_bytes;
        for (uint32_t x = 0; x < frame->width; ++x) {
            rgb_row[x * 3 + 0] = src[x * 4 + 0];
            rgb_row[x * 3 + 1] = src[x * 4 + 1];
            rgb_row[x * 3 + 2] = src[x * 4 + 2];
        }
        out.write(reinterpret_cast<const char*>(rgb_row.data()), static_cast<std::streamsize>(rgb_row.size()));
    }

    return out.good() ? NLE_OK : NLE_ERR_IO;
}

NleStatus MediaEngine::generate_proxy(
    const std::string& source_path,
    const std::string& output_dir,
    const NleProxyConfig& config,
    std::string& out_proxy_uri
) {
    if (source_path.empty()) {
        return NLE_ERR_INVALID_ARG;
    }

    NleMediaInfo src_info{};
    const NleStatus probe_st = probe(source_path, src_info);
    if (probe_st != NLE_OK) {
        return probe_st;
    }

    const uint32_t target_w = std::clamp<uint32_t>(
        config.target_width == 0 ? std::max<uint32_t>(160, src_info.width / 2) : config.target_width,
        64,
        1920
    );
    const uint32_t target_h = std::clamp<uint32_t>(
        config.target_height == 0 ? std::max<uint32_t>(90, src_info.height / 2) : config.target_height,
        36,
        1080
    );

    if (is_synthetic_uri(source_path)) {
        const uint32_t fps = std::max<uint32_t>(1, src_info.fps_num);
        const int64_t dur_s = std::max<int64_t>(1, src_info.duration_ticks / kTicksPerSecond);
        out_proxy_uri = "synthetic://bars?w=" + std::to_string(target_w) +
                        "&h=" + std::to_string(target_h) +
                        "&fps=" + std::to_string(fps) +
                        "&dur=" + std::to_string(dur_s);
        return NLE_OK;
    }

    // For real files: record a deterministic proxy manifest sidecar in `output_dir` (and when
    // FFmpeg is enabled, decode & cache a fast downscaled preview proxy frame).
    if (output_dir.empty()) {
        return NLE_ERR_INVALID_ARG;
    }
    std::error_code ec;
    std::filesystem::create_directories(output_dir, ec);
    if (ec) {
        return NLE_ERR_IO;
    }
    const std::filesystem::path src_p(source_path);
    const std::filesystem::path proxy_meta =
        std::filesystem::path(output_dir) / (src_p.stem().string() + "_proxy.ppm");
    const NleStatus ex_st = extract_frame_ppm(source_path, 0, proxy_meta.string());
    if (ex_st != NLE_OK) {
        return ex_st;
    }
    out_proxy_uri = source_path;
    return NLE_OK;
}

NleStatus MediaEngine::export_video_audio(
    const std::string& output_path,
    const NleMediaExportConfig& config,
    const uint8_t* const* video_frames_rgba8,
    size_t video_frame_count,
    const float* interleaved_audio_pcm,
    size_t audio_frame_count
) {
    if (output_path.empty()) {
        return NLE_ERR_INVALID_ARG;
    }
    const bool has_video = (video_frames_rgba8 != nullptr && video_frame_count > 0 && config.width >= 16 && config.height >= 16);
    const bool has_audio = (interleaved_audio_pcm != nullptr && audio_frame_count > 0 && config.audio_sample_rate > 0);
    if (!has_video && !has_audio) {
        return NLE_ERR_INVALID_ARG;
    }

#if defined(NLE_HAS_FFMPEG)
    AVFormatContext* raw_oc = nullptr;
    if (avformat_alloc_output_context2(&raw_oc, nullptr, nullptr, output_path.c_str()) < 0 || !raw_oc) {
        if (avformat_alloc_output_context2(&raw_oc, nullptr, "matroska", output_path.c_str()) < 0 || !raw_oc) {
            return NLE_ERR_IO;
        }
    }
    struct FormatOutCloser {
        void operator()(AVFormatContext* c) const noexcept {
            if (!c) return;
            if (!(c->oformat->flags & AVFMT_NOFILE) && c->pb) {
                avio_closep(&c->pb);
            }
            avformat_free_context(c);
        }
    };
    std::unique_ptr<AVFormatContext, FormatOutCloser> oc(raw_oc);

    struct CodecCtxCloser {
        void operator()(AVCodecContext* c) const noexcept { avcodec_free_context(&c); }
    };
    struct FrameCloser {
        void operator()(AVFrame* f) const noexcept { av_frame_free(&f); }
    };
    struct PacketCloser {
        void operator()(AVPacket* p) const noexcept { av_packet_free(&p); }
    };
    struct SwsCloser {
        void operator()(SwsContext* s) const noexcept { sws_freeContext(s); }
    };

    AVStream* vstream = nullptr;
    std::unique_ptr<AVCodecContext, CodecCtxCloser> vctx;
    std::unique_ptr<AVFrame, FrameCloser> vframe;
    std::unique_ptr<SwsContext, SwsCloser> sws;

    const uint32_t fps_num = config.fps_num == 0 ? 30 : config.fps_num;
    const uint32_t fps_den = config.fps_den == 0 ? 1 : config.fps_den;

    if (has_video) {
        const AVCodec* vcodec = avcodec_find_encoder(AV_CODEC_ID_MPEG4);
        if (!vcodec) {
            vcodec = avcodec_find_encoder(AV_CODEC_ID_MJPEG);
        }
        if (!vcodec) {
            return NLE_ERR_UNSUPPORTED;
        }
        vstream = avformat_new_stream(oc.get(), nullptr);
        if (!vstream) {
            return NLE_ERR_OUT_OF_MEMORY;
        }
        vctx.reset(avcodec_alloc_context3(vcodec));
        if (!vctx) {
            return NLE_ERR_OUT_OF_MEMORY;
        }
        vctx->width = static_cast<int>(config.width & ~1u);
        vctx->height = static_cast<int>(config.height & ~1u);
        vctx->time_base = AVRational{static_cast<int>(fps_den), static_cast<int>(fps_num)};
        vctx->framerate = AVRational{static_cast<int>(fps_num), static_cast<int>(fps_den)};
        vctx->pix_fmt = (vcodec->id == AV_CODEC_ID_MJPEG) ? AV_PIX_FMT_YUVJ420P : AV_PIX_FMT_YUV420P;
        vctx->bit_rate = static_cast<int64_t>(config.video_bitrate_kbps == 0 ? 2500 : config.video_bitrate_kbps) * 1000LL;
        vctx->gop_size = 12;
        if (oc->oformat->flags & AVFMT_GLOBALHEADER) {
            vctx->flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
        }
        if (avcodec_open2(vctx.get(), vcodec, nullptr) < 0) {
            return NLE_ERR_INTERNAL;
        }
        if (avcodec_parameters_from_context(vstream->codecpar, vctx.get()) < 0) {
            return NLE_ERR_INTERNAL;
        }
        vstream->time_base = vctx->time_base;

        vframe.reset(av_frame_alloc());
        if (!vframe) {
            return NLE_ERR_OUT_OF_MEMORY;
        }
        vframe->format = vctx->pix_fmt;
        vframe->width = vctx->width;
        vframe->height = vctx->height;
        if (av_frame_get_buffer(vframe.get(), 32) < 0) {
            return NLE_ERR_OUT_OF_MEMORY;
        }
        sws.reset(sws_getContext(
            static_cast<int>(config.width),
            static_cast<int>(config.height),
            AV_PIX_FMT_RGBA,
            vctx->width,
            vctx->height,
            vctx->pix_fmt,
            SWS_BILINEAR,
            nullptr,
            nullptr,
            nullptr
        ));
        if (!sws) {
            return NLE_ERR_INTERNAL;
        }
    }

    AVStream* astream = nullptr;
    std::unique_ptr<AVCodecContext, CodecCtxCloser> actx;
    std::unique_ptr<AVFrame, FrameCloser> aframe;

    if (has_audio) {
        const AVCodec* acodec = avcodec_find_encoder(AV_CODEC_ID_AAC);
        if (!acodec) {
            acodec = avcodec_find_encoder(AV_CODEC_ID_MP2);
        }
        if (acodec) {
            astream = avformat_new_stream(oc.get(), nullptr);
            actx.reset(avcodec_alloc_context3(acodec));
            if (astream && actx) {
                actx->sample_rate = static_cast<int>(config.audio_sample_rate);
                av_channel_layout_default(&actx->ch_layout, 2);
                actx->sample_fmt = (acodec->id == AV_CODEC_ID_AAC) ? AV_SAMPLE_FMT_FLTP : AV_SAMPLE_FMT_S16;
                actx->bit_rate = static_cast<int64_t>(config.audio_bitrate_kbps == 0 ? 192 : config.audio_bitrate_kbps) * 1000LL;
                actx->time_base = AVRational{1, actx->sample_rate};
                if (oc->oformat->flags & AVFMT_GLOBALHEADER) {
                    actx->flags |= AV_CODEC_FLAG_GLOBAL_HEADER;
                }
                if (avcodec_open2(actx.get(), acodec, nullptr) == 0 &&
                    avcodec_parameters_from_context(astream->codecpar, actx.get()) == 0) {
                    astream->time_base = actx->time_base;
                    aframe.reset(av_frame_alloc());
                    if (aframe) {
                        aframe->format = actx->sample_fmt;
                        av_channel_layout_copy(&aframe->ch_layout, &actx->ch_layout);
                        aframe->sample_rate = actx->sample_rate;
                        aframe->nb_samples = actx->frame_size > 0 ? actx->frame_size : 1024;
                        if (av_frame_get_buffer(aframe.get(), 0) < 0) {
                            aframe.reset();
                            actx.reset();
                            astream = nullptr;
                        }
                    }
                } else {
                    actx.reset();
                    astream = nullptr;
                }
            }
        }
    }

    if (!(oc->oformat->flags & AVFMT_NOFILE)) {
        if (avio_open(&oc->pb, output_path.c_str(), AVIO_FLAG_WRITE) < 0) {
            return NLE_ERR_IO;
        }
    }
    if (avformat_write_header(oc.get(), nullptr) < 0) {
        return NLE_ERR_IO;
    }

    std::unique_ptr<AVPacket, PacketCloser> pkt(av_packet_alloc());
    if (!pkt) {
        return NLE_ERR_OUT_OF_MEMORY;
    }

    auto drain_encoder = [&](AVCodecContext* ctx, AVStream* stream) -> NleStatus {
        while (true) {
            const int rc = avcodec_receive_packet(ctx, pkt.get());
            if (rc == AVERROR(EAGAIN) || rc == AVERROR_EOF) {
                return NLE_OK;
            }
            if (rc < 0) {
                return NLE_ERR_INTERNAL;
            }
            av_packet_rescale_ts(pkt.get(), ctx->time_base, stream->time_base);
            pkt->stream_index = stream->index;
            const int wrc = av_interleaved_write_frame(oc.get(), pkt.get());
            av_packet_unref(pkt.get());
            if (wrc < 0) {
                return NLE_ERR_IO;
            }
        }
    };

    if (vctx && vstream && vframe && sws) {
        const int src_stride = static_cast<int>(config.width * 4);
        for (size_t i = 0; i < video_frame_count; ++i) {
            if (!video_frames_rgba8[i]) {
                continue;
            }
            if (av_frame_make_writable(vframe.get()) < 0) {
                return NLE_ERR_INTERNAL;
            }
            const uint8_t* src_slices[1] = {video_frames_rgba8[i]};
            int src_strides[1] = {src_stride};
            sws_scale(sws.get(), src_slices, src_strides, 0, static_cast<int>(config.height), vframe->data, vframe->linesize);
            vframe->pts = static_cast<int64_t>(i);
            if (avcodec_send_frame(vctx.get(), vframe.get()) < 0) {
                return NLE_ERR_INTERNAL;
            }
            const NleStatus dst = drain_encoder(vctx.get(), vstream);
            if (dst != NLE_OK) {
                return dst;
            }
        }
        avcodec_send_frame(vctx.get(), nullptr);
        const NleStatus vst = drain_encoder(vctx.get(), vstream);
        if (vst != NLE_OK) {
            return vst;
        }
    }

    if (actx && astream && aframe && has_audio) {
        const size_t chunk_frames = static_cast<size_t>(aframe->nb_samples);
        const uint32_t in_ch = config.audio_channels == 0 ? 2 : config.audio_channels;
        size_t offset = 0;
        while (offset < audio_frame_count) {
            const size_t n = std::min(chunk_frames, audio_frame_count - offset);
            if (av_frame_make_writable(aframe.get()) < 0) {
                return NLE_ERR_INTERNAL;
            }
            if (actx->sample_fmt == AV_SAMPLE_FMT_FLTP) {
                auto* dst_l = reinterpret_cast<float*>(aframe->data[0]);
                auto* dst_r = reinterpret_cast<float*>(aframe->data[1]);
                for (size_t s = 0; s < chunk_frames; ++s) {
                    if (s < n) {
                        dst_l[s] = interleaved_audio_pcm[(offset + s) * in_ch + 0];
                        dst_r[s] = interleaved_audio_pcm[(offset + s) * in_ch + (in_ch > 1 ? 1 : 0)];
                    } else {
                        dst_l[s] = 0.0f;
                        dst_r[s] = 0.0f;
                    }
                }
            } else {
                auto* dst_s16 = reinterpret_cast<int16_t*>(aframe->data[0]);
                for (size_t s = 0; s < chunk_frames; ++s) {
                    const float l = (s < n) ? std::clamp(interleaved_audio_pcm[(offset + s) * in_ch + 0], -1.0f, 1.0f) : 0.0f;
                    const float r = (s < n) ? std::clamp(interleaved_audio_pcm[(offset + s) * in_ch + (in_ch > 1 ? 1 : 0)], -1.0f, 1.0f) : 0.0f;
                    dst_s16[s * 2 + 0] = static_cast<int16_t>(std::lrint(l * 32767.0f));
                    dst_s16[s * 2 + 1] = static_cast<int16_t>(std::lrint(r * 32767.0f));
                }
            }
            aframe->pts = static_cast<int64_t>(offset);
            if (avcodec_send_frame(actx.get(), aframe.get()) < 0) {
                return NLE_ERR_INTERNAL;
            }
            const NleStatus ast = drain_encoder(actx.get(), astream);
            if (ast != NLE_OK) {
                return ast;
            }
            offset += n;
        }
        avcodec_send_frame(actx.get(), nullptr);
        const NleStatus ast = drain_encoder(actx.get(), astream);
        if (ast != NLE_OK) {
            return ast;
        }
    }

    if (av_write_trailer(oc.get()) < 0) {
        return NLE_ERR_IO;
    }
    return NLE_OK;
#else
    // Fallback when built without FFmpeg: write deterministic export summary/header artifact
    std::ofstream out(output_path, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) {
        return NLE_ERR_IO;
    }
    out << "NLE_EXPORT_FALLBACK w=" << config.width
        << " h=" << config.height
        << " vframes=" << video_frame_count
        << " aframes=" << audio_frame_count << "\n";
    return out.good() ? NLE_OK : NLE_ERR_IO;
#endif
}

uint64_t MediaEngine::cache_hits() const noexcept {
    return cache_hits_.load(std::memory_order_relaxed);
}

size_t MediaEngine::cache_entries() const {
    std::lock_guard<std::mutex> lock(cache_mutex_);
    return lru_list_.size() + nv12_lru_list_.size();
}

void MediaEngine::clear_cache() {
    std::lock_guard<std::mutex> lock(cache_mutex_);
    lru_list_.clear();
    lru_map_.clear();
    nv12_lru_list_.clear();
    nv12_lru_map_.clear();
    current_cache_bytes_ = 0;
}

} // namespace nle::media
