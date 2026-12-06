#pragma once

#include "interop/interop_common.hpp"

namespace nle::interop {

/**
 * Bidirectional Final Cut Pro 7 XML (`xmeml version="4"`) codec compatible with
 * Adobe Premiere Pro (`File -> Import` / `File -> Export -> Final Cut Pro XML`).
 */
NleStatus import_fcp7_xml_file(
    const char* input_xml_path_utf8,
    InteropTimeline& out_timeline,
    InteropReport& out_report
);

NleStatus export_fcp7_xml_file(
    const InteropTimeline& timeline,
    const char* output_xml_path_utf8,
    InteropReport& out_report
);

} // namespace nle::interop
