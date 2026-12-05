#pragma once

#include "nle_engine_c_api.h"

#include <cstddef>
#include <cstdint>

namespace nle::processing {

bool has_whisper() noexcept;

NleStatus transcribe_pcm_subtitles(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels,
    const char* model_path_utf8,
    NleSubtitleCue* out_cues,
    size_t max_cues,
    size_t& out_cue_count
);

} // namespace nle::processing
