#include "nle_engine_c_api.h"

#include "processing/fx_kernels.hpp"
#include "processing/transform_compositor.hpp"
#include "processing/video_pro_kernels.hpp"
#include "audio/beat_detector.hpp"
#include "audio/audio_engine.hpp"
#include "audio/audio_pro_dsp.hpp"
#include "audio/spectral_engine.hpp"
#include "audio/vst3_host.hpp"
#include "eval/timeline_eval.hpp"
#include "media/media_engine.hpp"
#include "media/native_mf_decoder.hpp"
#include "media/native_mov_demuxer.hpp"
#include "media/prores_entropy_decoder.hpp"
#include "midi/midi_engine.hpp"
#include "midi/tsf_bridge.hpp"
#include "processing/color_processing.hpp"
#include "processing/image_encode.hpp"
#include "processing/matting_engine.hpp"
#include "processing/subtitle_engine.hpp"
#include "raster/raster_engine.hpp"
#include "raster/image_io.hpp"
#include "raster/brush_engine.hpp"
#include "raster/selection_engine.hpp"
#include "raster/raster_filters.hpp"
#include "encoder/encoder_engine.hpp"
#include "interop/interop_common.hpp"
#include "interop/psd_codec.hpp"
#include "interop/fcp7_xml.hpp"
#include "interop/edl_codec.hpp"
#include "interop/prproj_importer.hpp"
#include "interop/sesx_codec.hpp"
#include "interop/epr_importer.hpp"

#include <algorithm>
#include <cstring>
#include <limits>
#include <memory>
#include <new>
#include <string>
#include <string_view>
#include <vector>

struct NleEngineHandle {
    std::unique_ptr<nle::media::MediaEngine> media;
};

struct NleFrameBuffer {
    std::shared_ptr<const nle::media::FrameData> frame;
};

struct NleNv12FrameBuffer {
    std::shared_ptr<const nle::media::Nv12FrameData> frame;
};

struct NleMidiEngineHandle {
    std::unique_ptr<nle::midi::MidiEngine> owned;
    nle::midi::MidiEngine* ptr = nullptr;
};

struct NleAudioEngineHandle {
    std::unique_ptr<nle::audio::AudioEngine> audio;
    NleMidiEngineHandle embedded_midi;
};

struct NleLutHandle {
    nle::processing::Lut3D lut;
};

struct NleVst3PluginHandle {
    std::unique_ptr<nle::audio::Vst3PluginInstance> plugin;
};

struct NleEncoderQueueHandle {
    std::unique_ptr<nle::encoder::EncoderQueue> queue;
};

struct NleRasterDocHandle {
    std::unique_ptr<nle::raster::RasterDocument> doc;
};

struct NleNativeMovHandle {
    std::unique_ptr<nle::media::NativeMovDemuxer> demuxer;
};

struct NleProResDecoderHandle {
    std::unique_ptr<nle::media::ProResEntropyDecoder> decoder;
};

struct NleProResDctBuffer {
    nle::media::ProResDctFrame frame;
};

namespace {

bool checked_mul_size(size_t a, size_t b, size_t& out) noexcept {
    if (a != 0 && b > (std::numeric_limits<size_t>::max() / a)) {
        return false;
    }
    out = a * b;
    return true;
}

NleCodecKind to_c_codec(nle::media::MovCodecKind kind) noexcept {
    switch (kind) {
        case nle::media::MovCodecKind::ProRes422Hq: return NLE_CODEC_PRORES_422_HQ;
        case nle::media::MovCodecKind::ProRes422: return NLE_CODEC_PRORES_422;
        case nle::media::MovCodecKind::ProRes422Lt: return NLE_CODEC_PRORES_422_LT;
        case nle::media::MovCodecKind::ProRes422Proxy: return NLE_CODEC_PRORES_422_PROXY;
        case nle::media::MovCodecKind::ProRes4444: return NLE_CODEC_PRORES_4444;
        case nle::media::MovCodecKind::ProRes4444Xq: return NLE_CODEC_PRORES_4444_XQ;
        case nle::media::MovCodecKind::H264: return NLE_CODEC_H264;
        case nle::media::MovCodecKind::Hevc: return NLE_CODEC_HEVC;
        case nle::media::MovCodecKind::Aac: return NLE_CODEC_AAC;
        case nle::media::MovCodecKind::Pcm: return NLE_CODEC_PCM;
        case nle::media::MovCodecKind::Unknown:
        default:
            return NLE_CODEC_UNKNOWN;
    }
}

NleColorMatrix to_c_matrix(nle::media::MovColorMatrix m) noexcept {
    switch (m) {
        case nle::media::MovColorMatrix::Bt601: return NLE_COLOR_MATRIX_BT601;
        case nle::media::MovColorMatrix::Bt2020: return NLE_COLOR_MATRIX_BT2020;
        case nle::media::MovColorMatrix::Bt709:
        default:
            return NLE_COLOR_MATRIX_BT709;
    }
}

NleColorRange to_c_range(nle::media::MovColorRange r) noexcept {
    switch (r) {
        case nle::media::MovColorRange::Full: return NLE_COLOR_RANGE_FULL;
        case nle::media::MovColorRange::Limited:
        default:
            return NLE_COLOR_RANGE_LIMITED;
    }
}

bool from_c_matrix(NleColorMatrix m, nle::media::MovColorMatrix& out) noexcept {
    switch (m) {
        case NLE_COLOR_MATRIX_BT601: out = nle::media::MovColorMatrix::Bt601; return true;
        case NLE_COLOR_MATRIX_BT709: out = nle::media::MovColorMatrix::Bt709; return true;
        case NLE_COLOR_MATRIX_BT2020: out = nle::media::MovColorMatrix::Bt2020; return true;
        default: return false;
    }
}

bool from_c_range(NleColorRange r, nle::media::MovColorRange& out) noexcept {
    switch (r) {
        case NLE_COLOR_RANGE_FULL: out = nle::media::MovColorRange::Full; return true;
        case NLE_COLOR_RANGE_LIMITED: out = nle::media::MovColorRange::Limited; return true;
        default: return false;
    }
}

void fill_mov_sample_info(const nle::media::MovSampleEntry& src, NleMovSampleInfo& dst) noexcept {
    dst.file_offset = src.file_offset;
    dst.size_bytes = src.size_bytes;
    dst.is_keyframe = src.is_keyframe;
    dst.pts_ticks = src.pts_ticks;
    dst.dts_ticks = src.dts_ticks;
    dst.duration_ticks = src.duration_ticks;
    dst.sample_index = src.sample_index;
}

NleStatus extract_prores_dct_for_sample(
    nle::media::NativeMovDemuxer& demuxer,
    nle::media::ProResEntropyDecoder& decoder,
    const nle::media::MovSampleEntry& sample,
    NleProResDctBuffer** out_dct
) {
    const auto& info = demuxer.info();
    if (info.has_video == 0u) {
        return NLE_ERR_PARSE;
    }
    if (info.video_codec == nle::media::MovCodecKind::H264 ||
        info.video_codec == nle::media::MovCodecKind::Hevc ||
        info.video_codec == nle::media::MovCodecKind::ProRes4444 ||
        info.video_codec == nle::media::MovCodecKind::ProRes4444Xq) {
        return NLE_ERR_UNSUPPORTED;
    }
    if (sample.size_bytes == 0u) {
        return NLE_ERR_DECODE;
    }
    std::vector<uint8_t> packet;
    const NleStatus read_st = demuxer.read_sample(sample.sample_index, packet);
    if (read_st != NLE_OK) {
        return read_st;
    }
    if (packet.empty()) {
        return NLE_ERR_DECODE;
    }
    auto buf = std::make_unique<NleProResDctBuffer>();
    const NleStatus dec_st = decoder.decode_packet(
        packet.data(),
        packet.size(),
        sample.pts_ticks,
        info.color_matrix,
        info.color_range,
        buf->frame
    );
    if (dec_st != NLE_OK) {
        return dec_st;
    }
    *out_dct = buf.release();
    return NLE_OK;
}

} // namespace

namespace {

template <typename Fn>
NleStatus ffi_guard(Fn&& fn) noexcept {
    try {
        return fn();
    } catch (const std::bad_alloc&) {
        return NLE_ERR_OUT_OF_MEMORY;
    } catch (...) {
        return NLE_ERR_INTERNAL;
    }
}

} // namespace

extern "C" {

void nle_engine_version(uint32_t* major, uint32_t* minor, uint32_t* patch) {
    if (major) *major = 1;
    if (minor) *minor = 0;
    if (patch) *patch = 1;
}

uint32_t nle_engine_has_ffmpeg(void) {
#ifdef NLE_HAS_FFMPEG
    return 1;
#else
    return 0;
#endif
}

NleStatus nle_engine_create(const NleEngineConfig* config, NleEngineHandle** out_handle) {
    if (!out_handle) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_handle = nullptr;
    return ffi_guard([&]() -> NleStatus {
        NleEngineConfig effective{};
        if (config) {
            effective = *config;
        }
        auto handle = std::make_unique<NleEngineHandle>();
        handle->media = std::make_unique<nle::media::MediaEngine>(effective);
        *out_handle = handle.release();
        return NLE_OK;
    });
}

void nle_engine_destroy(NleEngineHandle* handle) {
    delete handle;
}

NleStatus nle_media_probe(
    NleEngineHandle* handle,
    const char* path_utf8,
    NleMediaInfo* out_info
) {
    if (!handle || !handle->media || !path_utf8 || !out_info) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->media->probe(std::string(path_utf8), *out_info);
    });
}

NleStatus nle_media_decode_frame_rgba8(
    NleEngineHandle* handle,
    const char* path_utf8,
    int64_t pts_ticks,
    NleFrameBuffer** out_frame
) {
    if (!handle || !handle->media || !path_utf8 || !out_frame) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_frame = nullptr;
    return ffi_guard([&]() -> NleStatus {
        std::shared_ptr<const nle::media::FrameData> decoded;
        const NleStatus st = handle->media->decode_frame_rgba8(
            std::string(path_utf8), pts_ticks, decoded
        );
        if (st != NLE_OK) {
            return st;
        }
        auto buf = std::make_unique<NleFrameBuffer>();
        buf->frame = std::move(decoded);
        *out_frame = buf.release();
        return NLE_OK;
    });
}

const uint8_t* nle_frame_buffer_data(const NleFrameBuffer* frame) {
    if (!frame || !frame->frame || frame->frame->rgba.empty()) {
        return nullptr;
    }
    return frame->frame->rgba.data();
}

NleStatus nle_frame_buffer_info(const NleFrameBuffer* frame, NleFrameInfo* out_info) {
    if (!frame || !frame->frame || !out_info) {
        return NLE_ERR_INVALID_ARG;
    }
    out_info->width = frame->frame->width;
    out_info->height = frame->frame->height;
    out_info->stride_bytes = frame->frame->stride_bytes;
    out_info->pts_ticks = frame->frame->pts_ticks;
    out_info->byte_len = frame->frame->rgba.size();
    return NLE_OK;
}

void nle_frame_buffer_release(NleFrameBuffer* frame) {
    delete frame;
}

NleStatus nle_media_decode_frame_nv12(
    NleEngineHandle* handle,
    const char* path_utf8,
    int64_t pts_ticks,
    NleNv12FrameBuffer** out_frame
) {
    if (!handle || !handle->media || !path_utf8 || !out_frame) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_frame = nullptr;
    return ffi_guard([&]() -> NleStatus {
        std::shared_ptr<const nle::media::Nv12FrameData> decoded;
        const NleStatus st = handle->media->decode_frame_nv12(
            std::string(path_utf8), pts_ticks, decoded
        );
        if (st != NLE_OK) {
            return st;
        }
        auto buf = std::make_unique<NleNv12FrameBuffer>();
        buf->frame = std::move(decoded);
        *out_frame = buf.release();
        return NLE_OK;
    });
}

const uint8_t* nle_nv12_frame_buffer_y_data(const NleNv12FrameBuffer* frame) {
    if (!frame || !frame->frame || frame->frame->y_plane.empty()) {
        return nullptr;
    }
    return frame->frame->y_plane.data();
}

const uint8_t* nle_nv12_frame_buffer_uv_data(const NleNv12FrameBuffer* frame) {
    if (!frame || !frame->frame || frame->frame->uv_plane.empty()) {
        return nullptr;
    }
    return frame->frame->uv_plane.data();
}

NleStatus nle_nv12_frame_buffer_info(const NleNv12FrameBuffer* frame, NleNv12FrameInfo* out_info) {
    if (!frame || !frame->frame || !out_info) {
        return NLE_ERR_INVALID_ARG;
    }
    out_info->width = frame->frame->width;
    out_info->height = frame->frame->height;
    out_info->y_stride = frame->frame->y_stride;
    out_info->uv_stride = frame->frame->uv_stride;
    out_info->color_matrix = frame->frame->color_matrix;
    out_info->color_range = frame->frame->color_range;
    out_info->pts_ticks = frame->frame->pts_ticks;
    out_info->y_byte_len = frame->frame->y_plane.size();
    out_info->uv_byte_len = frame->frame->uv_plane.size();
    return NLE_OK;
}

