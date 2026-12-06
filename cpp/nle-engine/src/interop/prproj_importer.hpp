#pragma once

#include "interop/interop_common.hpp"

namespace nle::interop {

/**
 * Best-Effort Read-Only Adobe Premiere Pro (.prproj) importer.
 * - Transparently inflates Gzip-compressed .prproj XML via miniz (also reads plain XML).
 * - Extracts media file paths, sequence dimensions/FPS, and basic video/audio track clips.
 * - Collects unsupported Adobe proprietary effects into InteropReport.warnings[].
 * - NEVER exports .prproj (use FCP7 XML v4 for round-trip back to Premiere Pro).
 */
NleStatus import_prproj_file(
    const char* input_prproj_path_utf8,
    InteropTimeline& out_timeline,
    InteropReport& out_report
);

} // namespace nle::interop
