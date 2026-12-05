#include "processing/subtitle_engine.hpp"

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <vector>

#ifdef NLE_HAS_WHISPER
#include <whisper.h>
#endif

namespace nle::processing {

namespace {
constexpr int64_t kTicksPerSecond = 600'000;

void copy_cue_text(char (&dst)[256], const char* src) noexcept {
    if (!src) {
        dst[0] = '\0';
        return;
    }
    const size_t n = std::min<size_t>(std::strlen(src), sizeof(dst) - 1);
    std::memcpy(dst, src, n);
    dst[n] = '\0';
}
} // namespace

bool has_whisper() noexcept {
#ifdef NLE_HAS_WHISPER
    return true;
#else
    return false;
#endif
}

NleStatus transcribe_pcm_subtitles(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    const char* model_path_utf8,
    NleSubtitleCue* out_cues,
    size_t max_cues,
    size_t& out_cue_count
) {
    out_cue_count = 0;
    if (!interleaved_pcm || !out_cues || sample_rate == 0 || channels == 0 || max_cues == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    if (frame_count == 0) {
        return NLE_OK;
    }

#ifdef NLE_HAS_WHISPER
    if (model_path_utf8 && model_path_utf8[0] != '\0') {
        whisper_context_params cparams = whisper_context_default_params();
        whisper_context* ctx = whisper_init_from_file_with_params(model_path_utf8, cparams);
        if (ctx) {
            // Downmix & resample to 16kHz mono float expected by whisper.cpp
            const size_t out_len = static_cast<size_t>(
                (static_cast<double>(frame_count) * 16000.0) / static_cast<double>(sample_rate)
            );
            std::vector<float> mono16k(out_len, 0.0f);
            for (size_t i = 0; i < out_len; ++i) {
                const size_t src_idx = std::min(
                    frame_count - 1,
                    static_cast<size_t>((static_cast<double>(i) * sample_rate) / 16000.0)
                );
                float sum = 0.0f;
                for (uint32_t c = 0; c < channels; ++c) {
                    sum += interleaved_pcm[src_idx * channels + c];
                }
                mono16k[i] = sum / static_cast<float>(channels);
            }

            whisper_full_params wparams = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
            wparams.print_progress = false;
            wparams.print_realtime = false;
            wparams.print_timestamps = false;
            if (whisper_full(ctx, wparams, mono16k.data(), static_cast<int>(mono16k.size())) == 0) {
                const int n_seg = whisper_full_n_segments(ctx);
                size_t written = 0;
                for (int s = 0; s < n_seg && written < max_cues; ++s) {
                    const int64_t t0_cs = whisper_full_get_segment_t0(ctx, s);
                    const int64_t t1_cs = whisper_full_get_segment_t1(ctx, s);
                    const char* txt = whisper_full_get_segment_text(ctx, s);
                    out_cues[written].start_ticks = (t0_cs * kTicksPerSecond) / 100;
                    out_cues[written].end_ticks = std::max(
                        out_cues[written].start_ticks + kTicksPerSecond / 10,
                        (t1_cs * kTicksPerSecond) / 100
                    );
                    copy_cue_text(out_cues[written].text, txt ? txt : "");
                    ++written;
                }
                out_cue_count = written;
                whisper_free(ctx);
                return NLE_OK;
            }
            whisper_free(ctx);
        }
    }
#else
    (void)model_path_utf8;
#endif

    // Deterministic offline Voice Activity Detection (VAD) energy segmenter fallback.
    // Groups 50ms windows above -32 dBFS RMS into timestamped speech subtitle cues.
    const size_t win_frames = std::max<size_t>(1, sample_rate / 20); // 50ms
    const float vad_rms_threshold = 0.025f; // ~ -32 dBFS
    const size_t min_speech_windows = 3;    // >= 150ms
    const size_t hangover_windows = 4;      // 200ms silence bridge

    bool in_speech = false;
    size_t seg_start_frame = 0;
    size_t active_windows = 0;
    size_t silent_run = 0;
    size_t written = 0;

    auto emit_segment = [&](size_t start_f, size_t end_f) {
        if (written >= max_cues || end_f <= start_f) {
            return;
        }
        const int64_t start_ticks = static_cast<int64_t>(
            (static_cast<double>(start_f) / static_cast<double>(sample_rate)) * kTicksPerSecond
        );
        const int64_t end_ticks = static_cast<int64_t>(
            (static_cast<double>(end_f) / static_cast<double>(sample_rate)) * kTicksPerSecond
        );
        out_cues[written].start_ticks = start_ticks;
        out_cues[written].end_ticks = std::max(start_ticks + kTicksPerSecond / 5, end_ticks);
        char buf[256];
        std::snprintf(
            buf,
            sizeof(buf),
            "[Speech #%zu] (Offline VAD — load whisper-tiny.bin for ASR text)",
            written + 1
        );
        copy_cue_text(out_cues[written].text, buf);
        ++written;
    };

    for (size_t f = 0; f < frame_count; f += win_frames) {
        const size_t f_end = std::min(frame_count, f + win_frames);
        double sum_sq = 0.0;
        size_t samples = 0;
        for (size_t i = f; i < f_end; ++i) {
            float mono = 0.0f;
            for (uint32_t c = 0; c < channels; ++c) {
                mono += interleaved_pcm[i * channels + c];
            }
            mono /= static_cast<float>(channels);
            sum_sq += static_cast<double>(mono) * static_cast<double>(mono);
            ++samples;
        }
        const float rms = samples > 0 ? static_cast<float>(std::sqrt(sum_sq / static_cast<double>(samples))) : 0.0f;

        if (rms >= vad_rms_threshold) {
            if (!in_speech) {
                in_speech = true;
                seg_start_frame = f;
                active_windows = 1;
            } else {
                ++active_windows;
            }
            silent_run = 0;
        } else if (in_speech) {
            ++silent_run;
            if (silent_run >= hangover_windows) {
                if (active_windows >= min_speech_windows) {
                    const size_t seg_end = (f > silent_run * win_frames)
                        ? (f - (silent_run - 1) * win_frames)
                        : f;
                    emit_segment(seg_start_frame, seg_end);
                }
                in_speech = false;
                active_windows = 0;
                silent_run = 0;
            }
        }
    }

    if (in_speech && active_windows >= min_speech_windows) {
        emit_segment(seg_start_frame, frame_count);
    }

    out_cue_count = written;
    return NLE_OK;
}

} // namespace nle::processing
