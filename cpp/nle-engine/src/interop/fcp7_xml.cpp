#include "interop/fcp7_xml.hpp"

#include <algorithm>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <sstream>
#include <unordered_map>

#ifdef NLE_HAS_PUGIXML
#include "pugixml.hpp"
#endif

namespace nle::interop {

namespace {

#ifdef NLE_HAS_PUGIXML
uint32_t parse_timebase(const pugi::xml_node& rate_node, uint32_t fallback, bool& out_ntsc) {
    if (!rate_node) return fallback;
    const uint32_t tb = rate_node.child("timebase").text().as_uint(fallback);
    const std::string ntsc_str = rate_node.child("ntsc").text().as_string("FALSE");
    out_ntsc = (ntsc_str == "TRUE" || ntsc_str == "true" || ntsc_str == "1");
    return (tb == 0) ? fallback : tb;
}

void write_rate_node(pugi::xml_node parent, uint32_t timebase, bool ntsc) {
    auto rate = parent.append_child("rate");
    rate.append_child("timebase").text().set(timebase);
    rate.append_child("ntsc").text().set(ntsc ? "TRUE" : "FALSE");
}

void parse_track_items(
    const pugi::xml_node& track_node,
    const std::string& kind,
    size_t track_index,
    uint32_t seq_tb,
    bool seq_ntsc,
    std::unordered_map<std::string, std::string>& file_id_to_path,
    InteropTrack& out_track
) {
    out_track.kind = kind;
    out_track.name = (kind == "video" ? "V" : "A") + std::to_string(track_index + 1);
    const std::string enabled_str = track_node.child("enabled").text().as_string("TRUE");
    out_track.muted = (enabled_str == "FALSE" || enabled_str == "false" || enabled_str == "0");
    const std::string locked_str = track_node.child("locked").text().as_string("FALSE");
    out_track.locked = (locked_str == "TRUE" || locked_str == "true" || locked_str == "1");

    int64_t pending_transition_ticks = 0;

    for (auto child : track_node.children()) {
        const std::string tag = child.name();
        if (tag == "transitionitem") {
            bool tr_ntsc = seq_ntsc;
            const uint32_t tr_tb = parse_timebase(child.child("rate"), seq_tb, tr_ntsc);
            const int64_t tr_start = child.child("start").text().as_llong(0);
            const int64_t tr_end = child.child("end").text().as_llong(0);
            const int64_t tr_dur_frames = std::max<int64_t>(0, tr_end - tr_start);
            const int64_t tr_dur_ticks = frames_to_ticks(tr_dur_frames, tr_tb, tr_ntsc);
            if (!out_track.clips.empty()) {
                out_track.clips.back().transition_out_ticks = tr_dur_ticks;
            }
            pending_transition_ticks = tr_dur_ticks;
        } else if (tag == "clipitem") {
            InteropClip clip;
            clip.name = child.child("name").text().as_string("Clip");
            bool clip_ntsc = seq_ntsc;
            const uint32_t clip_tb = parse_timebase(child.child("rate"), seq_tb, clip_ntsc);
            const int64_t start_f = child.child("start").text().as_llong(-1);
            const int64_t end_f = child.child("end").text().as_llong(-1);
            const int64_t in_f = child.child("in").text().as_llong(0);
            const int64_t out_f = child.child("out").text().as_llong(0);

            if (start_f >= 0 && end_f > start_f) {
                clip.start_ticks = frames_to_ticks(start_f, clip_tb, clip_ntsc);
                clip.duration_ticks = frames_to_ticks(end_f - start_f, clip_tb, clip_ntsc);
            } else if (out_f > in_f) {
                clip.start_ticks = 0;
                clip.duration_ticks = frames_to_ticks(out_f - in_f, clip_tb, clip_ntsc);
            }
            clip.source_in_ticks = frames_to_ticks(std::max<int64_t>(0, in_f), clip_tb, clip_ntsc);

            if (pending_transition_ticks > 0) {
                clip.transition_in_ticks = pending_transition_ticks;
                pending_transition_ticks = 0;
            }

            if (auto file_node = child.child("file")) {
                const std::string fid = file_node.attribute("id").as_string("");
                const std::string pathurl = file_node.child("pathurl").text().as_string("");
                if (!pathurl.empty()) {
                    const std::string decoded = file_url_to_path(pathurl);
                    clip.media_path = decoded;
                    if (!fid.empty()) {
                        file_id_to_path[fid] = decoded;
                    }
                } else if (!fid.empty()) {
                    auto it = file_id_to_path.find(fid);
                    if (it != file_id_to_path.end()) {
                        clip.media_path = it->second;
                    }
                }
            }

            // Extract basic Opacity / Basic Motion parameters & keyframes from <filter>
            for (auto filt : child.children("filter")) {
                auto eff = filt.child("effect");
                if (!eff) continue;
                const std::string eff_id = eff.child("effectid").text().as_string("");
                for (auto param : eff.children("parameter")) {
                    const std::string pid = param.child("parameterid").text().as_string("");
                    if (eff_id == "opacity" && pid == "opacity") {
                        const double pct = param.child("value").text().as_double(100.0);
                        clip.opacity = std::clamp(pct / 100.0, 0.0, 1.0);
                        for (auto kf : param.children("keyframe")) {
                            InteropKeyframe ikf;
                            const int64_t when_f = kf.child("when").text().as_llong(0);
                            ikf.time_ticks = frames_to_ticks(when_f, clip_tb, clip_ntsc);
                            ikf.value = std::clamp(kf.child("value").text().as_double(100.0) / 100.0, 0.0, 1.0);
                            clip.opacity_keyframes.push_back(ikf);
                        }
                    } else if (eff_id == "basic") {
                        if (pid == "scale") {
                            const double s = std::clamp(param.child("value").text().as_double(100.0) / 100.0, 0.05, 8.0);
                            clip.scale_x = s;
                            clip.scale_y = s;
                        } else if (pid == "rotation") {
                            clip.rotation_deg = param.child("value").text().as_double(0.0);
                        } else if (pid == "center") {
                            if (auto val = param.child("value")) {
                                clip.pos_x = val.child("horiz").text().as_double(0.0);
                                clip.pos_y = val.child("vert").text().as_double(0.0);
                            }
                        }
                    }
                }
            }

            if (clip.duration_ticks > 0) {
                out_track.clips.push_back(std::move(clip));
            }
        }
    }
}
#endif

} // namespace

NleStatus import_fcp7_xml_file(
    const char* input_xml_path_utf8,
    InteropTimeline& out_timeline,
    InteropReport& out_report
) {
    out_timeline = InteropTimeline{};
    out_report = InteropReport{};
    out_report.format = "fcp7_xml";
    out_report.direction = "import";

    if (!input_xml_path_utf8 || input_xml_path_utf8[0] == '\0') {
        out_report.ok = false;
        out_report.summary = "Invalid input FCP7 XML path";
        return NLE_ERR_INVALID_ARG;
    }

#ifndef NLE_HAS_PUGIXML
    out_report.ok = false;
    out_report.summary = "pugixml is not enabled in this build";
    return NLE_ERR_UNSUPPORTED;
#else
    pugi::xml_document doc;
    const pugi::xml_parse_result res = doc.load_file(input_xml_path_utf8);
    if (!res) {
        out_report.ok = false;
        out_report.summary = std::string("Failed to parse FCP7 XML: ") + res.description();
        return NLE_ERR_PARSE;
    }

    auto xmeml = doc.child("xmeml");
    if (!xmeml) {
        out_report.ok = false;
        out_report.summary = "Missing <xmeml> root element";
        return NLE_ERR_PARSE;
    }

    pugi::xml_node seq = xmeml.child("sequence");
    if (!seq) {
        if (auto proj = xmeml.child("project")) {
            if (auto children = proj.child("children")) {
                seq = children.child("sequence");
            }
        }
    }
    if (!seq) {
        out_report.ok = false;
        out_report.summary = "No <sequence> found inside FCP7 XML";
        return NLE_ERR_PARSE;
    }

    out_timeline.name = seq.child("name").text().as_string("Imported Sequence");
    bool seq_ntsc = false;
    const uint32_t seq_tb = parse_timebase(seq.child("rate"), 30, seq_ntsc);
    out_timeline.fps_num = seq_ntsc ? (seq_tb * 1000u) : seq_tb;
    out_timeline.fps_den = seq_ntsc ? 1001u : 1u;
    out_timeline.ntsc = seq_ntsc;

    auto media = seq.child("media");
    std::unordered_map<std::string, std::string> file_id_to_path;

    if (auto video = media.child("video")) {
        if (auto fmt = video.child("format").child("samplecharacteristics")) {
            out_timeline.width = fmt.child("width").text().as_uint(1920);
            out_timeline.height = fmt.child("height").text().as_uint(1080);
        }
        size_t vidx = 0;
        for (auto tr : video.children("track")) {
            InteropTrack it;
            parse_track_items(tr, "video", vidx++, seq_tb, seq_ntsc, file_id_to_path, it);
            out_timeline.tracks.push_back(std::move(it));
        }
    }
    if (auto audio = media.child("audio")) {
        size_t aidx = 0;
        for (auto tr : audio.children("track")) {
            InteropTrack it;
            parse_track_items(tr, "audio", aidx++, seq_tb, seq_ntsc, file_id_to_path, it);
            out_timeline.tracks.push_back(std::move(it));
        }
    }

    for (auto mk : seq.children("marker")) {
        InteropMarker im;
        im.name = mk.child("name").text().as_string("Marker");
        im.comment = mk.child("comment").text().as_string("");
        const int64_t in_f = mk.child("in").text().as_llong(0);
        const int64_t out_f = mk.child("out").text().as_llong(-1);
        im.time_ticks = frames_to_ticks(std::max<int64_t>(0, in_f), seq_tb, seq_ntsc);
        im.duration_ticks = (out_f > in_f) ? frames_to_ticks(out_f - in_f, seq_tb, seq_ntsc) : 0;
        out_timeline.markers.push_back(std::move(im));
    }

    size_t clip_total = 0;
    for (const auto& t : out_timeline.tracks) clip_total += t.clips.size();
    out_report.ok = true;
    out_report.summary = "Imported FCP7 XML '" + out_timeline.name + "' (" +
                         std::to_string(out_timeline.tracks.size()) + " tracks, " +
                         std::to_string(clip_total) + " clips, " +
                         std::to_string(out_timeline.markers.size()) + " markers)";
    return NLE_OK;
#endif
}

NleStatus export_fcp7_xml_file(
    const InteropTimeline& timeline,
    const char* output_xml_path_utf8,
    InteropReport& out_report
) {
    out_report = InteropReport{};
    out_report.format = "fcp7_xml";
    out_report.direction = "export";

    if (!output_xml_path_utf8 || output_xml_path_utf8[0] == '\0') {
        out_report.ok = false;
        out_report.summary = "Invalid output FCP7 XML path";
        return NLE_ERR_INVALID_ARG;
    }

#ifndef NLE_HAS_PUGIXML
    (void)timeline;
    out_report.ok = false;
    out_report.summary = "pugixml is not enabled in this build";
    return NLE_ERR_UNSUPPORTED;
#else
    pugi::xml_document doc;
    auto decl = doc.prepend_child(pugi::node_declaration);
    decl.append_attribute("version") = "1.0";
    decl.append_attribute("encoding") = "UTF-8";

    auto xmeml = doc.append_child("xmeml");
    xmeml.append_attribute("version") = "4";

    const bool ntsc = timeline.ntsc || (timeline.fps_den == 1001u);
    uint32_t tb = (timeline.fps_den == 1001u && timeline.fps_num >= 1000u)
                      ? (timeline.fps_num / 1000u)
                      : ((timeline.fps_den > 0) ? (timeline.fps_num / timeline.fps_den) : 30u);
    if (tb == 0) tb = 30u;

    int64_t seq_end_ticks = 0;
    for (const auto& tr : timeline.tracks) {
        for (const auto& cl : tr.clips) {
            seq_end_ticks = std::max(seq_end_ticks, cl.start_ticks + cl.duration_ticks);
        }
    }
    const int64_t seq_dur_frames = std::max<int64_t>(1, ticks_to_frames(seq_end_ticks, tb, ntsc));

    auto seq = xmeml.append_child("sequence");
    seq.append_attribute("id") = "sequence-1";
    seq.append_child("name").text().set(timeline.name.c_str());
    seq.append_child("duration").text().set(static_cast<long long>(seq_dur_frames));
    write_rate_node(seq, tb, ntsc);

    auto tc = seq.append_child("timecode");
    write_rate_node(tc, tb, ntsc);
    tc.append_child("string").text().set("00:00:00:00");
    tc.append_child("frame").text().set(0);
    tc.append_child("displayformat").text().set(ntsc ? "DF" : "NDF");

    auto media = seq.append_child("media");
    auto video_node = media.append_child("video");
    auto vfmt = video_node.append_child("format").append_child("samplecharacteristics");
    write_rate_node(vfmt, tb, ntsc);
    vfmt.append_child("width").text().set(timeline.width > 0 ? timeline.width : 1920u);
    vfmt.append_child("height").text().set(timeline.height > 0 ? timeline.height : 1080u);
    vfmt.append_child("anamorphic").text().set("FALSE");
    vfmt.append_child("pixelaspectratio").text().set("square");
    vfmt.append_child("fielddominance").text().set("none");

    auto audio_node = media.append_child("audio");
    auto afmt = audio_node.append_child("format").append_child("samplecharacteristics");
    afmt.append_child("depth").text().set(16);
    afmt.append_child("samplerate").text().set(48000);

    std::unordered_map<std::string, std::string> path_to_file_id;
    size_t clip_counter = 1;
    size_t file_counter = 1;

    auto emit_track = [&](pugi::xml_node parent, const InteropTrack& tr, bool is_audio) {
        auto tr_node = parent.append_child("track");
        tr_node.append_child("enabled").text().set(tr.muted ? "FALSE" : "TRUE");
        tr_node.append_child("locked").text().set(tr.locked ? "TRUE" : "FALSE");

        for (size_t ci = 0; ci < tr.clips.size(); ++ci) {
            const auto& cl = tr.clips[ci];
            const int64_t start_f = ticks_to_frames(cl.start_ticks, tb, ntsc);
            const int64_t dur_f = std::max<int64_t>(1, ticks_to_frames(cl.duration_ticks, tb, ntsc));
            const int64_t end_f = start_f + dur_f;
            const int64_t in_f = std::max<int64_t>(0, ticks_to_frames(cl.source_in_ticks, tb, ntsc));
            const int64_t out_f = in_f + dur_f;

            auto cnode = tr_node.append_child("clipitem");
            const std::string cid = "clipitem-" + std::to_string(clip_counter++);
            cnode.append_attribute("id") = cid.c_str();
            cnode.append_child("name").text().set(cl.name.c_str());
            cnode.append_child("enabled").text().set("TRUE");
            cnode.append_child("duration").text().set(static_cast<long long>(dur_f));
            write_rate_node(cnode, tb, ntsc);
            cnode.append_child("start").text().set(static_cast<long long>(start_f));
            cnode.append_child("end").text().set(static_cast<long long>(end_f));
            cnode.append_child("in").text().set(static_cast<long long>(in_f));
            cnode.append_child("out").text().set(static_cast<long long>(out_f));

            // File reference (deduplicated by media_path per FCP7 spec)
            auto fnode = cnode.append_child("file");
            auto it = path_to_file_id.find(cl.media_path);
            if (!cl.media_path.empty() && it != path_to_file_id.end()) {
                fnode.append_attribute("id") = it->second.c_str();
            } else {
                const std::string fid = "file-" + std::to_string(file_counter++);
                fnode.append_attribute("id") = fid.c_str();
                fnode.append_child("name").text().set(cl.name.c_str());
                fnode.append_child("pathurl").text().set(path_to_file_url(cl.media_path).c_str());
                write_rate_node(fnode, tb, ntsc);
                fnode.append_child("duration").text().set(static_cast<long long>(out_f));
                auto fm = fnode.append_child("media");
                if (!is_audio) {
                    auto fvs = fm.append_child("video").append_child("samplecharacteristics");
                    fvs.append_child("width").text().set(timeline.width > 0 ? timeline.width : 1920u);
                    fvs.append_child("height").text().set(timeline.height > 0 ? timeline.height : 1080u);
                } else {
                    auto fas = fm.append_child("audio").append_child("samplecharacteristics");
                    fas.append_child("samplerate").text().set(48000);
                    fas.append_child("channelcount").text().set(2);
                }
                if (!cl.media_path.empty()) {
                    path_to_file_id[cl.media_path] = fid;
                }
            }

            // Video Opacity & Basic Motion filters
            if (!is_audio) {
                if (std::abs(cl.opacity - 1.0) > 1e-4 || !cl.opacity_keyframes.empty()) {
                    auto eff = cnode.append_child("filter").append_child("effect");
                    eff.append_child("name").text().set("Opacity");
                    eff.append_child("effectid").text().set("opacity");
                    eff.append_child("effectcategory").text().set("motion");
                    eff.append_child("effecttype").text().set("motion");
                    auto p = eff.append_child("parameter");
                    p.append_child("parameterid").text().set("opacity");
                    p.append_child("name").text().set("opacity");
                    p.append_child("value").text().set(cl.opacity * 100.0);
                    for (const auto& kf : cl.opacity_keyframes) {
                        auto kn = p.append_child("keyframe");
                        kn.append_child("when").text().set(static_cast<long long>(ticks_to_frames(kf.time_ticks, tb, ntsc)));
                        kn.append_child("value").text().set(kf.value * 100.0);
                    }
                }
                if (std::abs(cl.scale_x - 1.0) > 1e-4 || std::abs(cl.rotation_deg) > 1e-4 ||
                    std::abs(cl.pos_x) > 1e-4 || std::abs(cl.pos_y) > 1e-4) {
                    auto eff = cnode.append_child("filter").append_child("effect");
                    eff.append_child("name").text().set("Basic Motion");
                    eff.append_child("effectid").text().set("basic");
                    eff.append_child("effectcategory").text().set("motion");
                    eff.append_child("effecttype").text().set("motion");
                    auto ps = eff.append_child("parameter");
                    ps.append_child("parameterid").text().set("scale");
                    ps.append_child("value").text().set(cl.scale_x * 100.0);
                    auto pr = eff.append_child("parameter");
                    pr.append_child("parameterid").text().set("rotation");
                    pr.append_child("value").text().set(cl.rotation_deg);
                    auto pc = eff.append_child("parameter");
                    pc.append_child("parameterid").text().set("center");
                    auto pv = pc.append_child("value");
                    pv.append_child("horiz").text().set(cl.pos_x);
                    pv.append_child("vert").text().set(cl.pos_y);
                }
            }

            if (cl.transition_out_ticks > 0) {
                const int64_t tr_frames = std::max<int64_t>(1, ticks_to_frames(cl.transition_out_ticks, tb, ntsc));
                const int64_t half = tr_frames / 2;
                auto tr_item = tr_node.append_child("transitionitem");
                write_rate_node(tr_item, tb, ntsc);
                tr_item.append_child("start").text().set(static_cast<long long>(std::max<int64_t>(0, end_f - half)));
                tr_item.append_child("end").text().set(static_cast<long long>(std::max<int64_t>(0, end_f - half) + tr_frames));
                tr_item.append_child("alignment").text().set("center");
                auto eff = tr_item.append_child("effect");
                eff.append_child("name").text().set(is_audio ? "Cross Fade (+3dB)" : "Cross Dissolve");
                eff.append_child("effectid").text().set(is_audio ? "KGAudioTransCrossFade3dB" : "Cross Dissolve");
                eff.append_child("effecttype").text().set("transition");
            }
        }
    };

    for (const auto& tr : timeline.tracks) {
        if (tr.kind == "audio") {
            emit_track(audio_node, tr, true);
        } else {
            emit_track(video_node, tr, false);
        }
    }

    for (const auto& mk : timeline.markers) {
        auto mnode = seq.append_child("marker");
        mnode.append_child("name").text().set(mk.name.c_str());
        mnode.append_child("comment").text().set(mk.comment.c_str());
        const int64_t in_f = ticks_to_frames(mk.time_ticks, tb, ntsc);
        const int64_t out_f = (mk.duration_ticks > 0) ? (in_f + ticks_to_frames(mk.duration_ticks, tb, ntsc)) : -1;
        mnode.append_child("in").text().set(static_cast<long long>(in_f));
        mnode.append_child("out").text().set(static_cast<long long>(out_f));
    }

    if (!doc.save_file(output_xml_path_utf8, "  ", pugi::format_default, pugi::encoding_utf8)) {
        out_report.ok = false;
        out_report.summary = "Failed to save FCP7 XML file";
        return NLE_ERR_IO;
    }

    out_report.ok = true;
    out_report.summary = "Exported FCP7 XML v4 (" + std::to_string(timeline.tracks.size()) +
                         " tracks, " + std::to_string(timeline.markers.size()) + " markers)";
    return NLE_OK;
#endif
}

} // namespace nle::interop
