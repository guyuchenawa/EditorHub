#pragma once

#include "interop/interop_common.hpp"

namespace nle::interop {

/**
 * CMX 3600 EDL (.edl) bidirectional codec supporting cuts (C),
 * dissolves (D), `* FROM CLIP NAME:`, and `* SOURCE FILE:` comments.
 */
NleStatus import_edl_file(
    const char* input_edl_path_utf8,
    InteropTimeline& out_timeline,
    InteropReport& out_report
);

NleStatus export_edl_file(
    const InteropTimeline& timeline,
    const char* output_edl_path_utf8,
    InteropReport& out_report
);

} // namespace nle::interop
