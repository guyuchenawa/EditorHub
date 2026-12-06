#include "interop/sesx_codec.hpp"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <fstream>
#include <string>
#include <unordered_map>

#ifdef NLE_HAS_PUGIXML
#include "pugixml.hpp"
#endif

namespace nle::interop {

namespace {

void write_le16(std::vector<uint8_t>& out, uint16_t v) {
    out.push_back(static_cast<uint8_t>(v & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 8) & 0xFFu));
}

void write_le32(std::vector<uint8_t>& out, uint32_t v) {
    out.push_back(static_cast<uint8_t>(v & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 8) & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 16) & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 24) & 0xFFu));
}

#ifdef NLE_HAS_PUGIXML
double linear_to_db(double lin) noexcept {
    if (lin <= 1e-6) return -96.0;
    return 20.0 * std::log10(lin);
}

double db_to_linear(double db) noexcept {
    if (db <= -96.0) return 0.0;
    return std::pow(10.0, db / 20.0);
}
#endif

} // namespace

NleStatus import_sesx_file(
    const char* input_sesx_path_utf8,
    InteropAudioSession& out_session,
    InteropReport& out_report
) {
    out_session = InteropAudioSession{};
    out_report = InteropReport{};
    out_report.format = "sesx";
    out_report.direction = "import";

    if (!input_sesx_path_utf8 || input_sesx_path_utf8[0] == '\0') {
        out_report.ok = false;
        out_report.summary = "Invalid input .sesx path";
        return NLE_ERR_INVALID_ARG;
    }

#ifndef NLE_HAS_PUGIXML
    out_report.ok = false;
    out_report.summary = "pugixml is not enabled in this build";
    return NLE_ERR_UNSUPPORTED;
#else
    pugi::xml_document doc;
    const pugi::xml_parse_result pr = doc.load_file(input_sesx_path_utf8);
    if (!pr) {
        out_report.ok = false;
        out_report.summary = std::string("Failed to parse Audition .sesx XML: ") + pr.description();
        return NLE_ERR_PARSE;
    }

    auto sesx = doc.child("sesx");
    if (!sesx) {
        out_report.ok = false;
        out_report.summary = "Missing <sesx> root element";
        return NLE_ERR_PARSE;
    }

    auto session = sesx.child("session");
    if (!session) {
        out_report.ok = false;
        out_report.summary = "Missing <session> element inside .sesx";
        return NLE_ERR_PARSE;
    }

    out_session.name = session.attribute("name").as_string("Audition Session");
    out_session.sample_rate = std::clamp<uint32_t>(session.attribute("sampleRate").as_uint(48000), 8000, 192000);
    out_session.bit_depth = std::clamp<uint32_t>(session.attribute("bitDepth").as_uint(32), 16, 32);

    // Map <files><file id="..." absolutePath="..." relativePath="..."/>
    std::unordered_map<std::string, std::string> file_map;
    if (auto files = sesx.child("files")) {
        for (auto fn : files.children("file")) {
            const std::string id = fn.attribute("id").as_string("");
            std::string path = fn.attribute("absolutePath").as_string("");
            if (path.empty()) path = fn.attribute("relativePath").as_string("");
            if (!id.empty() && !path.empty()) {
                file_map[id] = path;
            }
        }
    }

    size_t clip_total = 0;
    if (auto tracks = session.child("tracks")) {
        size_t idx = 1;
        for (auto at : tracks.children("audioTrack")) {
            InteropAudioTrack tr;
            if (auto tp = at.child("trackParameters")) {
                tr.name = tp.child("name").text().as_string("");
            }
            if (tr.name.empty()) {
                tr.name = at.attribute("name").as_string("");
            }
            if (tr.name.empty()) {
                tr.name = "Audio " + std::to_string(idx);
            }
            ++idx;

            if (auto tap = at.child("trackAudioParameters")) {
                const std::string mute_s = tap.attribute("mute").as_string("false");
                const std::string solo_s = tap.attribute("solo").as_string("false");
                tr.muted = (mute_s == "true" || mute_s == "1");
                tr.solo = (solo_s == "true" || solo_s == "1");
                if (auto vol = tap.child("component").attribute("volume")) {
                    tr.gain_db = vol.as_double(0.0);
                }
                if (auto pan = tap.attribute("pan")) {
                    tr.pan = std::clamp(pan.as_double(0.0), -1.0, 1.0);
                }
            } else {
                tr.muted = at.attribute("mute").as_bool(false);
                tr.solo = at.attribute("solo").as_bool(false);
                tr.gain_db = at.attribute("gainDb").as_double(0.0);
                tr.pan = std::clamp(at.attribute("pan").as_double(0.0), -1.0, 1.0);
            }

            for (auto ac : at.children("audioClip")) {
                InteropAudioClip cl;
                cl.name = ac.attribute("name").as_string("Audio Clip");
                const std::string file_id = ac.attribute("fileID").as_string("");
                if (!file_id.empty()) {
                    auto it = file_map.find(file_id);
                    if (it != file_map.end()) cl.file_path = it->second;
                }
                if (cl.file_path.empty()) {
                    cl.file_path = ac.attribute("absolutePath").as_string("");
                }

                cl.start_sample = ac.attribute("startPoint").as_llong(0);
                const int64_t end_point = ac.attribute("endPoint").as_llong(0);
                cl.source_in_sample = ac.attribute("sourceInPoint").as_llong(0);
                const int64_t src_out = ac.attribute("sourceOutPoint").as_llong(0);

                if (end_point > cl.start_sample) {
                    cl.length_samples = end_point - cl.start_sample;
                } else if (src_out > cl.source_in_sample) {
                    cl.length_samples = src_out - cl.source_in_sample;
                } else {
                    cl.length_samples = ac.attribute("length").as_llong(0);
                }

                // Gain can be stored as volume linear factor or explicit gainDb
                if (auto gdb = ac.attribute("gainDb")) {
                    cl.gain_db = gdb.as_double(0.0);
                } else if (auto vol = ac.attribute("volume")) {
                    cl.gain_db = linear_to_db(vol.as_double(1.0));
                }

                if (auto fin = ac.child("fadeIn")) {
                    cl.fade_in_samples = std::max<int64_t>(0, fin.attribute("endPoint").as_llong(0) - fin.attribute("startPoint").as_llong(0));
                }
                if (auto fout = ac.child("fadeOut")) {
                    cl.fade_out_samples = std::max<int64_t>(0, fout.attribute("endPoint").as_llong(0) - fout.attribute("startPoint").as_llong(0));
                }

                if (cl.length_samples > 0) {
                    tr.clips.push_back(std::move(cl));
                    ++clip_total;
                }
            }
            out_session.tracks.push_back(std::move(tr));
        }
    }

    // Parse Audition session markers (<markers><marker .../> or <cuePoints><cuePoint .../>)
    if (auto markers = session.child("markers")) {
        for (auto mn : markers.children("marker")) {
            InteropAudioMarker mk;
            mk.name = mn.attribute("name").as_string("Marker");
            mk.comment = mn.attribute("comment").as_string("");
            mk.sample_offset = mn.attribute("startPoint").as_llong(0);
            mk.duration_samples = mn.attribute("duration").as_llong(0);
            out_session.markers.push_back(std::move(mk));
        }
    }

    out_report.ok = true;
    out_report.summary = "Imported Audition .sesx '" + out_session.name + "' (" +
                         std::to_string(out_session.sample_rate) + " Hz, " +
                         std::to_string(out_session.tracks.size()) + " tracks, " +
                         std::to_string(clip_total) + " clips)";
    return NLE_OK;
#endif
}