void nle_nv12_frame_buffer_release(NleNv12FrameBuffer* frame) {
    delete frame;
}

NleStatus nle_media_decode_backend_info(
    const NleEngineHandle* handle,
    const char* path_utf8,
    NleDecodeBackendInfo* out_info
) {
    if (!handle || !handle->media || !out_info) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        const std::string path = path_utf8 ? std::string(path_utf8) : std::string();
        return handle->media->decode_backend_info(path, *out_info);
    });
}

uint64_t nle_media_cache_hits(const NleEngineHandle* handle) {
    if (!handle || !handle->media) {
        return 0;
    }
    return handle->media->cache_hits();
}

size_t nle_media_cache_entries(const NleEngineHandle* handle) {
    if (!handle || !handle->media) {
        return 0;
    }
    try {
        return handle->media->cache_entries();
    } catch (...) {
        return 0;
    }
}

void nle_media_cache_clear(NleEngineHandle* handle) {
    if (!handle || !handle->media) {
        return;
    }
    try {
        handle->media->clear_cache();
    } catch (...) {
    }
}

NleStatus nle_media_extract_frame_ppm(
    NleEngineHandle* handle,
    const char* media_path_utf8,
    int64_t pts_ticks,
    const char* output_ppm_path_utf8
) {
    if (!handle || !handle->media || !media_path_utf8 || !output_ppm_path_utf8) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->media->extract_frame_ppm(
            std::string(media_path_utf8),
            pts_ticks,
            std::string(output_ppm_path_utf8)
        );
    });
}

NleStatus nle_media_generate_proxy(
    NleEngineHandle* handle,
    const char* source_path_utf8,
    const char* output_dir_utf8,
    const NleProxyConfig* config,
    char* out_proxy_uri,
    size_t out_proxy_uri_cap
) {
    if (!handle || !handle->media || !source_path_utf8 || !out_proxy_uri || out_proxy_uri_cap < 2) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        NleProxyConfig cfg{};
        if (config) {
            cfg = *config;
        }
        std::string proxy_uri;
        const NleStatus st = handle->media->generate_proxy(
            std::string(source_path_utf8),
            output_dir_utf8 ? std::string(output_dir_utf8) : std::string(),
            cfg,
            proxy_uri
        );
        if (st != NLE_OK) {
            return st;
        }
        const size_t n = std::min(proxy_uri.size(), out_proxy_uri_cap - 1);
        std::memcpy(out_proxy_uri, proxy_uri.data(), n);
        out_proxy_uri[n] = '\0';
        return NLE_OK;
    });
}

NleStatus nle_audio_create(
    uint32_t sample_rate,
    uint32_t channels,
    size_t ring_capacity_frames,
    NleAudioEngineHandle** out_handle
) {
    if (!out_handle || sample_rate == 0 || channels == 0 || channels > 8) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_handle = nullptr;
    return ffi_guard([&]() -> NleStatus {
        auto handle = std::make_unique<NleAudioEngineHandle>();
        handle->audio = std::make_unique<nle::audio::AudioEngine>(
            sample_rate, channels, ring_capacity_frames
        );
        handle->embedded_midi.ptr = handle->audio->midi_engine();
        *out_handle = handle.release();
        return NLE_OK;
    });
}

void nle_audio_destroy(NleAudioEngineHandle* handle) {
    delete handle;
}

uint64_t nle_audio_clock_samples(const NleAudioEngineHandle* handle) {
    if (!handle || !handle->audio) {
        return 0;
    }
    return handle->audio->clock_samples();
}

double nle_audio_clock_seconds(const NleAudioEngineHandle* handle) {
    if (!handle || !handle->audio) {
        return 0.0;
    }
    return handle->audio->clock_seconds();
}

void nle_audio_clock_reset(NleAudioEngineHandle* handle, uint64_t sample_pos) {
    if (!handle || !handle->audio) {
        return;
    }
    handle->audio->reset_clock(sample_pos);
}

NleStatus nle_audio_set_dsp(NleAudioEngineHandle* handle, const NleDspParams* params) {
    if (!handle || !handle->audio || !params) {
        return NLE_ERR_INVALID_ARG;
    }
    return handle->audio->set_dsp(*params);
}

NleStatus nle_audio_set_dsp_chain(NleAudioEngineHandle* handle, const NleDspChainParams* params) {
    if (!handle || !handle->audio || !params) {
        return NLE_ERR_INVALID_ARG;
    }
    return handle->audio->set_dsp_chain(*params);
}

NleStatus nle_audio_get_meter_levels(
    const NleAudioEngineHandle* handle,
    NleAudioMeterLevels* out_levels
) {
    if (!handle || !handle->audio || !out_levels) {
        return NLE_ERR_INVALID_ARG;
    }
    handle->audio->get_meter_levels(*out_levels);
    return NLE_OK;
}

NleStatus nle_audio_mix_tracks(
    const NleAudioMixTrack* tracks,
    size_t track_count,
    float* out_interleaved_stereo,
    size_t frame_count
) {
    return nle::audio::AudioEngine::mix_tracks(tracks, track_count, out_interleaved_stereo, frame_count);
}

NleStatus nle_audio_push_pcm(
    NleAudioEngineHandle* handle,
    const float* interleaved_pcm,
    size_t frame_count,
    size_t* out_written
) {
    if (!handle || !handle->audio || !interleaved_pcm || !out_written) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_written = handle->audio->push_pcm(interleaved_pcm, frame_count);
    return NLE_OK;
}

NleStatus nle_audio_render_mix(
    NleAudioEngineHandle* handle,
    float* out_interleaved_pcm,
    size_t frame_count
) {
    if (!handle || !handle->audio || !out_interleaved_pcm) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->audio->render_mix_external(out_interleaved_pcm, frame_count);
    });
}

uint32_t nle_audio_has_miniaudio(void) {
    return nle::audio::AudioEngine::has_miniaudio() ? 1u : 0u;
}

NleStatus nle_audio_device_start(NleAudioEngineHandle* handle) {
    if (!handle || !handle->audio) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->audio->start_device();
    });
}

void nle_audio_device_stop(NleAudioEngineHandle* handle) {
    if (!handle || !handle->audio) {
        return;
    }
    (void)ffi_guard([&]() -> NleStatus {
        handle->audio->stop_device();
        return NLE_OK;
    });
}

uint32_t nle_audio_device_is_running(const NleAudioEngineHandle* handle) {
    if (!handle || !handle->audio) {
        return 0u;
    }
    return handle->audio->is_device_running() ? 1u : 0u;
}

NleStatus nle_audio_compute_peaks(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    size_t frames_per_bin,
    NlePeakBin* out_bins,
    size_t max_bins,
    size_t* out_bin_count
) {
    if (!out_bin_count) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_bin_count = 0;
    return nle::audio::AudioEngine::compute_peaks(
        interleaved_pcm,
        frame_count,
        channels,
        frames_per_bin,
        out_bins,
        max_bins,
        *out_bin_count
    );
}

NleStatus nle_lut_load_cube_memory(
    const char* cube_text,
    size_t text_len,
    NleLutHandle** out_lut
) {
    if (!cube_text || text_len == 0 || !out_lut) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_lut = nullptr;
    return ffi_guard([&]() -> NleStatus {
        auto handle = std::make_unique<NleLutHandle>();
        const NleStatus st = nle::processing::Lut3D::parse_cube(
            std::string_view(cube_text, text_len), handle->lut
        );
        if (st != NLE_OK) {
            return st;
        }
        *out_lut = handle.release();
        return NLE_OK;
    });
}

void nle_lut_destroy(NleLutHandle* lut) {
    delete lut;
}

uint32_t nle_lut_grid_size(const NleLutHandle* lut) {
    if (!lut) {
        return 0;
    }
    return lut->lut.size();
}

NleStatus nle_lut_apply_rgba8_inplace(
    const NleLutHandle* lut,
    uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    float intensity
) {
    if (!lut) {
        return NLE_ERR_INVALID_ARG;
    }
    return lut->lut.apply_rgba8_inplace(rgba, width, height, intensity);
}

NleStatus nle_proc_nv12_to_rgba8(
    const uint8_t* y_plane,
    uint32_t y_stride,
    const uint8_t* uv_plane,
    uint32_t uv_stride,
    uint32_t width,
    uint32_t height,
    uint8_t* out_rgba,
    uint32_t out_stride
) {
    return nle::processing::nv12_to_rgba8_bt709(
        y_plane, y_stride, uv_plane, uv_stride, width, height, out_rgba, out_stride
    );
}

NleStatus nle_proc_rasterize_polygon_mask(
    const NleVec2* vertices,
    size_t vertex_count,
    uint32_t width,
    uint32_t height,
    uint8_t* out_alpha_mask
) {
    return ffi_guard([&]() -> NleStatus {
        return nle::processing::rasterize_polygon_mask(
            vertices, vertex_count, width, height, out_alpha_mask
        );
    });
}

NleStatus nle_proc_apply_hsl_secondary_rgba8(
    const NleHslSecondaryParams* params,
    uint8_t* rgba,
    uint32_t width,
    uint32_t height
) {
    if (!params) {
        return NLE_ERR_INVALID_ARG;
    }
    return nle::processing::apply_hsl_secondary_rgba8(*params, rgba, width, height);
}

NleStatus nle_proc_rasterize_bezier_mask(
    const NleBezierVertex* vertices,
    size_t vertex_count,
    uint32_t width,
    uint32_t height,
    float feather_px,
    uint32_t invert,
    uint8_t* out_alpha_mask
) {
    return ffi_guard([&]() -> NleStatus {
        return nle::processing::rasterize_bezier_mask(
            vertices, vertex_count, width, height, feather_px, invert != 0, out_alpha_mask
        );
    });
}

NleStatus nle_proc_apply_mask_rgba8(
    uint8_t* rgba,
    const uint8_t* alpha_mask,
    uint32_t width,
    uint32_t height
) {
    return nle::processing::apply_mask_rgba8(rgba, alpha_mask, width, height);
}

NleStatus nle_proc_track_patch_rgba8(
    const uint8_t* prev_rgba,
    const uint8_t* curr_rgba,
    uint32_t width,
    uint32_t height,
    NleVec2 prev_center,
    uint32_t patch_radius_px,
    uint32_t search_radius_px,
    NleVec2* out_next_center,
    float* out_confidence
) {
    if (!out_next_center || !out_confidence) {
        return NLE_ERR_INVALID_ARG;
    }
    return nle::processing::track_patch_rgba8(
        prev_rgba,
        curr_rgba,
        width,
        height,
        prev_center,
        patch_radius_px,
        search_radius_px,
        *out_next_center,
        *out_confidence
    );
}

uint32_t nle_subtitle_has_whisper(void) {
    return nle::processing::has_whisper() ? 1u : 0u;
}

NleStatus nle_subtitle_transcribe_pcm(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    const char* model_path_utf8,
    NleSubtitleCue* out_cues,
    size_t max_cues,
    size_t* out_cue_count
) {
    if (!out_cue_count) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return nle::processing::transcribe_pcm_subtitles(
            interleaved_pcm,
            frame_count,
            sample_rate,
            channels,
            model_path_utf8,
            out_cues,
            max_cues,
            *out_cue_count
        );
    });
}

uint32_t nle_matting_has_onnxruntime(void) {
    return nle::processing::has_onnxruntime() ? 1u : 0u;
}

NleStatus nle_proc_smart_matte_rgba8(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    const char* model_path_utf8,
    const NleSmartMatteParams* params,
    uint8_t* out_alpha_mask
) {
    if (!params) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return nle::processing::compute_smart_matte_rgba8(
            rgba, width, height, model_path_utf8, *params, out_alpha_mask
        );
    });
}

NleStatus nle_vst3_scan_directory(
    const char* dir_utf8,
    NleVst3PluginInfo* out_plugins,
    size_t max_plugins,
    size_t* out_count
) {
    if (!out_count) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return nle::audio::Vst3PluginInstance::scan_directory(
            dir_utf8, out_plugins, max_plugins, *out_count
        );
    });
}

NleStatus nle_vst3_load_plugin(
    const char* plugin_path_utf8,
    NleVst3PluginHandle** out_handle
) {
    if (!out_handle) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_handle = nullptr;
    return ffi_guard([&]() -> NleStatus {
        auto h = std::make_unique<NleVst3PluginHandle>();
        const NleStatus st = nle::audio::Vst3PluginInstance::load(plugin_path_utf8, h->plugin);
        if (st != NLE_OK) {
            return st;
        }
        *out_handle = h.release();
        return NLE_OK;
    });
}

