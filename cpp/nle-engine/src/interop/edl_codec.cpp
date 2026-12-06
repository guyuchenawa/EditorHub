#include "interop/edl_codec.hpp"

#include <algorithm>
#include <cctype>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <sstream>
#include <string>

namespace nle::interop {

namespace {

std::string trim_ws(const std::string& s) {
    size_t a = 0;
    while (a < s.size() && std::isspace(static_cast<unsigned char>(s[a]))) ++a;
    size_t b = s.size();
    while (b > a && std::isspace(static_cast<unsigned char>(s[b - 1]))) --b;
    return s.substr(a, b - a);
}

bool parse_timecode_frames(const std::string& tc, uint32_t fps, int64_t& out_frames) {
    if (tc.size() != 11) return false;
    if ((tc[2] != ':' && tc[2] != ';') || (tc[5] != ':' && tc[5] != ';') || (tc[8] != ':' && tc[8] != ';')) {
        return false;
    }
    auto digits2 = [&](size_t idx, int& val) -> bool {
        if (!std::isdigit(static_cast<unsigned char>(tc[idx])) ||
            !std::isdigit(static_cast<unsigned char>(tc[idx + 1]))) {
            return false;
        }
        val = (tc[idx] - '0') * 10 + (tc[idx + 1] - '0');
        return true;
    };
    int hh = 0, mm = 0, ss = 0, ff = 0;
    if (!digits2(0, hh) || !digits2(3, mm) || !digits2(6, ss) || !digits2(9, ff)) return false;
    if (mm >= 60 || ss >= 60 || ff >= static_cast<int>(fps)) return false;
    out_frames = (static_cast<int64_t>(hh) * 3600 + static_cast<int64_t>(mm) * 60 + static_cast<int64_t>(ss)) *
                     static_cast<int64_t>(fps) +
                 static_cast<int64_t>(ff);
    return true;
}

std::string format_timecode_frames(int64_t total_frames, uint32_t fps, bool drop_frame) {
    if (fps == 0) fps = 30;
    if (total_frames < 0) total_frames = 0;
    const int64_t ff = total_frames % static_cast<int64_t>(fps);
    const int64_t total_sec = total_frames / static_cast<int64_t>(fps);
    const int64_t ss = total_sec % 60;
    const int64_t mm = (total_sec / 60) % 60;
    const int64_t hh = (total_sec / 3600) % 100;
    char buf[16];
    const char sep = drop_frame ? ';' : ':';
    std::snprintf(
        buf,
        sizeof(buf),
        "%02lld:%02lld:%02lld%c%02lld",
        static_cast<long long>(hh),
        static_cast<long long>(mm),
        static_cast<long long>(ss),
        sep,
        static_cast<long long>(ff)
    );
    return std::string(buf);
}

} // namespace

NleStatus import_edl_file(
    const char* input_edl_path_utf8,
    InteropTimeline& out_timeline,
    InteropReport& out_report
) {
    out_timeline = InteropTimeline{};
    out_report = InteropReport{};
    out_report.format = "edl";
    out_report.direction = "import";

    if (!input_edl_path_utf8 || input_edl_path_utf8[0] == '\0') {
        out_report.ok = false;
        out_report.summary = "Invalid input EDL path";
        return NLE_ERR_INVALID_ARG;
    }

    std::ifstream in(input_edl_path_utf8);
    if (!in.is_open()) {
        out_report.ok = false;
        out_report.summary = "Unable to open EDL file";
        return NLE_ERR_IO;
    }

    const uint32_t fps = 30;
    out_timeline.fps_num = fps;
    out_timeline.fps_den = 1;
    out_timeline.ntsc = false;

    InteropTrack v1;
    v1.name = "V1";
    v1.kind = "video";
    InteropTrack a1;
    a1.name = "A1";
    a1.kind = "audio";

    std::string line;
    bool has_any_event = false;
    InteropClip* last_clip = nullptr;

    while (std::getline(in, line)) {
        const std::string t = trim_ws(line);
        if (t.empty()) continue;

        if (t.rfind("TITLE:", 0) == 0) {
            out_timeline.name = trim_ws(t.substr(6));
            continue;
        }
        if (t.rfind("FCM:", 0) == 0) {
            if (t.find("DROP FRAME") != std::string::npos && t.find("NON-DROP") == std::string::npos) {
                out_timeline.ntsc = true;
                out_timeline.fps_num = 30000;
                out_timeline.fps_den = 1001;
            }
            continue;
        }
        if (t[0] == '*') {
            if (last_clip) {
                const std::string body = trim_ws(t.substr(1));
                if (body.rfind("FROM CLIP NAME:", 0) == 0) {
                    last_clip->name = trim_ws(body.substr(15));
                } else if (body.rfind("SOURCE FILE:", 0) == 0) {
                    last_clip->media_path = trim_ws(body.substr(12));
                }
            }
            continue;
        }

        // Standard CMX 3600 event line:
        // 001  AX       V     C        00:00:00:00 00:00:03:00 00:00:00:00 00:00:03:00
        // 002  AX       V     D    015 00:00:01:00 00:00:04:00 00:00:03:00 00:00:06:00
        std::istringstream iss(t);
        std::vector<std::string> toks;
        std::string tok;
        while (iss >> tok) toks.push_back(tok);
        if (toks.size() < 8) continue;

        bool event_num_ok = !toks[0].empty();
        for (char c : toks[0]) {
            if (!std::isdigit(static_cast<unsigned char>(c))) {
                event_num_ok = false;
                break;
            }
        }
        if (!event_num_ok) continue;

        const std::string& reel = toks[1];
        const std::string& track_ch = toks[2];
        const std::string& trans = toks[3];

        size_t tc_idx = 4;
        int64_t dissolve_frames = 0;
        if (trans == "D" || trans == "W" || trans.rfind("W", 0) == 0) {
            if (toks.size() < 9) continue;
            dissolve_frames = std::max<int64_t>(0, std::strtoll(toks[4].c_str(), nullptr, 10));
            tc_idx = 5;
        } else if (trans != "C") {
            continue;
        }
        if (tc_idx + 3 >= toks.size()) continue;

        int64_t src_in_f = 0, src_out_f = 0, rec_in_f = 0, rec_out_f = 0;
        if (!parse_timecode_frames(toks[tc_idx + 0], fps, src_in_f) ||
            !parse_timecode_frames(toks[tc_idx + 1], fps, src_out_f) ||
            !parse_timecode_frames(toks[tc_idx + 2], fps, rec_in_f) ||
            !parse_timecode_frames(toks[tc_idx + 3], fps, rec_out_f)) {
            continue;
        }
        if (rec_out_f <= rec_in_f) continue;

        InteropClip clip;
        clip.name = reel;
        clip.start_ticks = frames_to_ticks(rec_in_f, fps, out_timeline.ntsc);
        clip.duration_ticks = frames_to_ticks(rec_out_f - rec_in_f, fps, out_timeline.ntsc);
        clip.source_in_ticks = frames_to_ticks(src_in_f, fps, out_timeline.ntsc);
        if (dissolve_frames > 0) {
            clip.transition_in_ticks = frames_to_ticks(dissolve_frames, fps, out_timeline.ntsc);
        }

        const bool is_audio_only = (!track_ch.empty() && track_ch[0] == 'A');
        if (is_audio_only) {
            a1.clips.push_back(std::move(clip));
            last_clip = &a1.clips.back();
        } else {
            v1.clips.push_back(std::move(clip));
            last_clip = &v1.clips.back();
        }
        has_any_event = true;
    }

    if (!has_any_event) {
        out_report.ok = false;
        out_report.summary = "No valid CMX 3600 edit events found in EDL";
        return NLE_ERR_PARSE;
    }

    if (!v1.clips.empty()) out_timeline.tracks.push_back(std::move(v1));
    if (!a1.clips.empty()) out_timeline.tracks.push_back(std::move(a1));

    out_report.ok = true;
    out_report.summary = "Imported CMX 3600 EDL '" + out_timeline.name + "' (" +
                         std::to_string(out_timeline.tracks.size()) + " tracks)";
    return NLE_OK;
}

NleStatus export_edl_file(
    const InteropTimeline& timeline,
    const char* output_edl_path_utf8,
    InteropReport& out_report
) {
    out_report = InteropReport{};
    out_report.format = "edl";
    out_report.direction = "export";

    if (!output_edl_path_utf8 || output_edl_path_utf8[0] == '\0') {
        out_report.ok = false;
        out_report.summary = "Invalid output EDL path";
        return NLE_ERR_INVALID_ARG;
    }

    std::ofstream out(output_edl_path_utf8, std::ios::trunc);
    if (!out.is_open()) {
        out_report.ok = false;
        out_report.summary = "Unable to open EDL output file";
        return NLE_ERR_IO;
    }

    const uint32_t fps = (timeline.fps_den > 0 && timeline.fps_num / timeline.fps_den > 0)
                             ? (timeline.fps_num / timeline.fps_den)
                             : 30u;
    const bool df = timeline.ntsc;

    out << "TITLE: " << (timeline.name.empty() ? "EditorHub Sequence" : timeline.name) << "\n";
    out << "FCM: " << (df ? "DROP FRAME" : "NON-DROP FRAME") << "\n\n";

    int event_num = 1;
    for (const auto& tr : timeline.tracks) {
        const char* ch_code = (tr.kind == "audio") ? "AA" : "V ";
        for (const auto& cl : tr.clips) {
            const int64_t rec_in = ticks_to_frames(cl.start_ticks, fps, df);
            const int64_t dur_f = std::max<int64_t>(1, ticks_to_frames(cl.duration_ticks, fps, df));
            const int64_t rec_out = rec_in + dur_f;
            const int64_t src_in = std::max<int64_t>(0, ticks_to_frames(cl.source_in_ticks, fps, df));
            const int64_t src_out = src_in + dur_f;

            char ev[16];
            std::snprintf(ev, sizeof(ev), "%03d", event_num++);
            const std::string s_in = format_timecode_frames(src_in, fps, df);
            const std::string s_out = format_timecode_frames(src_out, fps, df);
            const std::string r_in = format_timecode_frames(rec_in, fps, df);
            const std::string r_out = format_timecode_frames(rec_out, fps, df);

            if (cl.transition_in_ticks > 0) {
                const int64_t df_len = std::clamp<int64_t>(ticks_to_frames(cl.transition_in_ticks, fps, df), 1, 999);
                char dstr[16];
                std::snprintf(dstr, sizeof(dstr), "D    %03lld", static_cast<long long>(df_len));
                out << ev << "  AX       " << ch_code << "    " << dstr << " "
                    << s_in << " " << s_out << " " << r_in << " " << r_out << "\n";
            } else {
                out << ev << "  AX       " << ch_code << "    C        "
                    << s_in << " " << s_out << " " << r_in << " " << r_out << "\n";
            }
            if (!cl.name.empty()) {
                out << "* FROM CLIP NAME: " << cl.name << "\n";
            }
            if (!cl.media_path.empty()) {
                out << "* SOURCE FILE: " << cl.media_path << "\n";
            }
            out << "\n";
        }
    }

    if (!out.good()) {
        out_report.ok = false;
        out_report.summary = "I/O error writing EDL file";
        return NLE_ERR_IO;
    }

    out_report.ok = true;
    out_report.summary = "Exported CMX 3600 EDL (" + std::to_string(event_num - 1) + " events)";
    return NLE_OK;
}

} // namespace nle::interop
