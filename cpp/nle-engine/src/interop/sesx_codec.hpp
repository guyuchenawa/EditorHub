#pragma once

#include "interop/interop_common.hpp"

namespace nle::interop {

/**
 * Adobe Audition (.sesx) native multitrack session bidirectional codec,
 * plus Broadcast Wave Format (BWF .wav with 602-byte `bext` timecode chunk) export.
 */
NleStatus import_sesx_file(
    const char* input_sesx_path_utf8,
    InteropAudioSession& out_session,
    InteropReport& out_report
);

NleStatus export_sesx_file(
    const InteropAudioSession& session,
    const char* output_sesx_path_utf8,
    InteropReport& out_report
);

NleStatus export_bwf_wav_file(
    const char* output_wav_path_utf8,
    const float* interleaved_stereo,
    size_t frame_count,
    uint32_t sample_rate,
    uint64_t time_reference_samples,
    const char* description_utf8
);

} // namespace nle::interop