void nle_vst3_unload_plugin(NleVst3PluginHandle* handle) {
    delete handle;
}

uint32_t nle_vst3_param_count(const NleVst3PluginHandle* handle) {
    if (!handle || !handle->plugin) {
        return 0;
    }
    return handle->plugin->param_count();
}

NleStatus nle_vst3_set_param(NleVst3PluginHandle* handle, uint32_t index, float normalized_value) {
    if (!handle || !handle->plugin) {
        return NLE_ERR_INVALID_ARG;
    }
    return handle->plugin->set_param(index, normalized_value);
}

NleStatus nle_vst3_get_param(const NleVst3PluginHandle* handle, uint32_t index, float* out_value) {
    if (!handle || !handle->plugin || !out_value) {
        return NLE_ERR_INVALID_ARG;
    }
    return handle->plugin->get_param(index, *out_value);
}

NleStatus nle_vst3_process_stereo(
    NleVst3PluginHandle* handle,
    float* interleaved_stereo,
    size_t frame_count
) {
    if (!handle || !handle->plugin) {
        return NLE_ERR_INVALID_ARG;
    }
    return handle->plugin->process_stereo(interleaved_stereo, frame_count);
}

NleStatus nle_vst3_process_midi_stereo(
    NleVst3PluginHandle* handle,
    const NleMidiRealtimeEvent* events,
    size_t event_count,
    float* interleaved_stereo,
    size_t frame_count,
    uint32_t sample_rate
) {
    if (!handle || !handle->plugin) {
        return NLE_ERR_INVALID_ARG;
    }
    return handle->plugin->process_midi_stereo(events, event_count, interleaved_stereo, frame_count, sample_rate);
}

/* ==================== Timeline Evaluation, Tempo Map & PNG/Base64 ==================== */

float nle_eval_cubic_bezier(float x1, float y1, float x2, float y2, float t) {
    return nle::eval::evaluate_cubic_bezier(x1, y1, x2, y2, t);
}

NleStatus nle_eval_midi_tick_to_seconds(
    const NleTempoChange* changes,
    size_t change_count,
    int64_t midi_tick,
    double* out_seconds
) {
    if (!out_seconds) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::eval::TempoMap tm(changes, change_count);
        *out_seconds = tm.midi_tick_to_seconds(midi_tick);
        return NLE_OK;
    });
}

NleStatus nle_eval_midi_tick_to_sample(
    const NleTempoChange* changes,
    size_t change_count,
    int64_t midi_tick,
    uint32_t sample_rate,
    int64_t* out_sample
) {
    if (!out_sample || sample_rate == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::eval::TempoMap tm(changes, change_count);
        *out_sample = tm.midi_tick_to_sample(midi_tick, sample_rate);
        return NLE_OK;
    });
}

NleStatus nle_eval_sample_to_midi_tick(
    const NleTempoChange* changes,
    size_t change_count,
    int64_t sample_index,
    uint32_t sample_rate,
    int64_t* out_midi_tick
) {
    if (!out_midi_tick || sample_rate == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::eval::TempoMap tm(changes, change_count);
        *out_midi_tick = tm.sample_to_midi_tick(sample_index, sample_rate);
        return NLE_OK;
    });
}

uint32_t nle_proc_has_stb_image_write(void) {
    return nle::processing::has_stb_image_write() ? 1u : 0u;
}

NleStatus nle_proc_encode_rgba8_to_png(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    uint8_t* out_buf,
    size_t out_cap,
    size_t* out_len
) {
    if (!out_len) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_len = 0;
    return ffi_guard([&]() -> NleStatus {
        std::vector<uint8_t> png;
        const NleStatus st = nle::processing::encode_rgba8_to_png(rgba, width, height, png);
        if (st != NLE_OK) {
            return st;
        }
        *out_len = png.size();
        if (!out_buf || out_cap < png.size()) {
            return NLE_ERR_OUT_OF_MEMORY;
        }
        std::memcpy(out_buf, png.data(), png.size());
        return NLE_OK;
    });
}

NleStatus nle_proc_encode_rgba8_to_base64_png(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    char* out_ascii,
    size_t out_cap,
    size_t* out_len
) {
    if (!out_len) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_len = 0;
    return ffi_guard([&]() -> NleStatus {
        std::string b64;
        const NleStatus st = nle::processing::encode_rgba8_to_base64_png(rgba, width, height, b64);
        if (st != NLE_OK) {
            return st;
        }
        *out_len = b64.size();
        if (!out_ascii || out_cap < b64.size() + 1) {
            return NLE_ERR_OUT_OF_MEMORY;
        }
        std::memcpy(out_ascii, b64.data(), b64.size());
        out_ascii[b64.size()] = '\0';
        return NLE_OK;
    });
}

NleStatus nle_media_export_video_audio(
    NleEngineHandle* handle,
    const char* output_path_utf8,
    const NleMediaExportConfig* config,
    const uint8_t* const* video_frames_rgba8,
    size_t video_frame_count,
    const float* interleaved_audio_pcm,
    size_t audio_frame_count
) {
    if (!handle || !handle->media || !output_path_utf8 || !config) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->media->export_video_audio(
            output_path_utf8,
            *config,
            video_frames_rgba8,
            video_frame_count,
            interleaved_audio_pcm,
            audio_frame_count
        );
    });
}

/* ==================== Phase 5: MIDI Engine ==================== */

uint32_t nle_midi_has_tsf(void) {
    return nle::midi::SoundFontSynth::has_tsf() ? 1u : 0u;
}

NleStatus nle_midi_create(uint32_t sample_rate, NleMidiEngineHandle** out_handle) {
    if (!out_handle || sample_rate == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_handle = nullptr;
    return ffi_guard([&]() -> NleStatus {
        auto h = std::make_unique<NleMidiEngineHandle>();
        h->owned = std::make_unique<nle::midi::MidiEngine>(sample_rate);
        h->ptr = h->owned.get();
        *out_handle = h.release();
        return NLE_OK;
    });
}

void nle_midi_destroy(NleMidiEngineHandle* handle) {
    if (handle && handle->owned) {
        delete handle;
    }
}

NleMidiEngineHandle* nle_audio_get_midi_engine(NleAudioEngineHandle* audio_handle) {
    if (!audio_handle || !audio_handle->embedded_midi.ptr) {
        return nullptr;
    }
    return &audio_handle->embedded_midi;
}

NleStatus nle_midi_set_synth_mode(NleMidiEngineHandle* handle, NleMidiSynthMode mode) {
    if (!handle || !handle->ptr) {
        return NLE_ERR_INVALID_ARG;
    }
    handle->ptr->set_synth_mode(mode);
    return NLE_OK;
}

NleMidiSynthMode nle_midi_get_synth_mode(const NleMidiEngineHandle* handle) {
    if (!handle || !handle->ptr) {
        return NLE_MIDI_SYNTH_POLYSYNTH;
    }
    return handle->ptr->synth_mode();
}

NleStatus nle_midi_set_polysynth_params(NleMidiEngineHandle* handle, const NlePolySynthParams* params) {
    if (!handle || !handle->ptr || !params) {
        return NLE_ERR_INVALID_ARG;
    }
    handle->ptr->set_polysynth_params(*params);
    return NLE_OK;
}

NleStatus nle_midi_get_polysynth_params(const NleMidiEngineHandle* handle, NlePolySynthParams* out_params) {
    if (!handle || !handle->ptr || !out_params) {
        return NLE_ERR_INVALID_ARG;
    }
    handle->ptr->get_polysynth_params(*out_params);
    return NLE_OK;
}

NleStatus nle_midi_load_soundfont(NleMidiEngineHandle* handle, const char* sf2_path_utf8) {
    if (!handle || !handle->ptr) {
        return NLE_ERR_INVALID_ARG;
    }
    return handle->ptr->load_soundfont(sf2_path_utf8);
}

uint32_t nle_midi_is_soundfont_loaded(const NleMidiEngineHandle* handle) {
    if (!handle || !handle->ptr) {
        return 0u;
    }
    return handle->ptr->is_soundfont_loaded() ? 1u : 0u;
}

NleStatus nle_midi_set_soundfont_preset(NleMidiEngineHandle* handle, uint8_t channel, uint32_t preset_index) {
    if (!handle || !handle->ptr) {
        return NLE_ERR_INVALID_ARG;
    }
    handle->ptr->set_soundfont_preset(channel, preset_index);
    return NLE_OK;
}

NleStatus nle_midi_set_metronome(
    NleMidiEngineHandle* handle,
    uint32_t enabled,
    double bpm,
    uint32_t numerator,
    float gain
) {
    if (!handle || !handle->ptr) {
        return NLE_ERR_INVALID_ARG;
    }
    handle->ptr->set_metronome(enabled != 0, bpm, numerator, gain);
    return NLE_OK;
}

NleStatus nle_midi_set_transport_playing(NleMidiEngineHandle* handle, uint32_t playing) {
    if (!handle || !handle->ptr) {
        return NLE_ERR_INVALID_ARG;
    }
    handle->ptr->set_transport_playing(playing != 0);
    return NLE_OK;
}

NleStatus nle_midi_send_realtime_event(NleMidiEngineHandle* handle, const NleMidiRealtimeEvent* ev) {
    if (!handle || !handle->ptr || !ev) {
        return NLE_ERR_INVALID_ARG;
    }
    return handle->ptr->enqueue_realtime_event(*ev) ? NLE_OK : NLE_ERR_OUT_OF_MEMORY;
}

NleStatus nle_midi_note_on(NleMidiEngineHandle* handle, uint8_t channel, uint8_t pitch, uint8_t velocity) {
    if (!handle || !handle->ptr) {
        return NLE_ERR_INVALID_ARG;
    }
    return handle->ptr->enqueue_note_on(channel, pitch, velocity) ? NLE_OK : NLE_ERR_OUT_OF_MEMORY;
}

NleStatus nle_midi_note_off(NleMidiEngineHandle* handle, uint8_t channel, uint8_t pitch) {
    if (!handle || !handle->ptr) {
        return NLE_ERR_INVALID_ARG;
    }
    return handle->ptr->enqueue_note_off(channel, pitch) ? NLE_OK : NLE_ERR_OUT_OF_MEMORY;
}

NleStatus nle_midi_all_notes_off(NleMidiEngineHandle* handle) {
    if (!handle || !handle->ptr) {
        return NLE_ERR_INVALID_ARG;
    }
    handle->ptr->enqueue_all_notes_off();
    return NLE_OK;
}

NleStatus nle_midi_list_input_devices(
    NleMidiDeviceInfo* out_devices,
    size_t max_devices,
    size_t* out_count
) {
    if (!out_count) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return nle::midi::MidiEngine::list_input_devices(out_devices, max_devices, *out_count);
    });
}

NleStatus nle_midi_open_input_device(NleMidiEngineHandle* handle, uint32_t device_index) {
    if (!handle || !handle->ptr) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->ptr->open_input_device(device_index);
    });
}

void nle_midi_close_input_device(NleMidiEngineHandle* handle) {
    if (handle && handle->ptr) {
        handle->ptr->close_input_device();
    }
}

uint32_t nle_midi_is_input_device_open(const NleMidiEngineHandle* handle) {
    if (!handle || !handle->ptr) {
        return 0u;
    }
    return handle->ptr->is_input_device_open() ? 1u : 0u;
}

NleStatus nle_midi_poll_recorded_events(
    NleMidiEngineHandle* handle,
    NleMidiRealtimeEvent* out_events,
    size_t max_events,
    size_t* out_count
) {
    if (!handle || !handle->ptr || !out_events || !out_count) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_count = handle->ptr->poll_recorded_events(out_events, max_events);
    return NLE_OK;
}

NleStatus nle_midi_quantize_notes(
    NleMidiNote* notes,
    size_t note_count,
    int64_t grid_ticks,
    float strength
) {
    return nle::midi::MidiEngine::quantize_notes(notes, note_count, grid_ticks, strength);
}

NleStatus nle_midi_import_smf_file(
    const char* path_utf8,
    NleMidiNote* out_notes,
    size_t max_notes,
    size_t* out_note_count,
    NleTempoChange* out_tempos,
    size_t max_tempos,
    size_t* out_tempo_count,
    int64_t* out_duration_ticks
) {
    if (!out_note_count) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_note_count = 0;
    if (out_tempo_count) *out_tempo_count = 0;
    if (out_duration_ticks) *out_duration_ticks = 0;

    return ffi_guard([&]() -> NleStatus {
        nle::midi::SmfDocument doc;
        const NleStatus st = nle::midi::MidiEngine::parse_smf_file(path_utf8, doc);
        if (st != NLE_OK) {
            return st;
        }
        const size_t n_copy = (out_notes && max_notes > 0) ? std::min(doc.notes.size(), max_notes) : 0;
        if (n_copy > 0) {
            std::memcpy(out_notes, doc.notes.data(), n_copy * sizeof(NleMidiNote));
        }
        *out_note_count = n_copy;

        if (out_tempo_count) {
            const size_t t_copy = (out_tempos && max_tempos > 0) ? std::min(doc.tempo_changes.size(), max_tempos) : 0;
            if (t_copy > 0) {
                std::memcpy(out_tempos, doc.tempo_changes.data(), t_copy * sizeof(NleTempoChange));
            }
            *out_tempo_count = t_copy;
        }
        if (out_duration_ticks) {
            *out_duration_ticks = doc.duration_ticks;
        }
        return NLE_OK;
    });
}

