#include "interop/epr_importer.hpp"

#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <sstream>
#include <string>

#ifdef NLE_HAS_PUGIXML
#include "pugixml.hpp"
#endif

namespace nle::interop {

namespace {

#ifdef NLE_HAS_PUGIXML
std::string to_lower_copy(std::string s) {
    for (char& c : s) c = static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
    return s;
}

void collect_epr_fields(
    const pugi::xml_node& node,
    std::string& preset_name,
    std::string& format_hint,
    std::string& codec_hint,
    uint32_t& width,
    uint32_t& height,
    double& fps,
    uint32_t& video_bitrate_kbps,
    uint32_t& audio_sample_rate,
    uint32_t& audio_channels,
    uint32_t& audio_bitrate_kbps
) {
    for (auto child : node.children()) {
        const std::string tag = to_lower_copy(child.name());
        const std::string text = child.text().as_string("");

        if (tag == "presetname" && !text.empty()) {
            preset_name = text;
        } else if ((tag == "exportformat" || tag == "format" || tag == "container" || tag == "fileextension") && !text.empty()) {
            format_hint += " " + text;
        } else if ((tag == "videocodec" || tag == "codec" || tag == "exporterid") && !text.empty()) {
            codec_hint += " " + text;
        } else if ((tag == "width" || tag == "framewidth") && !text.empty()) {
            const int v = std::atoi(text.c_str());
            if (v >= 64 && v <= 8192) width = static_cast<uint32_t>(v);
        } else if ((tag == "height" || tag == "frameheight") && !text.empty()) {
            const int v = std::atoi(text.c_str());
            if (v >= 64 && v <= 8192) height = static_cast<uint32_t>(v);
        } else if ((tag == "framerate" || tag == "fps") && !text.empty()) {
            const double v = std::atof(text.c_str());
            if (v >= 1.0 && v <= 240.0) fps = v;
        } else if ((tag == "videobitrate" || tag == "targetbitrate" || tag == "bitratekbps") && !text.empty()) {
            const double v = std::atof(text.c_str());
            if (v > 0.0) {
                // Adobe EPR sometimes encodes Mbps (e.g. 12.0) or kbps (12000) or bps (12000000)
                if (v < 200.0) {
                    video_bitrate_kbps = static_cast<uint32_t>(std::llround(v * 1000.0));
                } else if (v > 500000.0) {
                    video_bitrate_kbps = static_cast<uint32_t>(std::llround(v / 1000.0));
                } else {
                    video_bitrate_kbps = static_cast<uint32_t>(std::llround(v));
                }
            }
        } else if ((tag == "audiosamplerate" || tag == "samplerate") && !text.empty()) {
            const int v = std::atoi(text.c_str());
            if (v >= 8000 && v <= 192000) audio_sample_rate = static_cast<uint32_t>(v);
        } else if (tag == "audiochannels" && !text.empty()) {
            const int v = std::atoi(text.c_str());
            if (v == 1 || v == 2) audio_channels = static_cast<uint32_t>(v);
        } else if (tag == "audiobitrate" && !text.empty()) {
            const double v = std::atof(text.c_str());
            if (v > 0.0) {
                audio_bitrate_kbps = (v > 10000.0) ? static_cast<uint32_t>(std::llround(v / 1000.0))
                                                   : static_cast<uint32_t>(std::llround(v));
            }
        } else if (tag == "exportparam") {
            // Adobe Premiere/AME ExportParam key-value nodes (<ParamIdentifier> + <ParamValue>)
            const std::string pid = to_lower_copy(child.child("ParamIdentifier").text().as_string(""));
            const std::string pval = child.child("ParamValue").text().as_string("");
            if (pid.find("framewidth") != std::string::npos || pid == "adbewidth") {
                const int v = std::atoi(pval.c_str());
                if (v >= 64 && v <= 8192) width = static_cast<uint32_t>(v);
            } else if (pid.find("frameheight") != std::string::npos || pid == "adbeheight") {
                const int v = std::atoi(pval.c_str());
                if (v >= 64 && v <= 8192) height = static_cast<uint32_t>(v);
            } else if (pid.find("framerate") != std::string::npos) {
                const double v = std::atof(pval.c_str());
                if (v >= 1.0 && v <= 240.0) fps = v;
            } else if (pid.find("targetbitrate") != std::string::npos) {
                const double v = std::atof(pval.c_str());
                if (v > 0.0) {
                    video_bitrate_kbps = (v < 200.0) ? static_cast<uint32_t>(std::llround(v * 1000.0))
                                                     : static_cast<uint32_t>(std::llround(v));
                }
            } else if (pid.find("audiosamplerate") != std::string::npos) {
                const int v = std::atoi(pval.c_str());
                if (v >= 8000 && v <= 192000) audio_sample_rate = static_cast<uint32_t>(v);
            } else if (pid.find("audiobitrate") != std::string::npos) {
                const double v = std::atof(pval.c_str());
                if (v > 0.0) {
                    audio_bitrate_kbps = (v > 10000.0) ? static_cast<uint32_t>(std::llround(v / 1000.0))
                                                       : static_cast<uint32_t>(std::llround(v));
                }
            }
        }

        collect_epr_fields(
            child,
            preset_name,
            format_hint,
            codec_hint,
            width,
            height,
            fps,
            video_bitrate_kbps,
            audio_sample_rate,
            audio_channels,
            audio_bitrate_kbps
        );
    }
}
#endif

} // namespace

NleStatus import_epr_preset_file(
    const char* input_epr_path_utf8,
    std::string& out_preset_json,
    InteropReport& out_report
) {
    out_preset_json.clear();
    out_report = InteropReport{};
    out_report.format = "epr";
    out_report.direction = "import";

    if (!input_epr_path_utf8 || input_epr_path_utf8[0] == '\0') {
        out_report.ok = false;
        out_report.summary = "Invalid input .epr path";
        return NLE_ERR_INVALID_ARG;
    }

#ifndef NLE_HAS_PUGIXML
    out_report.ok = false;
    out_report.summary = "pugixml is not enabled in this build";
    return NLE_ERR_UNSUPPORTED;
#else
    pugi::xml_document doc;
    const pugi::xml_parse_result pr = doc.load_file(input_epr_path_utf8);
    if (!pr) {
        out_report.ok = false;
        out_report.summary = std::string("Failed to parse Adobe .epr XML: ") + pr.description();
        return NLE_ERR_PARSE;
    }

    auto root = doc.first_child();
    if (!root) {
        out_report.ok = false;
        out_report.summary = "Empty .epr XML document";
        return NLE_ERR_PARSE;
    }

    std::string preset_name;
    std::string format_hint;
    std::string codec_hint;
    uint32_t width = 1920;
    uint32_t height = 1080;
    double fps = 30.0;
    uint32_t video_bitrate_kbps = 12000;
    uint32_t audio_sample_rate = 48000;
    uint32_t audio_channels = 2;
    uint32_t audio_bitrate_kbps = 192;

    collect_epr_fields(
        doc,
        preset_name,
        format_hint,
        codec_hint,
        width,
        height,
        fps,
        video_bitrate_kbps,
        audio_sample_rate,
        audio_channels,
        audio_bitrate_kbps
    );

    if (preset_name.empty()) {
        const std::string tag = to_lower_copy(root.name());
        if (tag != "premiereData" && tag != "premieredata" && tag != "exportpreset" && tag != "preset") {
            out_report.ok = false;
            out_report.summary = "Unrecognized .epr XML root element";
            return NLE_ERR_PARSE;
        }
        preset_name = "Imported Adobe EPR Preset";
    }

    const std::string combined = to_lower_copy(preset_name + " " + format_hint + " " + codec_hint);
    std::string container = "mp4";
    std::string video_codec = "h264";
    std::string audio_codec = "aac";
    std::string category = "Video";

    if (combined.find("prores") != std::string::npos || combined.find("quicktime") != std::string::npos ||
        combined.find("mov") != std::string::npos) {
        container = "mov";
        video_codec = "prores_422_proxy";
        audio_codec = "pcm_s24le";
        category = "Professional";
    } else if (combined.find("hevc") != std::string::npos || combined.find("h.265") != std::string::npos ||
               combined.find("h265") != std::string::npos) {
        container = "mp4";
        video_codec = "hevc";
        audio_codec = "aac";
    } else if (combined.find("vp9") != std::string::npos || combined.find("webm") != std::string::npos) {
        container = "webm";
        video_codec = "vp9";
        audio_codec = "opus";
    } else if (combined.find("gif") != std::string::npos) {
        container = "gif";
        video_codec = "gif";
        audio_codec = "none";
        category = "Image";
    } else if (combined.find("wav") != std::string::npos || combined.find("pcm") != std::string::npos) {
        container = "wav";
        video_codec = "none";
        audio_codec = "pcm_s24le";
        category = "Audio";
    } else if (combined.find("flac") != std::string::npos) {
        container = "flac";
        video_codec = "none";
        audio_codec = "flac";
        category = "Audio";
    } else if (combined.find("aac") != std::string::npos && combined.find("h.264") == std::string::npos &&
               combined.find("h264") == std::string::npos && combined.find("mp4") == std::string::npos) {
        container = "m4a";
        video_codec = "none";
        audio_codec = "aac";
        category = "Audio";
    }

    // Probe local LGPL-safe encoder capabilities and record fallback mapping
    NleEncoderCapabilities caps{};
    std::string resolved_backend = "fallback";
    bool requested_available = false;
    bool has_hw_for_family = false;
    if (nle_encoder_probe_capabilities(&caps) == NLE_OK) {
        for (uint32_t i = 0; i < caps.count && i < 24; ++i) {
            if (!caps.codecs[i].available) continue;
            const std::string fam = to_lower_copy(caps.codecs[i].family);
            const std::string cname = caps.codecs[i].codec_name;
            if ((video_codec == "h264" && fam == "h264") ||
                (video_codec == "hevc" && fam == "hevc") ||
                (video_codec == "prores_422_proxy" && fam == "prores") ||
                (video_codec == "vp9" && fam == "vp9") ||
                (video_codec == "gif" && fam == "gif")) {
                if (!requested_available || (caps.codecs[i].is_hardware && !has_hw_for_family)) {
                    resolved_backend = cname;
                    requested_available = true;
                    has_hw_for_family = (caps.codecs[i].is_hardware != 0);
                }
            }
        }
        if (video_codec != "none" && !requested_available) {
            out_report.add_warning(
                "Requested codec '" + video_codec +
                "' is unavailable in this LGPL FFmpeg runtime; downgraded to H.264/MPEG4 fallback."
            );
            video_codec = "h264";
            container = "mp4";
            if (audio_codec == "none") audio_codec = "aac";
        } else if (video_codec != "none" && !has_hw_for_family) {
            out_report.add_warning(
                "Hardware encoder unavailable for '" + video_codec + "'; mapped to LGPL software backend '" +
                resolved_backend + "'."
            );
        }
    }

    uint32_t fps_num = 30;
    uint32_t fps_den = 1;
    if (std::abs(fps - 29.97) < 0.05) {
        fps_num = 30000;
        fps_den = 1001;
    } else if (std::abs(fps - 23.976) < 0.05) {
        fps_num = 24000;
        fps_den = 1001;
    } else if (std::abs(fps - 59.94) < 0.05) {
        fps_num = 60000;
        fps_den = 1001;
    } else {
        fps_num = std::clamp<uint32_t>(static_cast<uint32_t>(std::llround(fps)), 1, 240);
        fps_den = 1;
    }

    const std::string preset_id = "epr_" + sanitize_id(preset_name);
    const std::string desc = "Imported from Adobe Media Encoder (.epr) -> " + resolved_backend;

    std::ostringstream oss;
    oss << "{\n"
        << "  \"id\": \"" << json_escape(preset_id) << "\",\n"
        << "  \"name\": \"" << json_escape(preset_name) << "\",\n"
        << "  \"category\": \"" << json_escape(category) << "\",\n"
        << "  \"description\": \"" << json_escape(desc) << "\",\n"
        << "  \"container\": \"" << json_escape(container) << "\",\n"
        << "  \"video_codec\": \"" << json_escape(video_codec) << "\",\n"
        << "  \"audio_codec\": \"" << json_escape(audio_codec) << "\",\n"
        << "  \"width\": " << width << ",\n"
        << "  \"height\": " << height << ",\n"
        << "  \"fps_num\": " << fps_num << ",\n"
        << "  \"fps_den\": " << fps_den << ",\n"
        << "  \"scale_mode\": \"fit_letterbox\",\n"
        << "  \"rate_control\": \"vbr\",\n"
        << "  \"video_bitrate_kbps\": " << std::clamp<uint32_t>(video_bitrate_kbps, 256, 200000) << ",\n"
        << "  \"crf\": 20,\n"
        << "  \"audio_sample_rate\": " << audio_sample_rate << ",\n"
        << "  \"audio_channels\": " << audio_channels << ",\n"
        << "  \"audio_bitrate_kbps\": " << std::clamp<uint32_t>(audio_bitrate_kbps, 64, 512) << ",\n"
        << "  \"burn_timecode\": false,\n"
        << "  \"watermark_text\": \"\",\n"
        << "  \"lut_cube_path\": \"\"\n"
        << "}";

    out_preset_json = oss.str();
    out_report.ok = true;
    out_report.summary = "Imported .epr preset '" + preset_name + "' (" + std::to_string(width) + "x" +
                         std::to_string(height) + ", " + container + "/" + video_codec + ")";
    return NLE_OK;
#endif
}

} // namespace nle::interop
