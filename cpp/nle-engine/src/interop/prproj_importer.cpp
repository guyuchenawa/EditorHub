#include "interop/prproj_importer.hpp"

#include <algorithm>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <set>
#include <sstream>
#include <unordered_map>

#ifdef NLE_HAS_PUGIXML
#include "pugixml.hpp"
#endif

namespace nle::interop {

namespace {

#ifdef NLE_HAS_PUGIXML
// Premiere Pro internal timebase: 254,016,000,000 ticks per second
constexpr double kPremiereTicksPerSecond = 254016000000.0;

int64_t pr_ticks_to_nle_ticks(int64_t pr_ticks) noexcept {
    if (pr_ticks <= 0) return 0;
    const double seconds = static_cast<double>(pr_ticks) / kPremiereTicksPerSecond;
    return static_cast<int64_t>(std::llround(seconds * static_cast<double>(kTicksPerSecond)));
}
#endif

} // namespace

NleStatus import_prproj_file(
    const char* input_prproj_path_utf8,
    InteropTimeline& out_timeline,
    InteropReport& out_report
) {
    out_timeline = InteropTimeline{};
    out_report = InteropReport{};
    out_report.format = "prproj";
    out_report.direction = "import";

    if (!input_prproj_path_utf8 || input_prproj_path_utf8[0] == '\0') {
        out_report.ok = false;
        out_report.summary = "Invalid input .prproj path";
        return NLE_ERR_INVALID_ARG;
    }

#ifndef NLE_HAS_PUGIXML
    out_report.ok = false;
    out_report.summary = "pugixml is not enabled in this build";
    return NLE_ERR_UNSUPPORTED;
#else
    std::ifstream in(input_prproj_path_utf8, std::ios::binary | std::ios::ate);
    if (!in.is_open()) {
        out_report.ok = false;
        out_report.summary = "Unable to open .prproj file";
        return NLE_ERR_IO;
    }
    const std::streamoff sz = in.tellg();
    if (sz < 16 || sz > 128LL * 1024LL * 1024LL) {
        out_report.ok = false;
        out_report.summary = "Truncated or oversized .prproj file";
        return NLE_ERR_PARSE;
    }
    std::vector<uint8_t> raw(static_cast<size_t>(sz));
    in.seekg(0, std::ios::beg);
    in.read(reinterpret_cast<char*>(raw.data()), sz);
    if (!in) {
        out_report.ok = false;
        out_report.summary = "Failed to read .prproj bytes";
        return NLE_ERR_IO;
    }

    std::vector<uint8_t> xml_bytes;
    if (raw.size() >= 2 && raw[0] == 0x1Fu && raw[1] == 0x8Bu) {
        if (!has_miniz()) {
            out_report.ok = false;
            out_report.summary = "miniz is required to decompress Gzip .prproj files";
            return NLE_ERR_UNSUPPORTED;
        }
        if (!inflate_gzip_buffer(raw.data(), raw.size(), xml_bytes)) {
            out_report.ok = false;
            out_report.summary = "Failed to decompress Gzip .prproj archive (corrupt or truncated)";
            return NLE_ERR_PARSE;
        }
    } else {
        xml_bytes = std::move(raw);
    }

    pugi::xml_document doc;
    const pugi::xml_parse_result pr = doc.load_buffer(xml_bytes.data(), xml_bytes.size());
    if (!pr) {
        out_report.ok = false;
        out_report.summary = std::string("Invalid XML inside .prproj: ") + pr.description();
        return NLE_ERR_PARSE;
    }

    auto root = doc.child("PremiereData");
    if (!root) {
        out_report.ok = false;
        out_report.summary = "Missing <PremiereData> root element in .prproj";
        return NLE_ERR_PARSE;
    }

    out_report.add_warning(
        "Best-effort .prproj read-only import: export back to Premiere Pro via FCP7 XML (.xml)."
    );

    // 1. Collect Media object IDs -> ActualMediaFilePath
    std::unordered_map<std::string, std::string> media_paths;
    std::vector<std::string> all_media_paths;
    for (auto node : root.children("Media")) {
        const std::string oid = node.attribute("ObjectID").as_string("");
        std::string path = node.child("ActualMediaFilePath").text().as_string("");
        if (path.empty()) {
            path = node.child("FilePath").text().as_string("");
        }
        if (!path.empty()) {
            if (!oid.empty()) media_paths[oid] = path;
            all_media_paths.push_back(path);
        }
    }

    // 2. Locate first Sequence for name / frame size / frame rate
    if (auto seq = root.child("Sequence")) {
        const std::string sname = seq.child("Name").text().as_string("Premiere Sequence");
        if (!sname.empty()) out_timeline.name = sname;
        const std::string frame_rect = seq.child("FrameRect").text().as_string("");
        if (!frame_rect.empty()) {
            // Format: "0,0,1920,1080"
            int x0 = 0, y0 = 0, w = 1920, h = 1080;
            if (std::sscanf(frame_rect.c_str(), "%d,%d,%d,%d", &x0, &y0, &w, &h) == 4 && w > 0 && h > 0) {
                out_timeline.width = static_cast<uint32_t>(w);
                out_timeline.height = static_cast<uint32_t>(h);
            }
        }
        const int64_t frame_rate_pr = seq.child("FrameRate").text().as_llong(0);
        if (frame_rate_pr > 0) {
            const double fps = kPremiereTicksPerSecond / static_cast<double>(frame_rate_pr);
            if (std::abs(fps - 29.97) < 0.05) {
                out_timeline.fps_num = 30000;
                out_timeline.fps_den = 1001;
                out_timeline.ntsc = true;
            } else if (std::abs(fps - 23.976) < 0.05) {
                out_timeline.fps_num = 24000;
                out_timeline.fps_den = 1001;
                out_timeline.ntsc = true;
            } else if (fps >= 1.0 && fps <= 240.0) {
                out_timeline.fps_num = static_cast<uint32_t>(std::llround(fps));
                out_timeline.fps_den = 1;
                out_timeline.ntsc = false;
            }
        }
    }

    // 3. Extract VideoClipTrackItem & AudioClipTrackItem placements
    InteropTrack v1;
    v1.name = "V1";
    v1.kind = "video";
    InteropTrack a1;
    a1.name = "A1";
    a1.kind = "audio";

    auto extract_track_item = [&](const pugi::xml_node& item, InteropTrack& target, size_t idx) {
        auto base = item.child("ClipTrackItem");
        if (!base) base = item;
        auto ti = base.child("TrackItem");
        if (!ti) ti = base;

        const int64_t start_pr = ti.child("Start").text().as_llong(0);
        const int64_t end_pr = ti.child("End").text().as_llong(0);
        if (end_pr <= start_pr) return;

        InteropClip cl;
        cl.name = ti.child("Name").text().as_string("");
        if (cl.name.empty()) {
            cl.name = (target.kind == "audio" ? "PR Audio " : "PR Clip ") + std::to_string(idx + 1);
        }
        cl.start_ticks = pr_ticks_to_nle_ticks(start_pr);
        cl.duration_ticks = std::max<int64_t>(1, pr_ticks_to_nle_ticks(end_pr - start_pr));
        const int64_t in_pr = base.child("InPoint").text().as_llong(0);
        cl.source_in_ticks = pr_ticks_to_nle_ticks(in_pr);

        const std::string media_ref = base.child("MediaRef").attribute("ObjectRef").as_string("");
        if (!media_ref.empty()) {
            auto it = media_paths.find(media_ref);
            if (it != media_paths.end()) cl.media_path = it->second;
        }
        if (cl.media_path.empty()) {
            const std::string inline_path = base.child("ActualMediaFilePath").text().as_string("");
            if (!inline_path.empty()) {
                cl.media_path = inline_path;
            } else if (idx < all_media_paths.size()) {
                cl.media_path = all_media_paths[idx];
            }
        }
        target.clips.push_back(std::move(cl));
    };

    size_t v_idx = 0;
    for (auto item : root.children("VideoClipTrackItem")) {
        extract_track_item(item, v1, v_idx++);
    }
    size_t a_idx = 0;
    for (auto item : root.children("AudioClipTrackItem")) {
        extract_track_item(item, a1, a_idx++);
    }

    // 4. Detect unsupported Adobe proprietary effects / components and summarize into warnings
    std::set<std::string> unsupported_fx;
    for (auto node : root.children()) {
        const std::string tag = node.name();
        if (tag == "VideoFilterComponent" || tag == "AudioFilterComponent" || tag == "Component") {
            const std::string match_name = node.child("MatchName").text().as_string("");
            const std::string disp_name = node.child("DisplayName").text().as_string("");
            const std::string label = !disp_name.empty() ? disp_name : match_name;
            if (!label.empty() &&
                label.find("AE.ADBE Motion") == std::string::npos &&
                label.find("AE.ADBE Opacity") == std::string::npos &&
                label != "Motion" && label != "Opacity") {
                unsupported_fx.insert(label);
            }
        }
    }
    for (const auto& fx : unsupported_fx) {
        out_report.add_warning("Unsupported Premiere proprietary effect skipped: " + fx);
    }

    if (!v1.clips.empty()) out_timeline.tracks.push_back(std::move(v1));
    if (!a1.clips.empty()) out_timeline.tracks.push_back(std::move(a1));

    out_report.ok = true;
    out_report.summary = "Best-effort imported .prproj '" + out_timeline.name + "' (" +
                         std::to_string(all_media_paths.size()) + " media refs, " +
                         std::to_string(out_timeline.tracks.size()) + " tracks)";
    return NLE_OK;
#endif
}

} // namespace nle::interop