NleStatus nle_midi_export_smf_file(
    const char* path_utf8,
    const NleMidiNote* notes,
    size_t note_count,
    const NleMidiCcEvent* cc_events,
    size_t cc_count,
    const NleTempoChange* tempo_changes,
    size_t tempo_count
) {
    return ffi_guard([&]() -> NleStatus {
        nle::midi::SmfDocument doc;
        if (notes && note_count > 0) {
            doc.notes.assign(notes, notes + note_count);
        }
        if (cc_events && cc_count > 0) {
            doc.cc_events.assign(cc_events, cc_events + cc_count);
        }
        if (tempo_changes && tempo_count > 0) {
            doc.tempo_changes.assign(tempo_changes, tempo_changes + tempo_count);
        }
        return nle::midi::MidiEngine::export_smf_file(path_utf8, doc);
    });
}

NleStatus nle_midi_render_clip_pcm(
    NleMidiEngineHandle* handle,
    const NleMidiNote* notes,
    size_t note_count,
    const NleMidiCcEvent* cc_events,
    size_t cc_count,
    const NleMidiPitchBendEvent* bend_events,
    size_t bend_count,
    const NleTempoChange* tempo_changes,
    size_t tempo_count,
    NleVst3PluginHandle* vsti_optional,
    float* out_interleaved_stereo,
    size_t frame_count
) {
    if (!handle || !handle->ptr) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->ptr->render_clip_pcm(
            notes, note_count,
            cc_events, cc_count,
            bend_events, bend_count,
            tempo_changes, tempo_count,
            vsti_optional ? vsti_optional->plugin.get() : nullptr,
            out_interleaved_stereo,
            frame_count
        );
    });
}

NleStatus nle_midi_bounce_clip_wav(
    NleMidiEngineHandle* handle,
    const NleMidiNote* notes,
    size_t note_count,
    const NleMidiCcEvent* cc_events,
    size_t cc_count,
    const NleMidiPitchBendEvent* bend_events,
    size_t bend_count,
    const NleTempoChange* tempo_changes,
    size_t tempo_count,
    NleVst3PluginHandle* vsti_optional,
    size_t frame_count,
    const char* output_wav_path_utf8
) {
    if (!handle || !handle->ptr) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->ptr->bounce_clip_to_wav(
            notes, note_count,
            cc_events, cc_count,
            bend_events, bend_count,
            tempo_changes, tempo_count,
            vsti_optional ? vsti_optional->plugin.get() : nullptr,
            frame_count,
            output_wav_path_utf8
        );
    });
}

/* ==================== Phase 6.1: AU Spectral & EBU R128 LUFS ==================== */

uint32_t nle_audio_has_pocketfft(void) {
    return nle::audio::has_pocketfft() ? 1u : 0u;
}

NleStatus nle_audio_render_spectrogram_rgba8(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    uint32_t hop_size,
    uint32_t out_width,
    uint32_t out_height,
    uint8_t* out_rgba
) {
    return ffi_guard([&]() -> NleStatus {
        return nle::audio::render_spectrogram_rgba8(
            interleaved_pcm, frame_count, channels, fft_size, hop_size, out_width, out_height, out_rgba
        );
    });
}

NleStatus nle_audio_capture_noise_print(
    const float* noise_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    float* out_profile,
    size_t profile_len
) {
    return ffi_guard([&]() -> NleStatus {
        return nle::audio::capture_noise_print(
            noise_pcm, frame_count, channels, fft_size, out_profile, profile_len
        );
    });
}

NleStatus nle_audio_spectral_denoise(
    const float* in_pcm,
    float* out_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t fft_size,
    const float* noise_profile,
    size_t profile_len,
    float reduction_strength
) {
    return ffi_guard([&]() -> NleStatus {
        return nle::audio::spectral_denoise_with_print(
            in_pcm, out_pcm, frame_count, channels, fft_size, noise_profile, profile_len, reduction_strength
        );
    });
}

NleStatus nle_audio_spectral_attenuate_region(
    const float* in_pcm,
    float* out_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    uint32_t fft_size,
    const NleSpectralRegion* region
) {
    if (!region) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return nle::audio::spectral_attenuate_region(
            in_pcm, out_pcm, frame_count, sample_rate, channels, fft_size, *region
        );
    });
}

NleStatus nle_audio_measure_loudness(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    NleLoudnessMetrics* out_metrics
) {
    if (!out_metrics) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return nle::audio::measure_ebu_r128_loudness(
            interleaved_pcm, frame_count, sample_rate, channels, *out_metrics
        );
    });
}

/* ==================== Phase 6.2: PS Sparse Tile Raster Engine ==================== */

NleStatus nle_raster_create(uint32_t width, uint32_t height, NleRasterDocHandle** out_handle) {
    if (!out_handle || width < 16 || height < 16) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_handle = nullptr;
    return ffi_guard([&]() -> NleStatus {
        auto h = std::make_unique<NleRasterDocHandle>();
        h->doc = std::make_unique<nle::raster::RasterDocument>(width, height);
        *out_handle = h.release();
        return NLE_OK;
    });
}

void nle_raster_destroy(NleRasterDocHandle* handle) {
    delete handle;
}

uint32_t nle_raster_width(const NleRasterDocHandle* handle) {
    return (handle && handle->doc) ? handle->doc->width() : 0u;
}

uint32_t nle_raster_height(const NleRasterDocHandle* handle) {
    return (handle && handle->doc) ? handle->doc->height() : 0u;
}

size_t nle_raster_layer_count(const NleRasterDocHandle* handle) {
    return (handle && handle->doc) ? handle->doc->layer_count() : 0u;
}

size_t nle_raster_allocated_tiles(const NleRasterDocHandle* handle) {
    return (handle && handle->doc) ? handle->doc->allocated_tile_count() : 0u;
}

NleStatus nle_raster_add_layer(
    NleRasterDocHandle* handle,
    const char* name_utf8,
    uint32_t* out_layer_index
) {
    if (!handle || !handle->doc) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        const uint32_t idx = handle->doc->add_layer(name_utf8 ? std::string(name_utf8) : std::string());
        if (out_layer_index) {
            *out_layer_index = idx;
        }
        return NLE_OK;
    });
}

NleStatus nle_raster_remove_layer(NleRasterDocHandle* handle, uint32_t layer_index) {
    if (!handle || !handle->doc) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->remove_layer(layer_index);
    });
}

NleStatus nle_raster_set_layer_props(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint32_t visible,
    float opacity,
    NleRasterBlendMode blend_mode
) {
    if (!handle || !handle->doc) {
        return NLE_ERR_INVALID_ARG;
    }
    return handle->doc->set_layer_props(layer_index, visible != 0, opacity, blend_mode);
}

NleStatus nle_raster_get_layer_info(
    const NleRasterDocHandle* handle,
    uint32_t layer_index,
    NleRasterLayerInfo* out_info
) {
    if (!handle || !handle->doc || !out_info) {
        return NLE_ERR_INVALID_ARG;
    }
    return handle->doc->get_layer_info(layer_index, *out_info);
}

NleStatus nle_raster_fill_layer_solid(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint8_t r,
    uint8_t g,
    uint8_t b,
    uint8_t a
) {
    if (!handle || !handle->doc) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->fill_layer_solid(layer_index, r, g, b, a);
    });
}

NleStatus nle_raster_paint_stroke(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    const NleBrushStroke* stroke
) {
    if (!handle || !handle->doc || !stroke) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->paint_stroke(layer_index, *stroke);
    });
}

uint32_t nle_raster_undo(NleRasterDocHandle* handle) {
    return (handle && handle->doc && handle->doc->undo()) ? 1u : 0u;
}

uint32_t nle_raster_redo(NleRasterDocHandle* handle) {
    return (handle && handle->doc && handle->doc->redo()) ? 1u : 0u;
}

NleStatus nle_raster_composite(NleRasterDocHandle* handle) {
    if (!handle || !handle->doc) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->composite();
    });
}

const uint8_t* nle_raster_composite_data(const NleRasterDocHandle* handle) {
    return (handle && handle->doc) ? handle->doc->composite_rgba_data() : nullptr;
}

size_t nle_raster_composite_len(const NleRasterDocHandle* handle) {
    return (handle && handle->doc) ? handle->doc->composite_rgba_len() : 0u;
}

NleStatus nle_raster_export_png(NleRasterDocHandle* handle, const char* output_png_path_utf8) {
    if (!handle || !handle->doc) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->export_png(output_png_path_utf8);
    });
}

NleStatus nle_raster_export_psd(NleRasterDocHandle* handle, const char* output_psd_path_utf8) {
    if (!handle || !handle->doc) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->export_psd(output_psd_path_utf8);
    });
}

NleStatus nle_raster_import_psd(const char* input_psd_path_utf8, NleRasterDocHandle** out_handle) {
    if (!out_handle) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_handle = nullptr;
    return ffi_guard([&]() -> NleStatus {
        auto h = std::make_unique<NleRasterDocHandle>();
        const NleStatus st = nle::raster::RasterDocument::import_psd(input_psd_path_utf8, h->doc);
        if (st != NLE_OK) {
            return st;
        }
        *out_handle = h.release();
        return NLE_OK;
    });
}

uint32_t nle_raster_has_stb_image(void) {
    return nle::raster::RasterDocument::has_stb_image() ? 1u : 0u;
}

NleStatus nle_raster_import_image(const char* input_path_utf8, NleRasterDocHandle** out_handle) {
    if (!out_handle) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_handle = nullptr;
    return ffi_guard([&]() -> NleStatus {
        auto h = std::make_unique<NleRasterDocHandle>();
        const NleStatus st = nle::raster::RasterDocument::import_image(input_path_utf8, h->doc);
        if (st != NLE_OK) {
            return st;
        }
        *out_handle = h.release();
        return NLE_OK;
    });
}

NleStatus nle_raster_adjust_layer_color(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    float brightness,
    float contrast,
    float saturation
) {
    if (!handle || !handle->doc) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->adjust_layer_color(layer_index, brightness, contrast, saturation);
    });
}

NleStatus nle_raster_move_layer(
    NleRasterDocHandle* handle,
    uint32_t from_index,
    uint32_t to_index
) {
    if (!handle || !handle->doc) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->move_layer(from_index, to_index);
    });
}

NleStatus nle_raster_duplicate_layer(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint32_t* out_new_index
) {
    if (!handle || !handle->doc || !out_new_index) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->duplicate_layer(layer_index, *out_new_index);
    });
}

NleStatus nle_raster_fill_rect(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint32_t x,
    uint32_t y,
    uint32_t width,
    uint32_t height,
    uint8_t r,
    uint8_t g,
    uint8_t b,
    uint8_t a
) {
    if (!handle || !handle->doc) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->fill_rect(layer_index, x, y, width, height, r, g, b, a);
    });
}

NleStatus nle_audio_decode_wav_file(
    const char* input_wav_path_utf8,
    float* out_interleaved_stereo,
    size_t max_frames,
    size_t* out_frames_read,
    uint32_t* out_sample_rate
) {
    if (!out_frames_read || !out_sample_rate) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return nle::audio::decode_wav_file_stereo_f32(
            input_wav_path_utf8,
            out_interleaved_stereo,
            max_frames,
            *out_frames_read,
            *out_sample_rate);
    });
}

NleStatus nle_audio_export_wav_file(
    const char* output_wav_path_utf8,
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels
) {
    return ffi_guard([&]() -> NleStatus {
        return nle::audio::export_wav_file_f32(
            output_wav_path_utf8,
            interleaved_pcm,
            frame_count,
            sample_rate,
            channels);
    });
}

NleStatus nle_apply_color_grade_rgba8(
    const NleColorGradeParams* params,
    uint8_t* rgba,
    uint32_t width,
    uint32_t height
) {
    if (!params) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return nle::processing::apply_color_grade_rgba8(*params, rgba, width, height);
    });
}

NleStatus nle_composite_overlay_rgba8(
    uint8_t* dst_rgba,
    uint32_t dst_width,
    uint32_t dst_height,
    const uint8_t* src_rgba,
    uint32_t src_width,
    uint32_t src_height,
    float opacity
) {
    return ffi_guard([&]() -> NleStatus {
        return nle::processing::composite_overlay_rgba8(
            dst_rgba, dst_width, dst_height, src_rgba, src_width, src_height, opacity);
    });
}

