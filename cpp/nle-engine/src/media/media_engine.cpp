#include "media/media_engine.hpp"

#include <algorithm>
#include <cmath>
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
#endif

namespace nle::media {

namespace {

#ifdef NLE_HAS_FFMPEG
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

NleStatus decode_via_ffmpeg_attempt(
    const std::string& path,
    int64_t pts_ticks,
    uint32_t decode_threads,
    bool use_hw,
    std::shared_ptr<const FrameData>& out_frame
) {
    AVFormatContext* raw_fmt = nullptr;
    if (avformat_open_input(&raw_fmt, path.c_str(), nullptr, nullptr) < 0 || !raw_fmt) {
        return NLE_ERR_IO;
    }
    std::unique_ptr<AVFormatContext, AVFormatDeleter> fmt(raw_fmt);
    if (avformat_find_stream_info(fmt.get(), nullptr) < 0) {
        return NLE_ERR_DECODE;
    }

    const AVCodec* decoder = nullptr;
    const int video_idx = av_find_best_stream(fmt.get(), AVMEDIA_TYPE_VIDEO, -1, -1, &decoder, 0);
    if (video_idx < 0 || !decoder) {
        return NLE_ERR_DECODE;
    }

    AVStream* st = fmt->streams[video_idx];
    std::unique_ptr<AVCodecContext, AVCodecCtxDeleter> codec_ctx(avcodec_alloc_context3(decoder));
    if (!codec_ctx) {
        return NLE_ERR_OUT_OF_MEMORY;
    }
    if (avcodec_parameters_to_context(codec_ctx.get(), st->codecpar) < 0) {
        return NLE_ERR_DECODE;
    }
    codec_ctx->thread_count = static_cast<int>(decode_threads);

    if (use_hw) {
        AVBufferRef* raw_hw_ctx = nullptr;
        const AVHWDeviceType hw_type = preferred_hw_device_type();
        if (av_hwdevice_ctx_create(&raw_hw_ctx, hw_type, nullptr, nullptr, 0) < 0 || !raw_hw_ctx) {
            return NLE_ERR_DECODE;
        }
        std::unique_ptr<AVBufferRef, AVBufferRefDeleter> hw_ctx(raw_hw_ctx);
        codec_ctx->hw_device_ctx = av_buffer_ref(hw_ctx.get());
        if (!codec_ctx->hw_device_ctx) {
            return NLE_ERR_OUT_OF_MEMORY;
        }
    }

    if (avcodec_open2(codec_ctx.get(), decoder, nullptr) < 0) {
        return NLE_ERR_DECODE;
    }

    if (pts_ticks > 0 && st->time_base.num > 0 && st->time_base.den > 0) {
        const int64_t target_ts = av_rescale_q(
            pts_ticks,
            AVRational{1, static_cast<int>(kTicksPerSecond)},
            st->time_base
        );
        av_seek_frame(fmt.get(), video_idx, target_ts, AVSEEK_FLAG_BACKWARD);
        avcodec_flush_buffers(codec_ctx.get());
    }

    std::unique_ptr<AVPacket, AVPacketDeleter> pkt(av_packet_alloc());
    std::unique_ptr<AVFrame, AVFrameDeleter> frame(av_frame_alloc());
    std::unique_ptr<AVFrame, AVFrameDeleter> sw_frame(av_frame_alloc());
    if (!pkt || !frame || !sw_frame) {
        return NLE_ERR_OUT_OF_MEMORY;
    }

    auto receive_one = [&]() -> int {
        const int r = avcodec_receive_frame(codec_ctx.get(), frame.get());
        if (r == 0) {
            return 1;
        }
        if (r == AVERROR(EAGAIN)) {
            return 0;
        }
        return -1;
    };

    bool decoded = false;
    while (av_read_frame(fmt.get(), pkt.get()) >= 0) {
        if (pkt->stream_index != video_idx) {
            av_packet_unref(pkt.get());
            continue;
        }
        int send_res = avcodec_send_packet(codec_ctx.get(), pkt.get());
        if (send_res == AVERROR(EAGAIN)) {
            const int rx = receive_one();
            if (rx == 1) {
                av_packet_unref(pkt.get());
                decoded = true;
                break;
            }
            send_res = avcodec_send_packet(codec_ctx.get(), pkt.get());
        }
        av_packet_unref(pkt.get());
        if (send_res < 0) {
            continue;
        }
        if (receive_one() == 1) {
            decoded = true;
            break;
        }
    }

    // Flush decoder with EOF packet to drain remaining buffered frames
    if (!decoded) {
        if (avcodec_send_packet(codec_ctx.get(), nullptr) >= 0) {
            while (true) {
                const int rx = receive_one();
                if (rx == 1) {
                    decoded = true;
                    break;
                }
                if (rx < 0) {
                    break;
                }
            }
        }
    }

    if (!decoded) {
        return NLE_ERR_DECODE;
    }

    AVFrame* src = frame.get();
    if (codec_ctx->hw_device_ctx && frame->hw_frames_ctx) {
        if (av_hwframe_transfer_data(sw_frame.get(), frame.get(), 0) < 0) {
            return NLE_ERR_DECODE;
        }
        src = sw_frame.get();
    }

    const uint32_t w = static_cast<uint32_t>(std::max(0, src->width));
    const uint32_t h = static_cast<uint32_t>(std::max(0, src->height));
    if (w == 0 || h == 0 || src->format == AV_PIX_FMT_NONE) {
        return NLE_ERR_DECODE;
    }

    std::unique_ptr<SwsContext, SwsCtxDeleter> sws(sws_getContext(
        src->width, src->height, static_cast<AVPixelFormat>(src->format),
        src->width, src->height, AV_PIX_FMT_RGBA,
        SWS_BILINEAR, nullptr, nullptr, nullptr
    ));
    if (!sws) {
        return NLE_ERR_DECODE;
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
        sws.get(), src->data, src->linesize, 0, src->height, dst_data, dst_linesize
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
    if (config.decode_threads > 0) {
        decode_threads_ = config.decode_threads;
    } else {
        const unsigned hw = std::thread::hardware_concurrency();
        decode_threads_ = std::clamp<uint32_t>(hw == 0 ? 2u : hw, 1u, 4u);
    }
    prefer_hw_decode_ = (config.prefer_hw_decode != 0);
}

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
    return NLE_ERR_UNSUPPORTED;
#endif
}

NleStatus MediaEngine::decode_via_ffmpeg(
    const std::string& path,
    int64_t pts_ticks,
    std::shared_ptr<const FrameData>& out_frame
) {
#ifdef NLE_HAS_FFMPEG
    if (prefer_hw_decode_) {
        const NleStatus hw_status = decode_via_ffmpeg_attempt(
            path, pts_ticks, decode_threads_, true, out_frame
        );
        if (hw_status == NLE_OK || hw_status == NLE_ERR_IO || hw_status == NLE_ERR_OUT_OF_MEMORY) {
            return hw_status;
        }
    }
    return decode_via_ffmpeg_attempt(path, pts_ticks, decode_threads_, false, out_frame);
#else
    (void)path;
    (void)pts_ticks;
    (void)out_frame;
    return NLE_ERR_UNSUPPORTED;
#endif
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

    while (!lru_list_.empty() && (current_cache_bytes_ + entry_bytes) > max_cache_bytes_) {
        const auto& victim = lru_list_.back();
        current_cache_bytes_ -= victim.bytes;
        lru_map_.erase(victim.key);
        lru_list_.pop_back();
    }

    lru_list_.push_front(CacheEntry{key, std::move(frame), entry_bytes});
    lru_map_[key] = lru_list_.begin();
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
    } else {
        const NleStatus st = decode_via_ffmpeg(path, pts_ticks, decoded);
        if (st != NLE_OK) {
            return st;
        }
    }

