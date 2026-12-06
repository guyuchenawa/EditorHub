#pragma once

#include "interop/interop_common.hpp"

#include <string>

namespace nle::interop {

/**
 * Read-only Adobe Media Encoder (.epr) XML preset importer.
 * Parses resolution, framerate, bitrates, audio sample rate, and container/codec hints,
 * probes local LGPL-safe encoder capabilities via `nle_encoder_probe_capabilities()`,
 * and emits an EditorHub encoder preset JSON schema string + InteropReport warnings.
 */
NleStatus import_epr_preset_file(
    const char* input_epr_path_utf8,
    std::string& out_preset_json,
    InteropReport& out_report
);

} // namespace nle::interop