/* ==================== Wave-3: Media Encoder Batch Transcoding Queue ==================== */

NleStatus nle_encoder_probe_capabilities(NleEncoderCapabilities* out_caps) {
    if (!out_caps) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return nle::encoder::probe_capabilities(*out_caps);
    });
}

NleStatus nle_encoder_queue_create(uint32_t max_concurrency, NleEncoderQueueHandle** out_handle) {
    if (!out_handle) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_handle = nullptr;
    return ffi_guard([&]() -> NleStatus {
        auto h = std::make_unique<NleEncoderQueueHandle>();
        h->queue = std::make_unique<nle::encoder::EncoderQueue>(max_concurrency);
        *out_handle = h.release();
        return NLE_OK;
    });
}

void nle_encoder_queue_destroy(NleEncoderQueueHandle* handle) {
    delete handle;
}

NleStatus nle_encoder_queue_set_concurrency(NleEncoderQueueHandle* handle, uint32_t max_concurrency) {
    if (!handle || !handle->queue) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->queue->set_concurrency(max_concurrency);
    });
}

NleStatus nle_encoder_queue_submit(
    NleEncoderQueueHandle* handle,
    const NleEncoderJobConfig* config,
    uint64_t* out_job_id
) {
    if (!handle || !handle->queue || !config || !out_job_id) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->queue->submit(*config, *out_job_id);
    });
}

NleStatus nle_encoder_queue_submit_frames(
    NleEncoderQueueHandle* handle,
    const NleEncoderJobConfig* config,
    const uint8_t* const* rgba_frames,
    uint32_t frame_count,
    uint32_t src_width,
    uint32_t src_height,
    const float* interleaved_stereo_pcm,
    size_t audio_frames,
    uint64_t* out_job_id
) {
    if (!handle || !handle->queue || !config || !out_job_id) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->queue->submit_frames(
            *config,
            rgba_frames,
            frame_count,
            src_width,
            src_height,
            interleaved_stereo_pcm,
            audio_frames,
            *out_job_id);
    });
}

NleStatus nle_encoder_queue_start(NleEncoderQueueHandle* handle) {
    if (!handle || !handle->queue) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus { return handle->queue->start(); });
}

NleStatus nle_encoder_queue_pause_all(NleEncoderQueueHandle* handle) {
    if (!handle || !handle->queue) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus { return handle->queue->pause_all(); });
}

NleStatus nle_encoder_queue_resume_all(NleEncoderQueueHandle* handle) {
    if (!handle || !handle->queue) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus { return handle->queue->resume_all(); });
}

NleStatus nle_encoder_queue_pause_job(NleEncoderQueueHandle* handle, uint64_t job_id) {
    if (!handle || !handle->queue) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus { return handle->queue->pause_job(job_id); });
}

NleStatus nle_encoder_queue_resume_job(NleEncoderQueueHandle* handle, uint64_t job_id) {
    if (!handle || !handle->queue) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus { return handle->queue->resume_job(job_id); });
}

NleStatus nle_encoder_queue_cancel_job(NleEncoderQueueHandle* handle, uint64_t job_id) {
    if (!handle || !handle->queue) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus { return handle->queue->cancel_job(job_id); });
}

NleStatus nle_encoder_queue_retry_job(NleEncoderQueueHandle* handle, uint64_t job_id) {
    if (!handle || !handle->queue) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus { return handle->queue->retry_job(job_id); });
}

NleStatus nle_encoder_queue_move_job(
    NleEncoderQueueHandle* handle,
    uint64_t job_id,
    uint32_t target_index
) {
    if (!handle || !handle->queue) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus { return handle->queue->move_job(job_id, target_index); });
}

NleStatus nle_encoder_queue_clear_finished(NleEncoderQueueHandle* handle) {
    if (!handle || !handle->queue) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus { return handle->queue->clear_finished(); });
}

NleStatus nle_encoder_queue_get_job_telemetry(
    const NleEncoderQueueHandle* handle,
    uint64_t job_id,
    NleEncoderJobTelemetry* out_tel
) {
    if (!handle || !handle->queue || !out_tel) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus { return handle->queue->get_job_telemetry(job_id, *out_tel); });
}

NleStatus nle_encoder_queue_snapshot(
    const NleEncoderQueueHandle* handle,
    NleEncoderJobTelemetry* out_items,
    size_t max_items,
    size_t* out_count
) {
    if (!handle || !handle->queue || !out_count || (max_items > 0 && !out_items)) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return handle->queue->snapshot(out_items, max_items, *out_count);
    });
}

/* ==================== S16: Adobe Creative Suite Bidirectional Interop ==================== */

uint32_t nle_interop_has_pugixml(void) {
    return nle::interop::has_pugixml() ? 1u : 0u;
}

uint32_t nle_interop_has_miniz(void) {
    return nle::interop::has_miniz() ? 1u : 0u;
}

NleStatus nle_interop_psd_import(
    const char* input_psd_path_utf8,
    NleRasterDocHandle** out_handle,
    char* report_json_buf,
    size_t report_json_cap
) {
    if (!input_psd_path_utf8 || !out_handle) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_handle = nullptr;
    return ffi_guard([&]() -> NleStatus {
        std::unique_ptr<nle::raster::RasterDocument> doc;
        nle::interop::InteropReport report;
        const NleStatus st = nle::interop::import_psd_file(input_psd_path_utf8, doc, report);
        if (report_json_buf && report_json_cap > 0) {
            (void)nle::interop::copy_string_to_c_buf(report.to_json(), report_json_buf, report_json_cap);
        }
        if (st != NLE_OK) {
            return st;
        }
        auto* h = new NleRasterDocHandle();
        h->doc = std::move(doc);
        *out_handle = h;
        return NLE_OK;
    });
}

NleStatus nle_interop_psd_export(
    NleRasterDocHandle* handle,
    const char* output_psd_path_utf8,
    char* report_json_buf,
    size_t report_json_cap
) {
    if (!handle || !handle->doc || !output_psd_path_utf8) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::interop::InteropReport report;
        const NleStatus st = nle::interop::export_psd_file(*handle->doc, output_psd_path_utf8, report);
        if (report_json_buf && report_json_cap > 0) {
            (void)nle::interop::copy_string_to_c_buf(report.to_json(), report_json_buf, report_json_cap);
        }
        return st;
    });
}

NleStatus nle_interop_fcp7_xml_import(
    const char* input_xml_path_utf8,
    char* timeline_json_buf,
    size_t timeline_json_cap,
    char* report_json_buf,
    size_t report_json_cap
) {
    if (!input_xml_path_utf8 || !timeline_json_buf || timeline_json_cap == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::interop::InteropTimeline tl;
        nle::interop::InteropReport report;
        const NleStatus st = nle::interop::import_fcp7_xml_file(input_xml_path_utf8, tl, report);
        if (report_json_buf && report_json_cap > 0) {
            (void)nle::interop::copy_string_to_c_buf(report.to_json(), report_json_buf, report_json_cap);
        }
        if (st != NLE_OK) return st;
        return nle::interop::copy_string_to_c_buf(tl.to_json(), timeline_json_buf, timeline_json_cap);
    });
}

NleStatus nle_interop_fcp7_xml_export(
    const char* timeline_json_utf8,
    const char* output_xml_path_utf8,
    char* report_json_buf,
    size_t report_json_cap
) {
    if (!timeline_json_utf8 || !output_xml_path_utf8) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::interop::InteropTimeline tl;
        nle::interop::InteropReport report;
        report.format = "fcp7_xml";
        report.direction = "export";
        if (!nle::interop::InteropTimeline::from_json(timeline_json_utf8, tl)) {
            report.ok = false;
            report.summary = "Invalid timeline JSON payload";
            if (report_json_buf && report_json_cap > 0) {
                (void)nle::interop::copy_string_to_c_buf(report.to_json(), report_json_buf, report_json_cap);
            }
            return NLE_ERR_PARSE;
        }
        const NleStatus st = nle::interop::export_fcp7_xml_file(tl, output_xml_path_utf8, report);
        if (report_json_buf && report_json_cap > 0) {
            (void)nle::interop::copy_string_to_c_buf(report.to_json(), report_json_buf, report_json_cap);
        }
        return st;
    });
}

NleStatus nle_interop_edl_import(
    const char* input_edl_path_utf8,
    char* timeline_json_buf,
    size_t timeline_json_cap,
    char* report_json_buf,
    size_t report_json_cap
) {
    if (!input_edl_path_utf8 || !timeline_json_buf || timeline_json_cap == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::interop::InteropTimeline tl;
        nle::interop::InteropReport report;
        const NleStatus st = nle::interop::import_edl_file(input_edl_path_utf8, tl, report);
        if (report_json_buf && report_json_cap > 0) {
            (void)nle::interop::copy_string_to_c_buf(report.to_json(), report_json_buf, report_json_cap);
        }
        if (st != NLE_OK) return st;
        return nle::interop::copy_string_to_c_buf(tl.to_json(), timeline_json_buf, timeline_json_cap);
    });
}

NleStatus nle_interop_edl_export(
    const char* timeline_json_utf8,
    const char* output_edl_path_utf8,
    char* report_json_buf,
    size_t report_json_cap
) {
    if (!timeline_json_utf8 || !output_edl_path_utf8) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::interop::InteropTimeline tl;
        nle::interop::InteropReport report;
        report.format = "edl";
        report.direction = "export";
        if (!nle::interop::InteropTimeline::from_json(timeline_json_utf8, tl)) {
            report.ok = false;
            report.summary = "Invalid timeline JSON payload";
            if (report_json_buf && report_json_cap > 0) {
                (void)nle::interop::copy_string_to_c_buf(report.to_json(), report_json_buf, report_json_cap);
            }
            return NLE_ERR_PARSE;
        }
        const NleStatus st = nle::interop::export_edl_file(tl, output_edl_path_utf8, report);
        if (report_json_buf && report_json_cap > 0) {
            (void)nle::interop::copy_string_to_c_buf(report.to_json(), report_json_buf, report_json_cap);
        }
        return st;
    });
}

NleStatus nle_interop_prproj_import(
    const char* input_prproj_path_utf8,
    char* timeline_json_buf,
    size_t timeline_json_cap,
    char* report_json_buf,
    size_t report_json_cap
) {
    if (!input_prproj_path_utf8 || !timeline_json_buf || timeline_json_cap == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::interop::InteropTimeline tl;
        nle::interop::InteropReport report;
        const NleStatus st = nle::interop::import_prproj_file(input_prproj_path_utf8, tl, report);
        if (report_json_buf && report_json_cap > 0) {
            (void)nle::interop::copy_string_to_c_buf(report.to_json(), report_json_buf, report_json_cap);
        }
        if (st != NLE_OK) return st;
        return nle::interop::copy_string_to_c_buf(tl.to_json(), timeline_json_buf, timeline_json_cap);
    });
}

NleStatus nle_interop_sesx_import(
    const char* input_sesx_path_utf8,
    char* session_json_buf,
    size_t session_json_cap,
    char* report_json_buf,
    size_t report_json_cap
) {
    if (!input_sesx_path_utf8 || !session_json_buf || session_json_cap == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::interop::InteropAudioSession sess;
        nle::interop::InteropReport report;
        const NleStatus st = nle::interop::import_sesx_file(input_sesx_path_utf8, sess, report);
        if (report_json_buf && report_json_cap > 0) {
            (void)nle::interop::copy_string_to_c_buf(report.to_json(), report_json_buf, report_json_cap);
        }
        if (st != NLE_OK) return st;
        return nle::interop::copy_string_to_c_buf(sess.to_json(), session_json_buf, session_json_cap);
    });
}

NleStatus nle_interop_sesx_export(
    const char* session_json_utf8,
    const char* output_sesx_path_utf8,
    char* report_json_buf,
    size_t report_json_cap
) {
    if (!session_json_utf8 || !output_sesx_path_utf8) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::interop::InteropAudioSession sess;
        nle::interop::InteropReport report;
        report.format = "sesx";
        report.direction = "export";
        if (!nle::interop::InteropAudioSession::from_json(session_json_utf8, sess)) {
            report.ok = false;
            report.summary = "Invalid audio session JSON payload";
            if (report_json_buf && report_json_cap > 0) {
                (void)nle::interop::copy_string_to_c_buf(report.to_json(), report_json_buf, report_json_cap);
            }
            return NLE_ERR_PARSE;
        }
        const NleStatus st = nle::interop::export_sesx_file(sess, output_sesx_path_utf8, report);
        if (report_json_buf && report_json_cap > 0) {
            (void)nle::interop::copy_string_to_c_buf(report.to_json(), report_json_buf, report_json_cap);
        }
        return st;
    });
}