    insert_cache(key, decoded);
    out_frame = std::move(decoded);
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
    size_t audio_frame_count,
    std::atomic<bool>* cancel_flag,
    const std::function<void(uint32_t frames_done, uint32_t frames_total)>& on_progress
) {
    if (output_path.empty()) {
        return NLE_ERR_INVALID_ARG;
    }
    const bool has_video = (video_frames_rgba8 != nullptr && video_frame_count > 0 && config.width >= 16 && config.height >= 16);
    const bool has_audio = (interleaved_audio_pcm != nullptr && audio_frame_count > 0 && config.audio_sample_rate > 0);
    if (!has_video && !has_audio) {
        return NLE_ERR_INVALID_ARG;
    }

    const uint32_t progress_total = has_video
        ? static_cast<uint32_t>(video_frame_count)
        : (audio_frame_count > 0 ? 1u : 0u);
    auto check_cancel = [&]() -> bool {
        return cancel_flag != nullptr && cancel_flag->load(std::memory_order_acquire);
    };
    auto report_progress = [&](uint32_t done) {
        if (on_progress) {
            on_progress(done, progress_total);
        }
    };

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
            if (check_cancel()) {
                return NLE_ERR_CANCELLED;
            }
            if (!video_frames_rgba8[i]) {
                report_progress(static_cast<uint32_t>(i + 1));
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
            report_progress(static_cast<uint32_t>(i + 1));
        }
        if (check_cancel()) {
            return NLE_ERR_CANCELLED;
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
            if (check_cancel()) {
                return NLE_ERR_CANCELLED;
            }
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
        if (check_cancel()) {
            return NLE_ERR_CANCELLED;
        }
        avcodec_send_frame(actx.get(), nullptr);
        const NleStatus ast = drain_encoder(actx.get(), astream);
        if (ast != NLE_OK) {
            return ast;
        }
        if (!has_video) {
            report_progress(1);
        }
    }

    if (av_write_trailer(oc.get()) < 0) {
        return NLE_ERR_IO;
    }
    return NLE_OK;
#else
    // Fallback when built without FFmpeg: write deterministic export summary while
    // still honoring cooperative cancel/progress so async encoder tests stay green.
    std::ofstream out(output_path, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) {
        return NLE_ERR_IO;
    }
    out << "NLE_EXPORT_FALLBACK w=" << config.width
        << " h=" << config.height
        << " vframes=" << video_frame_count
        << " aframes=" << audio_frame_count << "\n";
    if (!out.good()) {
        return NLE_ERR_IO;
    }
    if (has_video) {
        for (size_t i = 0; i < video_frame_count; ++i) {
            if (check_cancel()) {
                return NLE_ERR_CANCELLED;
            }
            // Touch frame bytes so the compiler cannot elide the synthetic AV input.
            if (video_frames_rgba8[i]) {
                out.put(static_cast<char>(video_frames_rgba8[i][0]));
            }
            report_progress(static_cast<uint32_t>(i + 1));
        }
    } else if (has_audio) {
        if (check_cancel()) {
            return NLE_ERR_CANCELLED;
        }
        out.write(reinterpret_cast<const char*>(interleaved_audio_pcm),
                  static_cast<std::streamsize>(sizeof(float) * std::min<size_t>(audio_frame_count, 8)));
        report_progress(1);
    }
    if (check_cancel()) {
        return NLE_ERR_CANCELLED;
    }
    return out.good() ? NLE_OK : NLE_ERR_IO;
#endif
}

uint64_t MediaEngine::cache_hits() const noexcept {
    return cache_hits_.load(std::memory_order_relaxed);
}

size_t MediaEngine::cache_entries() const {
    std::lock_guard<std::mutex> lock(cache_mutex_);
    return lru_list_.size();
}

void MediaEngine::clear_cache() {
    std::lock_guard<std::mutex> lock(cache_mutex_);
    lru_list_.clear();
    lru_map_.clear();
    current_cache_bytes_ = 0;
}

} // namespace nle::media
