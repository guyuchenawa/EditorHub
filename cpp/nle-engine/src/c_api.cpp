#include "nle_engine_c_api.h"

#include "audio/audio_engine.hpp"
#include "audio/vst3_host.hpp"
#include "media/media_engine.hpp"
#include "processing/color_processing.hpp"
#include "processing/matting_engine.hpp"
#include "processing/subtitle_engine.hpp"

#include <algorithm>
#include <cstring>
#include <memory>
#include <new>
#include <string>
#include <string_view>

struct NleEngineHandle {
    std::unique_ptr<nle::media::MediaEngine> media;
};

struct NleFrameBuffer {
    std::shared_ptr<const nle::media::FrameData> frame;
};

struct NleAudioEngineHandle {
    std::unique_ptr<nle::audio::AudioEngine> audio;
};

struct NleLutHandle {
    nle::processing::Lut3D lut;
};

struct NleVst3PluginHandle {
    std::unique_ptr<nle::audio::Vst3PluginInstance> plugin;
};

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
    if (major) *major = 0;
    if (minor) *minor = 1;
    if (patch) *patch = 0;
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

} // extern "C"