NleStatus nle_interop_bwf_wav_export(
    const char* output_wav_path_utf8,
    const float* interleaved_stereo,
    size_t frame_count,
    uint32_t sample_rate,
    uint64_t time_reference_samples,
    const char* description_utf8
) {
    return ffi_guard([&]() -> NleStatus {
        return nle::interop::export_bwf_wav_file(
            output_wav_path_utf8,
            interleaved_stereo,
            frame_count,
            sample_rate,
            time_reference_samples,
            description_utf8
        );
    });
}

NleStatus nle_interop_epr_import(
    const char* input_epr_path_utf8,
    char* preset_json_buf,
    size_t preset_json_cap,
    char* report_json_buf,
    size_t report_json_cap
) {
    if (!input_epr_path_utf8 || !preset_json_buf || preset_json_cap == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        std::string preset_json;
        nle::interop::InteropReport report;
        const NleStatus st = nle::interop::import_epr_preset_file(input_epr_path_utf8, preset_json, report);
        if (report_json_buf && report_json_cap > 0) {
            (void)nle::interop::copy_string_to_c_buf(report.to_json(), report_json_buf, report_json_cap);
        }
        if (st != NLE_OK) return st;
        return nle::interop::copy_string_to_c_buf(preset_json, preset_json_buf, preset_json_cap);
    });
}

/* ==================== S_ps_01: Extended Sparse Tile & Non-Destructive Layer ABI ==================== */

NleStatus nle_raster_add_layer_ex(
    NleRasterDocHandle* handle,
    const char* name_utf8,
    NleRasterLayerKind kind,
    uint32_t parent_id,
    uint32_t* out_layer_index
) {
    if (!handle || !handle->doc || !out_layer_index) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->add_layer_ex(name_utf8 ? name_utf8 : "", kind, parent_id, *out_layer_index);
    });
}

NleStatus nle_raster_set_layer_ext(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint32_t visible,
    float opacity,
    float fill_opacity,
    NleRasterBlendMode blend_mode,
    uint32_t clip_to_below,
    uint32_t lock_transparent,
    uint32_t lock_position,
    uint32_t lock_all
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->set_layer_ext(
            layer_index,
            visible != 0,
            opacity,
            fill_opacity,
            blend_mode,
            clip_to_below != 0,
            lock_transparent != 0,
            lock_position != 0,
            lock_all != 0
        );
    });
}

NleStatus nle_raster_get_layer_ext_info(
    const NleRasterDocHandle* handle,
    uint32_t layer_index,
    NleRasterLayerExtInfo* out_info
) {
    if (!handle || !handle->doc || !out_info) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->get_layer_ext_info(layer_index, *out_info);
    });
}

NleStatus nle_raster_set_adjustment(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    NleRasterAdjustmentKind kind,
    const NleRasterAdjustmentParams* params
) {
    if (!handle || !handle->doc || !params) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->set_adjustment(layer_index, kind, *params);
    });
}

NleStatus nle_raster_set_solid_fill(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint8_t r,
    uint8_t g,
    uint8_t b,
    uint8_t a
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->set_solid_fill(layer_index, r, g, b, a);
    });
}

NleStatus nle_raster_set_gradient_fill(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint8_t r0,
    uint8_t g0,
    uint8_t b0,
    uint8_t a0,
    uint8_t r1,
    uint8_t g1,
    uint8_t b1,
    uint8_t a1,
    uint32_t radial
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->set_gradient_fill(layer_index, r0, g0, b0, a0, r1, g1, b1, a1, radial != 0);
    });
}

NleStatus nle_raster_set_text_layer(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    const char* text_utf8,
    float font_size_px,
    float pos_x,
    float pos_y,
    uint8_t r,
    uint8_t g,
    uint8_t b,
    uint8_t a
) {
    if (!handle || !handle->doc || !text_utf8) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->set_text_layer(layer_index, text_utf8, font_size_px, pos_x, pos_y, r, g, b, a);
    });
}

NleStatus nle_raster_add_mask(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint32_t default_white
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->add_mask(layer_index, default_white != 0);
    });
}

NleStatus nle_raster_remove_mask(
    NleRasterDocHandle* handle,
    uint32_t layer_index
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->remove_mask(layer_index);
    });
}

NleStatus nle_raster_get_dirty_rect(
    const NleRasterDocHandle* handle,
    NleDirtyRect* out_rect
) {
    if (!handle || !handle->doc || !out_rect) return NLE_ERR_INVALID_ARG;
    *out_rect = handle->doc->dirty_rect();
    return NLE_OK;
}

NleStatus nle_raster_composite_dirty(
    NleRasterDocHandle* handle,
    NleDirtyRect* out_composed_rect
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->composite_dirty(out_composed_rect);
    });
}

NleStatus nle_raster_compute_histogram(
    NleRasterDocHandle* handle,
    NleRasterHistogram* out_hist
) {
    if (!handle || !handle->doc || !out_hist) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->compute_histogram(*out_hist);
    });
}

NleStatus nle_raster_export_image_format(
    NleRasterDocHandle* handle,
    const char* output_path_utf8,
    NleRasterImageFormat format,
    int quality_1_to_100
) {
    if (!handle || !handle->doc || !output_path_utf8) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::export_raster_image_format(*handle->doc, output_path_utf8, format, quality_1_to_100);
    });
}

size_t nle_raster_history_count(const NleRasterDocHandle* handle) {
    if (!handle || !handle->doc) return 0;
    return handle->doc->history_count();
}

NleStatus nle_raster_history_label(
    const NleRasterDocHandle* handle,
    size_t index,
    char* out_buf,
    size_t buf_cap
) {
    if (!handle || !handle->doc || !out_buf || buf_cap == 0) return NLE_ERR_INVALID_ARG;
    const std::string lbl = handle->doc->history_label(index);
    if (lbl.empty() && index >= handle->doc->history_count()) return NLE_ERR_INVALID_ARG;
    return nle::interop::copy_string_to_c_buf(lbl, out_buf, buf_cap);
}

NleStatus nle_raster_history_jump(
    NleRasterDocHandle* handle,
    size_t target_index
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return handle->doc->jump_to_history(target_index);
    });
}

/* ==================== S_ps_02: Brush/Retouch, Selection, Geometry & Filters ABI ==================== */

NleStatus nle_raster_stroke_begin(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    float x,
    float y,
    const NleRasterToolParams* params
) {
    if (!handle || !handle->doc || !params) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        nle::raster::ToolParams tp{};
        tp.tool = static_cast<nle::raster::RasterToolKind>(params->tool);
        tp.size_px = params->size_px;
        tp.roundness = params->roundness;
        tp.hardness = params->hardness;
        tp.flow = params->flow;
        tp.opacity = params->opacity;
        tp.spacing = params->spacing;
        tp.pressure = params->pressure;
        tp.r = params->r;
        tp.g = params->g;
        tp.b = params->b;
        tp.a = params->a;
        tp.paint_mask = (params->paint_mask != 0);
        tp.clone_src_x = params->clone_src_x;
        tp.clone_src_y = params->clone_src_y;
        tp.clone_aligned = (params->clone_aligned != 0);
        return nle::raster::stroke_begin(*handle->doc, layer_index, x, y, tp);
    });
}

NleStatus nle_raster_stroke_move(
    NleRasterDocHandle* handle,
    float x,
    float y,
    float pressure
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::stroke_move(*handle->doc, x, y, pressure);
    });
}

NleStatus nle_raster_stroke_end(NleRasterDocHandle* handle) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::stroke_end(*handle->doc);
    });
}

NleStatus nle_raster_flood_fill(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    uint32_t x,
    uint32_t y,
    uint8_t r,
    uint8_t g,
    uint8_t b,
    uint8_t a,
    uint8_t tolerance,
    uint32_t contiguous
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::flood_fill(*handle->doc, layer_index, x, y, r, g, b, a, tolerance, contiguous != 0);
    });
}

NleStatus nle_raster_apply_gradient(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    float x0,
    float y0,
    float x1,
    float y1,
    uint8_t r0,
    uint8_t g0,
    uint8_t b0,
    uint8_t a0,
    uint8_t r1,
    uint8_t g1,
    uint8_t b1,
    uint8_t a1,
    uint32_t radial
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::apply_gradient(
            *handle->doc, layer_index, x0, y0, x1, y1, r0, g0, b0, a0, r1, g1, b1, a1, radial != 0);
    });
}

NleStatus nle_raster_sample_color(
    const NleRasterDocHandle* handle,
    uint32_t x,
    uint32_t y,
    uint32_t sample_size_1_3_5,
    uint8_t out_rgba[4]
) {
    if (!handle || !handle->doc || !out_rgba) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::sample_eyedropper(*handle->doc, x, y, sample_size_1_3_5, out_rgba);
    });
}

NleStatus nle_raster_select_rect(
    NleRasterDocHandle* handle,
    uint32_t x,
    uint32_t y,
    uint32_t w,
    uint32_t h,
    uint32_t op
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    handle->doc->mutable_selection().select_rect(x, y, w, h, static_cast<nle::raster::SelectionOp>(op));
    return NLE_OK;
}

NleStatus nle_raster_select_ellipse(
    NleRasterDocHandle* handle,
    uint32_t x,
    uint32_t y,
    uint32_t w,
    uint32_t h,
    uint32_t op
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    handle->doc->mutable_selection().select_ellipse(x, y, w, h, static_cast<nle::raster::SelectionOp>(op));
    return NLE_OK;
}

NleStatus nle_raster_select_lasso(
    NleRasterDocHandle* handle,
    const float* xy_pts,
    size_t pt_count,
    uint32_t op
) {
    if (!handle || !handle->doc || !xy_pts) return NLE_ERR_INVALID_ARG;
    handle->doc->mutable_selection().select_lasso(xy_pts, pt_count, static_cast<nle::raster::SelectionOp>(op));
    return NLE_OK;
}

NleStatus nle_raster_select_magic_wand(
    NleRasterDocHandle* handle,
    uint32_t seed_x,
    uint32_t seed_y,
    uint8_t tolerance,
    uint32_t contiguous,
    uint32_t op
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        (void)handle->doc->composite();
        handle->doc->mutable_selection().select_magic_wand(
            handle->doc->composite_rgba_data(),
            handle->doc->width(),
            handle->doc->height(),
            seed_x,
            seed_y,
            tolerance,
            contiguous != 0,
            static_cast<nle::raster::SelectionOp>(op)
        );
        return NLE_OK;
    });
}

NleStatus nle_raster_select_color_range(
    NleRasterDocHandle* handle,
    uint8_t target_r,
    uint8_t target_g,
    uint8_t target_b,
    uint8_t fuzziness,
    uint32_t op
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        (void)handle->doc->composite();
        handle->doc->mutable_selection().select_color_range(
            handle->doc->composite_rgba_data(),
            handle->doc->width(),
            handle->doc->height(),
            target_r,
            target_g,
            target_b,
            fuzziness,
            static_cast<nle::raster::SelectionOp>(op)
        );
        return NLE_OK;
    });
}

NleStatus nle_raster_selection_modify(
    NleRasterDocHandle* handle,
    float feather_px,
    int32_t expand_delta_px,
    uint32_t invert,
    uint32_t clear
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    auto& sel = handle->doc->mutable_selection();
    if (clear != 0) {
        sel.clear();
        return NLE_OK;
    }
    if (expand_delta_px != 0) sel.expand_or_contract(expand_delta_px);
    if (feather_px >= 0.5f) sel.feather(feather_px);
    if (invert != 0) sel.invert();
    return NLE_OK;
}

uint32_t nle_raster_has_selection(const NleRasterDocHandle* handle) {
    if (!handle || !handle->doc) return 0;
    return handle->doc->selection().is_active() ? 1u : 0u;
}

size_t nle_raster_get_selection_contours(
    const NleRasterDocHandle* handle,
    float* out_x0y0x1y1,
    size_t max_segments
) {
    if (!handle || !handle->doc || !out_x0y0x1y1 || max_segments == 0) return 0;
    return handle->doc->selection().extract_contour_segments(out_x0y0x1y1, max_segments);
}

NleStatus nle_raster_crop(
    NleRasterDocHandle* handle,
    uint32_t x,
    uint32_t y,
    uint32_t w,
    uint32_t h
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::crop_document(*handle->doc, x, y, w, h);
    });
}

NleStatus nle_raster_resize_image(
    NleRasterDocHandle* handle,
    uint32_t new_w,
    uint32_t new_h,
    uint32_t interp_mode
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::resize_image(
            *handle->doc, new_w, new_h, static_cast<nle::raster::ResizeInterp>(interp_mode));
    });
}

NleStatus nle_raster_resize_canvas(
    NleRasterDocHandle* handle,
    uint32_t new_w,
    uint32_t new_h,
    uint32_t anchor_x,
    uint32_t anchor_y
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::resize_canvas(*handle->doc, new_w, new_h, anchor_x, anchor_y);
    });
}