NleStatus export_sesx_file(
    const InteropAudioSession& session,
    const char* output_sesx_path_utf8,
    InteropReport& out_report
) {
    out_report = InteropReport{};
    out_report.format = "sesx";
    out_report.direction = "export";

    if (!output_sesx_path_utf8 || output_sesx_path_utf8[0] == '\0') {
        out_report.ok = false;
        out_report.summary = "Invalid output .sesx path";
        return NLE_ERR_INVALID_ARG;
    }

#ifndef NLE_HAS_PUGIXML
    (void)session;
    out_report.ok = false;
    out_report.summary = "pugixml is not enabled in this build";
    return NLE_ERR_UNSUPPORTED;
#else
    pugi::xml_document doc;
    auto decl = doc.prepend_child(pugi::node_declaration);
    decl.append_attribute("version") = "1.0";
    decl.append_attribute("encoding") = "UTF-8";

    auto sesx = doc.append_child("sesx");
    sesx.append_attribute("version") = "1.9";

    const uint32_t sr = std::clamp<uint32_t>(session.sample_rate > 0 ? session.sample_rate : 48000u, 8000, 192000);
    const uint32_t bd = (session.bit_depth == 16 || session.bit_depth == 24) ? session.bit_depth : 32u;

    int64_t max_end_sample = sr * 10;
    for (const auto& tr : session.tracks) {
        for (const auto& cl : tr.clips) {
            max_end_sample = std::max(max_end_sample, cl.start_sample + cl.length_samples);
        }
    }

    auto snode = sesx.append_child("session");
    snode.append_attribute("appVersion") = "24.0.0";
    snode.append_attribute("audioChannelType") = "stereo";
    snode.append_attribute("bitDepth") = bd;
    snode.append_attribute("duration") = static_cast<long long>(max_end_sample);
    snode.append_attribute("name") = session.name.c_str();
    snode.append_attribute("sampleRate") = sr;

    // Deduplicate referenced files into <files>
    std::unordered_map<std::string, int> path_to_fid;
    int next_fid = 0;
    auto tracks_node = snode.append_child("tracks");
    int track_id = 10001;
    int clip_id = 1;

    for (const auto& tr : session.tracks) {
        auto at = tracks_node.append_child("audioTrack");
        at.append_attribute("id") = track_id++;
        at.append_attribute("audioChannelType") = "stereo";
        auto tp = at.append_child("trackParameters");
        tp.append_child("name").text().set(tr.name.c_str());

        auto tap = at.append_child("trackAudioParameters");
        tap.append_attribute("mute") = tr.muted ? "true" : "false";
        tap.append_attribute("solo") = tr.solo ? "true" : "false";
        tap.append_attribute("pan") = tr.pan;
        auto comp = tap.append_child("component");
        comp.append_attribute("componentID") = "Audition.Fader";
        comp.append_attribute("volume") = tr.gain_db;

        for (const auto& cl : tr.clips) {
            int fid = 0;
            auto it = path_to_fid.find(cl.file_path);
            if (it != path_to_fid.end()) {
                fid = it->second;
            } else {
                fid = next_fid++;
                path_to_fid[cl.file_path] = fid;
            }

            auto ac = at.append_child("audioClip");
            ac.append_attribute("id") = clip_id++;
            ac.append_attribute("fileID") = fid;
            ac.append_attribute("name") = cl.name.c_str();
            ac.append_attribute("startPoint") = static_cast<long long>(std::max<int64_t>(0, cl.start_sample));
            ac.append_attribute("endPoint") = static_cast<long long>(std::max<int64_t>(0, cl.start_sample) + std::max<int64_t>(1, cl.length_samples));
            ac.append_attribute("sourceInPoint") = static_cast<long long>(std::max<int64_t>(0, cl.source_in_sample));
            ac.append_attribute("sourceOutPoint") = static_cast<long long>(std::max<int64_t>(0, cl.source_in_sample) + std::max<int64_t>(1, cl.length_samples));
            ac.append_attribute("volume") = db_to_linear(cl.gain_db);
            ac.append_attribute("gainDb") = cl.gain_db;

            if (cl.fade_in_samples > 0) {
                auto fin = ac.append_child("fadeIn");
                fin.append_attribute("crossFadeLinkType") = "linkedAsymmetric";
                fin.append_attribute("startPoint") = 0;
                fin.append_attribute("endPoint") = static_cast<long long>(cl.fade_in_samples);
                fin.append_attribute("shape") = 0;
                fin.append_attribute("type") = "cosine";
            }
            if (cl.fade_out_samples > 0) {
                auto fout = ac.append_child("fadeOut");
                fout.append_attribute("crossFadeLinkType") = "linkedAsymmetric";
                fout.append_attribute("startPoint") = static_cast<long long>(std::max<int64_t>(0, cl.length_samples - cl.fade_out_samples));
                fout.append_attribute("endPoint") = static_cast<long long>(cl.length_samples);
                fout.append_attribute("shape") = 0;
                fout.append_attribute("type") = "cosine";
            }
        }
    }

    if (!session.markers.empty()) {
        auto mroot = snode.append_child("markers");
        for (const auto& mk : session.markers) {
            auto mn = mroot.append_child("marker");
            mn.append_attribute("name") = mk.name.c_str();
            mn.append_attribute("comment") = mk.comment.c_str();
            mn.append_attribute("startPoint") = static_cast<long long>(std::max<int64_t>(0, mk.sample_offset));
            mn.append_attribute("duration") = static_cast<long long>(std::max<int64_t>(0, mk.duration_samples));
        }
    }

    auto files_node = sesx.append_child("files");
    std::vector<std::pair<int, std::string>> sorted_files;
    sorted_files.reserve(path_to_fid.size());
    for (const auto& kv : path_to_fid) sorted_files.emplace_back(kv.second, kv.first);
    std::sort(sorted_files.begin(), sorted_files.end(), [](const auto& a, const auto& b) { return a.first < b.first; });
    for (const auto& [fid, path] : sorted_files) {
        auto fn = files_node.append_child("file");
        fn.append_attribute("id") = fid;
        fn.append_attribute("absolutePath") = path.c_str();
        fn.append_attribute("relativePath") = path.c_str();
        fn.append_attribute("mediaHandler") = "AmioWav";
    }

    if (!doc.save_file(output_sesx_path_utf8, "  ", pugi::format_default, pugi::encoding_utf8)) {
        out_report.ok = false;
        out_report.summary = "Failed to save Audition .sesx file";
        return NLE_ERR_IO;
    }

    out_report.ok = true;
    out_report.summary = "Exported Audition .sesx (" + std::to_string(session.tracks.size()) +
                         " tracks, " + std::to_string(session.markers.size()) + " markers)";
    return NLE_OK;
#endif
}