NleStatus nle_raster_transform_layer(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    float dx,
    float dy,
    float scale_x,
    float scale_y,
    float angle_deg,
    uint32_t flip_h,
    uint32_t flip_v
) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::transform_layer(
            *handle->doc, layer_index, dx, dy, scale_x, scale_y, angle_deg, flip_h != 0, flip_v != 0);
    });
}

NleStatus nle_raster_filter_gaussian_blur(NleRasterDocHandle* handle, uint32_t layer_index, float radius_px) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::filter_gaussian_blur(*handle->doc, layer_index, radius_px);
    });
}

NleStatus nle_raster_filter_motion_blur(NleRasterDocHandle* handle, uint32_t layer_index, float angle_deg, float distance_px) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::filter_motion_blur(*handle->doc, layer_index, angle_deg, distance_px);
    });
}

NleStatus nle_raster_filter_usm_sharpen(NleRasterDocHandle* handle, uint32_t layer_index, float amount, float radius_px, float threshold) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::filter_usm_sharpen(*handle->doc, layer_index, amount, radius_px, threshold);
    });
}

NleStatus nle_raster_filter_high_pass(NleRasterDocHandle* handle, uint32_t layer_index, float radius_px) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::filter_high_pass(*handle->doc, layer_index, radius_px);
    });
}

NleStatus nle_raster_filter_denoise(NleRasterDocHandle* handle, uint32_t layer_index, float strength) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::filter_denoise(*handle->doc, layer_index, strength);
    });
}

NleStatus nle_raster_filter_vignette(NleRasterDocHandle* handle, uint32_t layer_index, float amount, float midpoint) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::filter_vignette(*handle->doc, layer_index, amount, midpoint);
    });
}

NleStatus nle_raster_auto_subject_mask(NleRasterDocHandle* handle, uint32_t layer_index, float tolerance, float feather_px) {
    if (!handle || !handle->doc) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::raster::auto_subject_mask(*handle->doc, layer_index, tolerance, feather_px);
    });
}

NleStatus nle_audio_detect_beats(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t sample_rate_hz,
    NleBeatMarker* out_beats,
    size_t max_beats,
    size_t* out_count,
    float* out_bpm) {
    if (!interleaved_pcm || !out_count || channels == 0 || sample_rate_hz == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        const auto res = nle::audio::detect_beats_pcm(interleaved_pcm, frame_count, channels, sample_rate_hz);
        if (out_bpm) *out_bpm = res.estimated_bpm;
        const size_t n = std::min(max_beats, res.beats.size());
        if (out_beats) {
            for (size_t i = 0; i < n; ++i) {
                out_beats[i].time_sec = res.beats[i].time_sec;
                out_beats[i].strength = res.beats[i].strength;
                out_beats[i].is_downbeat = res.beats[i].is_downbeat ? 1u : 0u;
            }
        }
        *out_count = res.beats.size();
        return NLE_OK;
    });
}

NleStatus nle_audio_detect_silences(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t sample_rate_hz,
    float threshold_db,
    float min_silence_ms,
    float padding_ms,
    NleSilenceRange* out_ranges,
    size_t max_ranges,
    size_t* out_count) {
    if (!interleaved_pcm || !out_count || channels == 0 || sample_rate_hz == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        const auto ranges = nle::audio::detect_silences_pcm(
            interleaved_pcm, frame_count, channels, sample_rate_hz,
            threshold_db, min_silence_ms, padding_ms);
        const size_t n = std::min(max_ranges, ranges.size());
        if (out_ranges) {
            for (size_t i = 0; i < n; ++i) {
                out_ranges[i].start_sec = ranges[i].start_sec;
                out_ranges[i].end_sec = ranges[i].end_sec;
            }
        }
        *out_count = ranges.size();
        return NLE_OK;
    });
}

NleStatus nle_proc_apply_fx_rgba8(
    uint32_t fx_kind,
    const NleFxParams* params,
    uint8_t* rgba,
    uint32_t width,
    uint32_t height) {
    if (!params || !rgba || width == 0 || height == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return nle::processing::apply_fx_rgba8(fx_kind, *params, rgba, width, height);
    });
}

NleStatus nle_proc_apply_transition_rgba8(
    uint32_t transition_kind,
    float progress,
    const uint8_t* from_rgba,
    const uint8_t* to_rgba,
    uint8_t* out_rgba,
    uint32_t width,
    uint32_t height) {
    if (!from_rgba || !to_rgba || !out_rgba || width == 0 || height == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        return nle::processing::apply_transition_rgba8(
            transition_kind, progress, from_rgba, to_rgba, out_rgba, width, height);
    });
}

NleStatus nle_proc_composite_transform_rgba8(
    const uint8_t* src_rgba,
    uint32_t src_w,
    uint32_t src_h,
    uint8_t* dst_rgba,
    uint32_t dst_w,
    uint32_t dst_h,
    const NleTransformCompositeParams* params) {
    if (!src_rgba || !dst_rgba || !params || src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::processing::TransformCompositeParams p;
        p.pos_x = params->pos_x;
        p.pos_y = params->pos_y;
        p.scale_x = params->scale_x;
        p.scale_y = params->scale_y;
        p.rotation_deg = params->rotation_deg;
        p.anchor_x = params->anchor_x;
        p.anchor_y = params->anchor_y;
        p.crop_left = params->crop_left;
        p.crop_right = params->crop_right;
        p.crop_top = params->crop_top;
        p.crop_bottom = params->crop_bottom;
        p.opacity = params->opacity;
        p.blend_mode = params->blend_mode;
        return nle::processing::composite_transform_rgba8(
            src_rgba, src_w, src_h, dst_rgba, dst_w, dst_h, p);
    });
}

/* ==================== S_video_pro_enrich & S_audio_pro_enrich C11 ABI ==================== */

struct NleAudioProRackHandle {
    nle::audio::AudioProRack impl;
    NleAudioProRackHandle(uint32_t sr, uint32_t ch) noexcept : impl(sr, ch) {}
};

NleStatus nle_proc_compute_scopes_rgba8(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    NleVideoScopesData* out_scopes) {
    if (!out_scopes) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::processing::compute_video_scopes_rgba8(rgba, width, height, *out_scopes);
    });
}

NleStatus nle_proc_estimate_motion_rgba8(
    const uint8_t* prev_rgba,
    const uint8_t* curr_rgba,
    uint32_t width,
    uint32_t height,
    NleMotionVector* out_motion) {
    if (!out_motion) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::processing::estimate_motion_rgba8(prev_rgba, curr_rgba, width, height, *out_motion);
    });
}

NleStatus nle_proc_stabilize_trajectory(
    const NleMotionVector* raw_motions,
    size_t frame_count,
    float smoothness,
    float max_zoom_pct,
    NleMotionVector* out_corrections,
    float* out_recommended_scale) {
    if (!out_recommended_scale) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::processing::stabilize_trajectory(
            raw_motions, frame_count, smoothness, max_zoom_pct, out_corrections, *out_recommended_scale);
    });
}

NleStatus nle_proc_auto_reframe_rgba8(
    const uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    float target_aspect,
    NleAutoReframeResult* out_reframe) {
    if (!out_reframe) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::processing::auto_reframe_rgba8(rgba, width, height, target_aspect, *out_reframe);
    });
}

NleStatus nle_proc_render_title_overlay_rgba8(
    uint8_t* rgba,
    uint32_t width,
    uint32_t height,
    const NleTitleStyleParams* style) {
    if (!style) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::processing::render_title_overlay_rgba8(rgba, width, height, *style);
    });
}

NleStatus nle_audio_pro_rack_create(uint32_t sample_rate_hz, uint32_t channels, NleAudioProRackHandle** out_handle) {
    if (!out_handle) return NLE_ERR_INVALID_ARG;
    *out_handle = nullptr;
    return ffi_guard([&]() -> NleStatus {
        auto* h = new (std::nothrow) NleAudioProRackHandle(sample_rate_hz, channels);
        if (!h) return NLE_ERR_OUT_OF_MEMORY;
        *out_handle = h;
        return NLE_OK;
    });
}

void nle_audio_pro_rack_destroy(NleAudioProRackHandle* handle) {
    delete handle;
}

NleStatus nle_audio_pro_rack_set_params(NleAudioProRackHandle* handle, const NleAudioProRackParams* params) {
    if (!handle || !params) return NLE_ERR_INVALID_ARG;
    return handle->impl.set_params(*params);
}

NleStatus nle_audio_pro_rack_process(NleAudioProRackHandle* handle, float* interleaved_pcm, size_t frame_count) {
    if (!handle) return NLE_ERR_INVALID_ARG;
    return handle->impl.process(interleaved_pcm, frame_count);
}

float nle_audio_pro_rack_get_gr_db(const NleAudioProRackHandle* handle) {
    return handle ? handle->impl.gain_reduction_db() : 0.0f;
}

NleStatus nle_audio_eq_frequency_response(
    const NleParamEqBand* bands,
    size_t band_count,
    uint32_t sample_rate_hz,
    const float* freqs_hz,
    float* out_mag_db,
    size_t point_count) {
    return nle::audio::compute_eq_frequency_response(bands, band_count, sample_rate_hz, freqs_hz, out_mag_db, point_count);
}

NleStatus nle_audio_apply_automation_gain_pan(
    float* interleaved_stereo_pcm,
    size_t frame_count,
    uint32_t sample_rate_hz,
    double start_time_sec,
    const NleAutomationPoint* vol_db_points,
    size_t vol_count,
    const NleAutomationPoint* pan_points,
    size_t pan_count) {
    return nle::audio::apply_automation_gain_pan(
        interleaved_stereo_pcm, frame_count, sample_rate_hz, start_time_sec,
        vol_db_points, vol_count, pan_points, pan_count);
}

NleStatus nle_audio_vocal_polish_and_normalize(
    float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t sample_rate_hz,
    float target_lufs,
    float* out_measured_lufs) {
    if (!out_measured_lufs) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::audio::vocal_polish_and_normalize(
            interleaved_pcm, frame_count, channels, sample_rate_hz, target_lufs, *out_measured_lufs);
    });
}

NleStatus nle_audio_time_stretch_wsola(
    const float* in_interleaved,
    size_t in_frames,
    uint32_t channels,
    uint32_t sample_rate_hz,
    float speed_ratio,
    float* out_interleaved,
    size_t max_out_frames,
    size_t* out_frames) {
    if (!out_frames) return NLE_ERR_INVALID_ARG;
    return ffi_guard([&]() -> NleStatus {
        return nle::audio::time_stretch_wsola(
            in_interleaved, in_frames, channels, sample_rate_hz, speed_ratio,
            out_interleaved, max_out_frames, *out_frames);
    });
}

NleStatus nle_audio_capture_start(NleAudioEngineHandle* handle) {
    if (!handle || !handle->audio) return NLE_ERR_INVALID_ARG;
    return handle->audio->start_capture();
}

void nle_audio_capture_stop(NleAudioEngineHandle* handle) {
    if (handle && handle->audio) handle->audio->stop_capture();
}

uint32_t nle_audio_capture_is_running(const NleAudioEngineHandle* handle) {
    return (handle && handle->audio && handle->audio->is_capture_running()) ? 1u : 0u;
}

size_t nle_audio_capture_read_pcm(NleAudioEngineHandle* handle, float* out_interleaved, size_t max_frames) {
    if (!handle || !handle->audio || !out_interleaved || max_frames == 0) return 0;
    return handle->audio->read_captured_pcm(out_interleaved, max_frames);
}

float nle_audio_capture_get_level_db(const NleAudioEngineHandle* handle) {
    return (handle && handle->audio) ? handle->audio->capture_level_db() : -96.0f;
}

/* ==================== Native Zero-FFmpeg MOV Demuxer & ProRes DCT ABI ==================== */

NleStatus nle_mov_open(const char* path_utf8, NleNativeMovHandle** out_handle) {
    if (!out_handle) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_handle = nullptr;
    if (!path_utf8 || path_utf8[0] == '\0') {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        auto h = std::make_unique<NleNativeMovHandle>();
        const NleStatus st = nle::media::NativeMovDemuxer::open(std::string(path_utf8), h->demuxer);
        if (st != NLE_OK) {
            return st;
        }
        if (!h->demuxer) {
            return NLE_ERR_INTERNAL;
        }
        *out_handle = h.release();
        return NLE_OK;
    });
}

void nle_mov_close(NleNativeMovHandle* handle) {
    delete handle;
}

NleStatus nle_mov_probe(const NleNativeMovHandle* handle, NleNativeMovInfo* out_info) {
    if (!handle || !handle->demuxer || !out_info) {
        return NLE_ERR_INVALID_ARG;
    }
    const auto& src = handle->demuxer->info();
    std::memset(out_info, 0, sizeof(*out_info));
    out_info->width = src.width;
    out_info->height = src.height;
    out_info->duration_ticks = src.duration_ticks;
    out_info->fps_num = src.fps_num;
    out_info->fps_den = src.fps_den;
    out_info->video_frame_count = src.video_frame_count;
    out_info->video_codec = to_c_codec(src.video_codec);
    out_info->video_fourcc = src.video_fourcc;
    out_info->color_matrix = to_c_matrix(src.color_matrix);
    out_info->color_range = to_c_range(src.color_range);
    out_info->audio_sample_rate = src.audio_sample_rate;
    out_info->audio_channels = src.audio_channels;
    out_info->audio_codec = to_c_codec(src.audio_codec);
    out_info->has_video = src.has_video;
    out_info->has_audio = src.has_audio;
    return NLE_OK;
}

NleStatus nle_mov_seek_pts(
    const NleNativeMovHandle* handle,
    int64_t pts_ticks,
    NleMovSampleInfo* out_sample
) {
    if (!handle || !handle->demuxer || !out_sample) {
        return NLE_ERR_INVALID_ARG;
    }
    std::memset(out_sample, 0, sizeof(*out_sample));
    nle::media::MovSampleEntry entry{};
    const NleStatus st = handle->demuxer->seek_pts(pts_ticks, entry);
    if (st != NLE_OK) {
        return st;
    }
    fill_mov_sample_info(entry, *out_sample);
    return NLE_OK;
}

NleStatus nle_mov_get_sample_info(
    const NleNativeMovHandle* handle,
    uint64_t sample_index,
    NleMovSampleInfo* out_sample
) {
    if (!handle || !handle->demuxer || !out_sample) {
        return NLE_ERR_INVALID_ARG;
    }
    std::memset(out_sample, 0, sizeof(*out_sample));
    nle::media::MovSampleEntry entry{};
    const NleStatus st = handle->demuxer->get_sample_info(sample_index, entry);
    if (st != NLE_OK) {
        return st;
    }
    fill_mov_sample_info(entry, *out_sample);
    return NLE_OK;
}

NleStatus nle_mov_read_sample(
    NleNativeMovHandle* handle,
    uint64_t sample_index,
    uint8_t* out_buf,
    size_t buf_cap,
    size_t* out_bytes
) {
    if (out_bytes) {
        *out_bytes = 0;
    }
    if (!handle || !handle->demuxer || !out_bytes) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::media::MovSampleEntry entry{};
        const NleStatus info_st = handle->demuxer->get_sample_info(sample_index, entry);
        if (info_st != NLE_OK) {
            return info_st;
        }
        if (static_cast<uint64_t>(entry.size_bytes) > std::numeric_limits<size_t>::max()) {
            return NLE_ERR_OUT_OF_MEMORY;
        }
        const size_t required = static_cast<size_t>(entry.size_bytes);
        *out_bytes = required;
        if (!out_buf || buf_cap < required) {
            return NLE_ERR_INVALID_ARG;
        }
        size_t read_len = 0;
        const NleStatus read_st = handle->demuxer->read_sample_into(
            sample_index, out_buf, buf_cap, read_len
        );
        *out_bytes = read_len;
        return read_st;
    });
}

NleStatus nle_prores_decoder_create(uint32_t worker_threads, NleProResDecoderHandle** out_handle) {
    if (!out_handle) {
        return NLE_ERR_INVALID_ARG;
    }
    *out_handle = nullptr;
    return ffi_guard([&]() -> NleStatus {
        auto h = std::make_unique<NleProResDecoderHandle>();
        h->decoder = std::make_unique<nle::media::ProResEntropyDecoder>(worker_threads);
        *out_handle = h.release();
        return NLE_OK;
    });
}

void nle_prores_decoder_destroy(NleProResDecoderHandle* handle) {
    delete handle;
}

NleStatus nle_prores_decode_packet_dct(
    NleProResDecoderHandle* decoder,
    const uint8_t* packet_bytes,
    size_t packet_len,
    int64_t pts_ticks,
    NleColorMatrix fallback_matrix,
    NleColorRange fallback_range,
    NleProResDctBuffer** out_dct
) {
    if (out_dct) {
        *out_dct = nullptr;
    }
    if (!decoder || !decoder->decoder || !packet_bytes || packet_len == 0u || !out_dct) {
        return NLE_ERR_INVALID_ARG;
    }
    nle::media::MovColorMatrix mat{};
    nle::media::MovColorRange rng{};
    if (!from_c_matrix(fallback_matrix, mat) || !from_c_range(fallback_range, rng)) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        auto buf = std::make_unique<NleProResDctBuffer>();
        const NleStatus st = decoder->decoder->decode_packet(
            packet_bytes, packet_len, pts_ticks, mat, rng, buf->frame
        );
        if (st != NLE_OK) {
            return st;
        }
        *out_dct = buf.release();
        return NLE_OK;
    });
}

NleStatus nle_mov_extract_prores_dct_at_pts(
    NleNativeMovHandle* mov,
    NleProResDecoderHandle* decoder,
    int64_t pts_ticks,
    NleProResDctBuffer** out_dct
) {
    if (out_dct) {
        *out_dct = nullptr;
    }
    if (!mov || !mov->demuxer || !decoder || !decoder->decoder || !out_dct) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::media::MovSampleEntry sample{};
        const NleStatus st = mov->demuxer->seek_pts(pts_ticks, sample);
        if (st != NLE_OK) {
            return st;
        }
        return extract_prores_dct_for_sample(*mov->demuxer, *decoder->decoder, sample, out_dct);
    });
}

NleStatus nle_mov_extract_prores_dct_frame(
    NleNativeMovHandle* mov,
    NleProResDecoderHandle* decoder,
    uint64_t frame_index,
    NleProResDctBuffer** out_dct
) {
    if (out_dct) {
        *out_dct = nullptr;
    }
    if (!mov || !mov->demuxer || !decoder || !decoder->decoder || !out_dct) {
        return NLE_ERR_INVALID_ARG;
    }
    return ffi_guard([&]() -> NleStatus {
        nle::media::MovSampleEntry sample{};
        const NleStatus st = mov->demuxer->get_sample_info(frame_index, sample);
        if (st != NLE_OK) {
            return st;
        }
        return extract_prores_dct_for_sample(*mov->demuxer, *decoder->decoder, sample, out_dct);
    });
}

NleStatus nle_prores_dct_info(const NleProResDctBuffer* buf, NleProResDctInfo* out_info) {
    if (!buf || !out_info) {
        return NLE_ERR_INVALID_ARG;
    }
    std::memset(out_info, 0, sizeof(*out_info));
    const auto& f = buf->frame;
    size_t mb_count = 0;
    size_t y_len = 0;
    size_t uv_len = 0;
    if (!checked_mul_size(static_cast<size_t>(f.mb_width), static_cast<size_t>(f.mb_height), mb_count) ||
        !checked_mul_size(mb_count, 4u * 64u, y_len) ||
        !checked_mul_size(mb_count, 2u * 64u, uv_len)) {
        return NLE_ERR_INTERNAL;
    }
    if (f.y_blocks.size() != y_len ||
        f.u_blocks.size() != uv_len ||
        f.v_blocks.size() != uv_len ||
        f.mb_qscales.size() != mb_count) {
        return NLE_ERR_INTERNAL;
    }
    out_info->width = f.width;
    out_info->height = f.height;
    out_info->mb_width = f.mb_width;
    out_info->mb_height = f.mb_height;
    out_info->slice_mb_width = f.slice_mb_width;
    out_info->slice_count = f.slice_count;
    out_info->color_matrix = to_c_matrix(f.color_matrix);
    out_info->color_range = to_c_range(f.color_range);
    out_info->pts_ticks = f.pts_ticks;
    out_info->y_i16_len = y_len;
    out_info->u_i16_len = uv_len;
    out_info->v_i16_len = uv_len;
    out_info->mb_count = mb_count;
    std::memcpy(out_info->luma_qmat, f.luma_qmat.data(), sizeof(out_info->luma_qmat));
    std::memcpy(out_info->chroma_qmat, f.chroma_qmat.data(), sizeof(out_info->chroma_qmat));
    return NLE_OK;
}

const int16_t* nle_prores_dct_y_blocks(const NleProResDctBuffer* buf) {
    if (!buf || buf->frame.y_blocks.empty()) {
        return nullptr;
    }
    return buf->frame.y_blocks.data();
}

const int16_t* nle_prores_dct_u_blocks(const NleProResDctBuffer* buf) {
    if (!buf || buf->frame.u_blocks.empty()) {
        return nullptr;
    }
    return buf->frame.u_blocks.data();
}

const int16_t* nle_prores_dct_v_blocks(const NleProResDctBuffer* buf) {
    if (!buf || buf->frame.v_blocks.empty()) {
        return nullptr;
    }
    return buf->frame.v_blocks.data();
}

const uint16_t* nle_prores_dct_slice_qscales(const NleProResDctBuffer* buf, size_t* out_count) {
    if (out_count) {
        *out_count = buf ? buf->frame.slice_qscales.size() : 0u;
    }
    if (!buf || buf->frame.slice_qscales.empty()) {
        return nullptr;
    }
    return buf->frame.slice_qscales.data();
}

const uint16_t* nle_prores_dct_mb_qscales(const NleProResDctBuffer* buf, size_t* out_count) {
    if (out_count) {
        *out_count = buf ? buf->frame.mb_qscales.size() : 0u;
    }
    if (!buf || buf->frame.mb_qscales.empty()) {
        return nullptr;
    }
    return buf->frame.mb_qscales.data();
}

void nle_prores_dct_release(NleProResDctBuffer* buf) {
    delete buf;
}

struct NleNativeDecoderHandle {
    std::unique_ptr<nle::media::NativeMfDecoder> decoder;
};

uint32_t nle_native_decoder_is_available(void) {
    return nle::media::NativeMfDecoder::is_available() ? 1u : 0u;
}

NleStatus nle_native_decoder_open(const char* path_utf8, NleNativeDecoderHandle** out_handle) {
    return ffi_guard([&]() -> NleStatus {
        if (!path_utf8 || !out_handle) {
            return NLE_ERR_INVALID_ARG;
        }
        *out_handle = nullptr;
        std::unique_ptr<nle::media::NativeMfDecoder> dec;
        const NleStatus st = nle::media::NativeMfDecoder::open(path_utf8, dec);
        if (st != NLE_OK || !dec) {
            return st;
        }
        auto* h = new NleNativeDecoderHandle();
        h->decoder = std::move(dec);
        *out_handle = h;
        return NLE_OK;
    });
}

void nle_native_decoder_close(NleNativeDecoderHandle* handle) {
    delete handle;
}

NleStatus nle_native_decoder_probe(const NleNativeDecoderHandle* handle, NleNativeMediaInfo* out_info) {
    return ffi_guard([&]() -> NleStatus {
        if (!handle || !handle->decoder || !out_info) {
            return NLE_ERR_INVALID_ARG;
        }
        const auto& src = handle->decoder->info();
        *out_info = {};
        out_info->width = src.width;
        out_info->height = src.height;
        out_info->duration_ticks = src.duration_ticks;
        out_info->fps_num = src.fps_num;
        out_info->fps_den = src.fps_den;
        out_info->video_codec = src.video_codec;
        out_info->audio_codec = src.audio_codec;
        out_info->audio_sample_rate = src.audio_sample_rate;
        out_info->audio_channels = src.audio_channels;
        out_info->has_video = src.has_video;
        out_info->has_audio = src.has_audio;
        out_info->is_hardware = src.is_hardware;
        return NLE_OK;
    });
}

NleStatus nle_native_decoder_decode_nv12(
    NleNativeDecoderHandle* handle,
    int64_t pts_ticks,
    uint8_t* out_y,
    size_t y_cap,
    uint8_t* out_uv,
    size_t uv_cap,
    NleNativeNv12Frame* out_frame
) {
    return ffi_guard([&]() -> NleStatus {
        if (!handle || !handle->decoder || !out_y || !out_uv || !out_frame) {
            return NLE_ERR_INVALID_ARG;
        }
        return handle->decoder->decode_nv12(pts_ticks, out_y, y_cap, out_uv, uv_cap, *out_frame);
    });
}

NleStatus nle_native_decoder_decode_audio_f32(
    NleNativeDecoderHandle* handle,
    int64_t start_pts_ticks,
    float* out_pcm,
    size_t max_frames,
    size_t* out_frames,
    uint32_t* out_sample_rate,
    uint32_t* out_channels
) {
    return ffi_guard([&]() -> NleStatus {
        if (!handle || !handle->decoder || !out_pcm || !out_frames || !out_sample_rate || !out_channels) {
            return NLE_ERR_INVALID_ARG;
        }
        return handle->decoder->decode_audio_f32(
            start_pts_ticks, out_pcm, max_frames, *out_frames, *out_sample_rate, *out_channels);
    });
}

} // extern "C"