NleStatus export_bwf_wav_file(
    const char* output_wav_path_utf8,
    const float* interleaved_stereo,
    size_t frame_count,
    uint32_t sample_rate,
    uint64_t time_reference_samples,
    const char* description_utf8
) {
    if (!output_wav_path_utf8 || output_wav_path_utf8[0] == '\0' || !interleaved_stereo ||
        frame_count == 0 || sample_rate < 8000 || sample_rate > 192000) {
        return NLE_ERR_INVALID_ARG;
    }

    constexpr uint16_t channels = 2;
    constexpr uint16_t bits_per_sample = 24;
    constexpr uint16_t block_align = channels * (bits_per_sample / 8);
    const uint32_t byte_rate = sample_rate * block_align;
    const uint32_t data_bytes = static_cast<uint32_t>(frame_count * block_align);

    // EBU Tech 3285 Broadcast Audio Extension ("bext") chunk: fixed 602 bytes payload
    constexpr uint32_t bext_size = 602;
    std::vector<uint8_t> bext(bext_size, 0);
    const char* desc = (description_utf8 && description_utf8[0] != '\0') ? description_utf8 : "EditorHub BWF Master";
    std::strncpy(reinterpret_cast<char*>(bext.data() + 0), desc, 255);
    std::strncpy(reinterpret_cast<char*>(bext.data() + 256), "EditorHub C++20 Engine", 31);
    std::strncpy(reinterpret_cast<char*>(bext.data() + 288), "EH-BWF-0001", 31);
    std::memcpy(bext.data() + 320, "2026-12-06", 10);
    std::memcpy(bext.data() + 330, "00:00:00", 8);
    // TimeReference (uint64 LE at byte offset 338)
    for (int b = 0; b < 8; ++b) {
        bext[338 + b] = static_cast<uint8_t>((time_reference_samples >> (b * 8)) & 0xFFu);
    }
    // Version = 1 (uint16 LE at offset 346)
    bext[346] = 1;
    bext[347] = 0;

    // Total RIFF size = 4 ("WAVE") + (8 + 602) ("bext") + (8 + 16) ("fmt ") + (8 + data_bytes) ("data")
    const uint32_t riff_size = 4u + (8u + bext_size) + (8u + 16u) + (8u + data_bytes);

    std::vector<uint8_t> wav;
    wav.reserve(static_cast<size_t>(riff_size) + 8u);
    wav.insert(wav.end(), {'R', 'I', 'F', 'F'});
    write_le32(wav, riff_size);
    wav.insert(wav.end(), {'W', 'A', 'V', 'E'});

    // bext chunk
    wav.insert(wav.end(), {'b', 'e', 'x', 't'});
    write_le32(wav, bext_size);
    wav.insert(wav.end(), bext.begin(), bext.end());

    // fmt chunk (24-bit PCM)
    wav.insert(wav.end(), {'f', 'm', 't', ' '});
    write_le32(wav, 16);
    write_le16(wav, 1); // PCM
    write_le16(wav, channels);
    write_le32(wav, sample_rate);
    write_le32(wav, byte_rate);
    write_le16(wav, block_align);
    write_le16(wav, bits_per_sample);

    // data chunk (24-bit signed little-endian)
    wav.insert(wav.end(), {'d', 'a', 't', 'a'});
    write_le32(wav, data_bytes);
    const size_t total_samples = frame_count * channels;
    for (size_t i = 0; i < total_samples; ++i) {
        const float clamped = std::clamp(interleaved_stereo[i], -1.0f, 1.0f);
        const int32_t s24 = static_cast<int32_t>(std::lrint(clamped * 8388607.0f));
        wav.push_back(static_cast<uint8_t>(s24 & 0xFF));
        wav.push_back(static_cast<uint8_t>((s24 >> 8) & 0xFF));
        wav.push_back(static_cast<uint8_t>((s24 >> 16) & 0xFF));
    }

    std::ofstream out(output_wav_path_utf8, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) return NLE_ERR_IO;
    out.write(reinterpret_cast<const char*>(wav.data()), static_cast<std::streamsize>(wav.size()));
    return out.good() ? NLE_OK : NLE_ERR_IO;
}

} // namespace nle::interop
