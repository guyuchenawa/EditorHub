#include "nle_engine_c_api.h"
#include "interop/interop_common.hpp"
#include "interop/psd_codec.hpp"

#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <string>
#include <vector>

namespace fs = std::filesystem;

#define REQUIRE(cond)                                                                              \
    do {                                                                                           \
        if (!(cond)) {                                                                             \
            std::cerr << "[FAIL] " << __FILE__ << ":" << __LINE__ << ": " #cond << "\n";           \
            std::exit(1);                                                                          \
        }                                                                                          \
    } while (0)

static std::string make_temp_path(const std::string& filename) {
    const fs::path dir = fs::temp_directory_path() / "nle_interop_tests";
    fs::create_directories(dir);
    return (dir / filename).string();
}

static void write_raw_file(const std::string& path, const std::vector<uint8_t>& bytes) {
    std::ofstream out(path, std::ios::binary | std::ios::trunc);
    REQUIRE(out.is_open());
    out.write(reinterpret_cast<const char*>(bytes.data()), static_cast<std::streamsize>(bytes.size()));
    REQUIRE(out.good());
}

static void write_text_file(const std::string& path, const std::string& text) {
    std::ofstream out(path, std::ios::binary | std::ios::trunc);
    REQUIRE(out.is_open());
    out.write(text.data(), static_cast<std::streamsize>(text.size()));
    REQUIRE(out.good());
}

static void test_psd_3_layer_blend_mask_and_composite_roundtrip() {
    NleRasterDocHandle* doc = nullptr;
    REQUIRE(nle_raster_create(64, 64, &doc) == NLE_OK);
    REQUIRE(doc != nullptr);

    // RasterDocument starts with 2 default layers ("Background", "Paint Layer 1");
    // remove the empty default Paint Layer 1 so we build a clean 3-layer test document.
    REQUIRE(nle_raster_remove_layer(doc, 1) == NLE_OK);
    REQUIRE(nle_raster_layer_count(doc) == 1);

    // Layer 0 (Background): solid dark blue-gray
    REQUIRE(nle_raster_fill_layer_solid(doc, 0, 40, 80, 140, 255) == NLE_OK);

    // Layer 1 (Multiply): warm rectangle + partial layer mask (channel -2)
    uint32_t l1 = 0;
    REQUIRE(nle_raster_add_layer(doc, "Multiply Shade", &l1) == NLE_OK);
    REQUIRE(nle_raster_set_layer_props(doc, l1, 1, 0.85f, NLE_RASTER_BLEND_MULTIPLY) == NLE_OK);
    REQUIRE(nle_raster_fill_rect(doc, l1, 8, 8, 48, 48, 220, 160, 100, 255) == NLE_OK);

    NleBrushStroke mask_stroke{};
    mask_stroke.x0 = 16.0f;
    mask_stroke.y0 = 16.0f;
    mask_stroke.x1 = 48.0f;
    mask_stroke.y1 = 16.0f;
    mask_stroke.radius_px = 6.0f;
    mask_stroke.hardness = 1.0f;
    mask_stroke.r = 0;
    mask_stroke.g = 0;
    mask_stroke.b = 0;
    mask_stroke.a = 0;
    mask_stroke.eraser = 1;
    mask_stroke.paint_mask = 1;
    REQUIRE(nle_raster_paint_stroke(doc, l1, &mask_stroke) == NLE_OK);

    // Layer 2 (Screen): cyan highlight bar
    uint32_t l2 = 0;
    REQUIRE(nle_raster_add_layer(doc, "Screen Glow", &l2) == NLE_OK);
    REQUIRE(nle_raster_set_layer_props(doc, l2, 1, 0.75f, NLE_RASTER_BLEND_SCREEN) == NLE_OK);
    REQUIRE(nle_raster_fill_rect(doc, l2, 20, 20, 32, 32, 80, 240, 220, 200) == NLE_OK);

    REQUIRE(nle_raster_composite(doc) == NLE_OK);
    const size_t comp_len = nle_raster_composite_len(doc);
    REQUIRE(comp_len == 64u * 64u * 4u);
    std::vector<uint8_t> orig_composite(nle_raster_composite_data(doc), nle_raster_composite_data(doc) + comp_len);

    const std::string psd_path = make_temp_path("roundtrip_3layer.psd");
    char report_buf[4096] = {0};
    REQUIRE(nle_interop_psd_export(doc, psd_path.c_str(), report_buf, sizeof(report_buf)) == NLE_OK);
    REQUIRE(std::strstr(report_buf, "\"ok\":true") != nullptr);

    // Verify exported PSD has valid 8BPS header & Composite Image Data
    {
        std::ifstream f(psd_path, std::ios::binary | std::ios::ate);
        REQUIRE(f.is_open());
        const auto sz = f.tellg();
        REQUIRE(sz > 200);
        std::vector<uint8_t> bytes(static_cast<size_t>(sz));
        f.seekg(0);
        f.read(reinterpret_cast<char*>(bytes.data()), sz);
        REQUIRE(std::memcmp(bytes.data(), "8BPS", 4) == 0);
    }

    // Re-import and verify layer count, blend modes, mask presence, and composite pixel fidelity
    NleRasterDocHandle* imported = nullptr;
    std::memset(report_buf, 0, sizeof(report_buf));
    REQUIRE(nle_interop_psd_import(psd_path.c_str(), &imported, report_buf, sizeof(report_buf)) == NLE_OK);
    REQUIRE(imported != nullptr);
    REQUIRE(nle_raster_width(imported) == 64);
    REQUIRE(nle_raster_height(imported) == 64);
    REQUIRE(nle_raster_layer_count(imported) == 3);

    NleRasterLayerInfo info1{};
    REQUIRE(nle_raster_get_layer_info(imported, 1, &info1) == NLE_OK);
    REQUIRE(info1.blend_mode == NLE_RASTER_BLEND_MULTIPLY);
    REQUIRE(info1.has_mask == 1);
    REQUIRE(std::strcmp(info1.name, "Multiply Shade") == 0);

    NleRasterLayerInfo info2{};
    REQUIRE(nle_raster_get_layer_info(imported, 2, &info2) == NLE_OK);
    REQUIRE(info2.blend_mode == NLE_RASTER_BLEND_SCREEN);
    REQUIRE(std::strcmp(info2.name, "Screen Glow") == 0);

    REQUIRE(nle_raster_composite(imported) == NLE_OK);
    const uint8_t* re_comp = nle_raster_composite_data(imported);
    REQUIRE(nle_raster_composite_len(imported) == comp_len);
    int max_diff = 0;
    for (size_t i = 0; i < comp_len; ++i) {
        const int d = std::abs(static_cast<int>(orig_composite[i]) - static_cast<int>(re_comp[i]));
        if (d > max_diff) max_diff = d;
    }
    REQUIRE(max_diff <= 2);

    nle_raster_destroy(imported);
    nle_raster_destroy(doc);
    std::cout << "[PASS] PSD 3-layer (Multiply+Mask+Screen+Composite) round-trip max_diff=" << max_diff << "\n";
}

static void test_fcp7_xml_roundtrip() {
    if (!nle_interop_has_pugixml()) {
        std::cout << "[SKIP] FCP7 XML round-trip (pugixml disabled in fallback build)\n";
        return;
    }

    nle::interop::InteropTimeline src;
    src.name = "Premiere Master Cut";
    src.width = 1920;
    src.height = 1080;
    src.fps_num = 30;
    src.fps_den = 1;
    src.ntsc = false;

    nle::interop::InteropTrack v1;
    v1.name = "V1";
    v1.kind = "video";
    {
        nle::interop::InteropClip c1;
        c1.name = "A-Cam Opening";
        c1.media_path = "D:/Media/Shoot Day 1/A_Cam 01.mp4";
        c1.start_ticks = 0;
        c1.duration_ticks = 3 * nle::interop::kTicksPerSecond;
        c1.source_in_ticks = 1 * nle::interop::kTicksPerSecond;
        c1.opacity = 0.9;
        c1.transition_out_ticks = nle::interop::kTicksPerSecond / 2;
        v1.clips.push_back(c1);

        nle::interop::InteropClip c2;
        c2.name = "A-Cam Hero";
        c2.media_path = "D:/Media/Shoot Day 1/A_Cam 02.mp4";
        c2.start_ticks = 3 * nle::interop::kTicksPerSecond;
        c2.duration_ticks = 4 * nle::interop::kTicksPerSecond;
        c2.source_in_ticks = 2 * nle::interop::kTicksPerSecond;
        v1.clips.push_back(c2);
    }
    nle::interop::InteropTrack v2;
    v2.name = "V2";
    v2.kind = "video";
    {
        nle::interop::InteropClip ov;
        ov.name = "Lower Third";
        ov.media_path = "D:/Media/Graphics/title_card.png";
        ov.start_ticks = 1 * nle::interop::kTicksPerSecond;
        ov.duration_ticks = 2 * nle::interop::kTicksPerSecond;
        ov.source_in_ticks = 0;
        v2.clips.push_back(ov);
    }

    nle::interop::InteropTrack a1;
    a1.name = "A1";
    a1.kind = "audio";
    {
        nle::interop::InteropClip ac;
        ac.name = "Dialogue";
        ac.media_path = "D:/Media/Audio/vox_01.wav";
        ac.start_ticks = 0;
        ac.duration_ticks = 5 * nle::interop::kTicksPerSecond;
        ac.source_in_ticks = 0;
        a1.clips.push_back(ac);
    }
    nle::interop::InteropTrack a2;
    a2.name = "A2";
    a2.kind = "audio";
    a2.muted = true;
    {
        nle::interop::InteropClip ac;
        ac.name = "BGM Bed";
        ac.media_path = "D:/Media/Audio/score_bed.wav";
        ac.start_ticks = 1 * nle::interop::kTicksPerSecond;
        ac.duration_ticks = 6 * nle::interop::kTicksPerSecond;
        ac.source_in_ticks = nle::interop::kTicksPerSecond / 2;
        a2.clips.push_back(ac);
    }

    src.tracks = {v1, v2, a1, a2};
    src.markers.push_back({"Beat Drop", "Cut to wide", 3 * nle::interop::kTicksPerSecond, 0});
    src.markers.push_back({"Outro", "Fade to black", 6 * nle::interop::kTicksPerSecond, nle::interop::kTicksPerSecond / 2});

    const std::string xml_path = make_temp_path("roundtrip_fcp7.xml");
    char report_buf[4096] = {0};
    REQUIRE(nle_interop_fcp7_xml_export(src.to_json().c_str(), xml_path.c_str(), report_buf, sizeof(report_buf)) == NLE_OK);

    std::vector<char> out_json(131072, 0);
    std::memset(report_buf, 0, sizeof(report_buf));
    REQUIRE(nle_interop_fcp7_xml_import(xml_path.c_str(), out_json.data(), out_json.size(), report_buf, sizeof(report_buf)) == NLE_OK);

    nle::interop::InteropTimeline dst;
    REQUIRE(nle::interop::InteropTimeline::from_json(out_json.data(), dst));
    REQUIRE(dst.name == src.name);
    REQUIRE(dst.width == 1920 && dst.height == 1080);
    REQUIRE(dst.tracks.size() == 4);
    REQUIRE(dst.tracks[0].clips.size() == 2);
    REQUIRE(dst.tracks[0].clips[0].start_ticks == 0);
    REQUIRE(dst.tracks[0].clips[0].duration_ticks == 3 * nle::interop::kTicksPerSecond);
    REQUIRE(dst.tracks[0].clips[0].source_in_ticks == 1 * nle::interop::kTicksPerSecond);
    REQUIRE(dst.tracks[0].clips[0].media_path == "D:/Media/Shoot Day 1/A_Cam 01.mp4");
    REQUIRE(dst.tracks[0].clips[0].transition_out_ticks == nle::interop::kTicksPerSecond / 2);
    REQUIRE(dst.tracks[0].clips[1].start_ticks == 3 * nle::interop::kTicksPerSecond);
    REQUIRE(dst.tracks[0].clips[1].transition_in_ticks == nle::interop::kTicksPerSecond / 2);
    REQUIRE(dst.tracks[3].muted == true);
    REQUIRE(dst.tracks[3].clips[0].source_in_ticks == nle::interop::kTicksPerSecond / 2);
    REQUIRE(dst.markers.size() == 2);
    REQUIRE(dst.markers[0].time_ticks == 3 * nle::interop::kTicksPerSecond);
    REQUIRE(dst.markers[0].name == "Beat Drop");

    std::cout << "[PASS] FCP7 XML v4 (2V+2A+transition+markers) zero-drift round-trip\n";
}

static void test_edl_roundtrip() {
    nle::interop::InteropTimeline src;
    src.name = "CMX Cut";
    src.fps_num = 30;
    src.fps_den = 1;
    nle::interop::InteropTrack v1;
    v1.name = "V1";
    v1.kind = "video";
    v1.clips.push_back({"Shot A", "D:/reels/shot_a.mov", 0, 2 * nle::interop::kTicksPerSecond, 1 * nle::interop::kTicksPerSecond, 1.0, 0, 0, 1, 1, 0, {}, 0, 0});
    v1.clips.push_back({"Shot B", "D:/reels/shot_b.mov", 2 * nle::interop::kTicksPerSecond, 3 * nle::interop::kTicksPerSecond, 0, 1.0, 0, 0, 1, 1, 0, {}, nle::interop::kTicksPerSecond / 2, 0});
    src.tracks.push_back(v1);

    const std::string edl_path = make_temp_path("roundtrip.edl");
    char report_buf[4096] = {0};
    REQUIRE(nle_interop_edl_export(src.to_json().c_str(), edl_path.c_str(), report_buf, sizeof(report_buf)) == NLE_OK);

    std::vector<char> out_json(65536, 0);
    REQUIRE(nle_interop_edl_import(edl_path.c_str(), out_json.data(), out_json.size(), report_buf, sizeof(report_buf)) == NLE_OK);

    nle::interop::InteropTimeline dst;
    REQUIRE(nle::interop::InteropTimeline::from_json(out_json.data(), dst));
    REQUIRE(dst.name == "CMX Cut");
    REQUIRE(dst.tracks.size() == 1);
    REQUIRE(dst.tracks[0].clips.size() == 2);
    REQUIRE(dst.tracks[0].clips[0].name == "Shot A");
    REQUIRE(dst.tracks[0].clips[0].media_path == "D:/reels/shot_a.mov");
    REQUIRE(dst.tracks[0].clips[1].transition_in_ticks == nle::interop::kTicksPerSecond / 2);
    std::cout << "[PASS] CMX 3600 EDL bidirectional round-trip\n";
}

static void test_prproj_best_effort_import() {
    if (!nle_interop_has_pugixml()) {
        std::cout << "[SKIP] .prproj import (pugixml disabled in fallback build)\n";
        return;
    }
    const std::string xml =
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
        "<PremiereData Version=\"3\">\n"
        "  <Media ObjectID=\"10\"><ActualMediaFilePath>D:/Footage/scene01.mp4</ActualMediaFilePath></Media>\n"
        "  <Sequence ObjectID=\"20\">\n"
        "    <Name>PR Trailer</Name>\n"
        "    <FrameRect>0,0,1920,1080</FrameRect>\n"
        "    <FrameRate>8467200000</FrameRate>\n"
        "  </Sequence>\n"
        "  <VideoClipTrackItem ObjectID=\"30\">\n"
        "    <ClipTrackItem>\n"
        "      <TrackItem><Name>Scene 01</Name><Start>0</Start><End>508032000000</End></TrackItem>\n"
        "      <InPoint>0</InPoint>\n"
        "      <MediaRef ObjectRef=\"10\"/>\n"
        "    </ClipTrackItem>\n"
        "  </VideoClipTrackItem>\n"
        "  <VideoFilterComponent ObjectID=\"40\">\n"
        "    <DisplayName>Lumetri Color</DisplayName>\n"
        "    <MatchName>AE.ADBE Lumetri</MatchName>\n"
        "  </VideoFilterComponent>\n"
        "</PremiereData>\n";

    // Also test Gzip-wrapped .prproj if miniz is active (by wrapping raw deflate from zlib payload)
    const std::string pr_path = make_temp_path("sample.prproj");
    if (nle_interop_has_miniz()) {
        std::vector<uint8_t> zlib_out;
        REQUIRE(nle::interop::deflate_zlib_buffer(
            reinterpret_cast<const uint8_t*>(xml.data()), xml.size(), zlib_out));
        // Strip 2-byte zlib header + 4-byte adler32 trailer -> wrap in standard 10-byte Gzip header + 8-byte trailer
        REQUIRE(zlib_out.size() > 6);
        std::vector<uint8_t> gz;
        const uint8_t hdr[10] = {0x1F, 0x8B, 0x08, 0x00, 0, 0, 0, 0, 0, 0xFF};
        gz.insert(gz.end(), hdr, hdr + 10);
        gz.insert(gz.end(), zlib_out.begin() + 2, zlib_out.end() - 4);
        // 8-byte dummy CRC32 + ISIZE trailer
        const uint32_t isize = static_cast<uint32_t>(xml.size());
        gz.insert(gz.end(), {0, 0, 0, 0,
                             static_cast<uint8_t>(isize & 0xFFu),
                             static_cast<uint8_t>((isize >> 8) & 0xFFu),
                             static_cast<uint8_t>((isize >> 16) & 0xFFu),
                             static_cast<uint8_t>((isize >> 24) & 0xFFu)});
        write_raw_file(pr_path, gz);
    } else {
        write_text_file(pr_path, xml);
    }

    std::vector<char> out_json(65536, 0);
    char report_buf[8192] = {0};
    REQUIRE(nle_interop_prproj_import(pr_path.c_str(), out_json.data(), out_json.size(), report_buf, sizeof(report_buf)) == NLE_OK);

    nle::interop::InteropTimeline dst;
    REQUIRE(nle::interop::InteropTimeline::from_json(out_json.data(), dst));
    REQUIRE(dst.name == "PR Trailer");
    REQUIRE(dst.width == 1920 && dst.height == 1080);
    REQUIRE(dst.tracks.size() == 1);
    REQUIRE(dst.tracks[0].clips.size() == 1);
    REQUIRE(dst.tracks[0].clips[0].media_path == "D:/Footage/scene01.mp4");
    REQUIRE(std::abs(dst.tracks[0].clips[0].duration_ticks - 2 * nle::interop::kTicksPerSecond) <= 10);
    REQUIRE(std::strstr(report_buf, "Lumetri Color") != nullptr);

    std::cout << "[PASS] .prproj Gzip best-effort read-only import + unsupported effect report\n";
}

static void test_sesx_and_bwf_roundtrip() {
    if (!nle_interop_has_pugixml()) {
        std::cout << "[SKIP] .sesx round-trip (pugixml disabled in fallback build)\n";
        return;
    }

    nle::interop::InteropAudioSession src;
    src.name = "Studio Multitrack";
    src.sample_rate = 48000;
    src.bit_depth = 32;

    nle::interop::InteropAudioTrack t1;
    t1.name = "Lead Vox";
    t1.muted = false;
    t1.solo = true;
    t1.gain_db = -1.25;
    t1.pan = -0.15;
    t1.clips.push_back({"Verse 1", "D:/Audio/verse1.wav", 48000, 144000, 12000, -2.5, 2400, 4800});

    nle::interop::InteropAudioTrack t2;
    t2.name = "Room Ambience";
    t2.muted = true;
    t2.solo = false;
    t2.gain_db = -6.0;
    t2.pan = 0.25;
    t2.clips.push_back({"Room Tail", "D:/Audio/room.wav", 96000, 192000, 0, 0.5, 1200, 1200});

    src.tracks = {t1, t2};
    src.markers.push_back({"Chorus Cue", "Bring up harmonies", 192000, 4800});

    const std::string sesx_path = make_temp_path("roundtrip.sesx");
    char report_buf[4096] = {0};
    REQUIRE(nle_interop_sesx_export(src.to_json().c_str(), sesx_path.c_str(), report_buf, sizeof(report_buf)) == NLE_OK);

    std::vector<char> out_json(65536, 0);
    REQUIRE(nle_interop_sesx_import(sesx_path.c_str(), out_json.data(), out_json.size(), report_buf, sizeof(report_buf)) == NLE_OK);

    nle::interop::InteropAudioSession dst;
    REQUIRE(nle::interop::InteropAudioSession::from_json(out_json.data(), dst));
    REQUIRE(dst.name == "Studio Multitrack");
    REQUIRE(dst.sample_rate == 48000 && dst.bit_depth == 32);
    REQUIRE(dst.tracks.size() == 2);
    REQUIRE(dst.tracks[0].solo == true && dst.tracks[1].muted == true);
    REQUIRE(dst.tracks[0].clips[0].start_sample == 48000);
    REQUIRE(dst.tracks[0].clips[0].length_samples == 144000);
    REQUIRE(dst.tracks[0].clips[0].source_in_sample == 12000);
    REQUIRE(std::abs(dst.tracks[0].clips[0].gain_db - (-2.5)) < 1e-3);
    REQUIRE(dst.tracks[0].clips[0].fade_in_samples == 2400);
    REQUIRE(dst.tracks[0].clips[0].fade_out_samples == 4800);
    REQUIRE(dst.markers.size() == 1 && dst.markers[0].sample_offset == 192000);

    std::vector<float> pcm(4800 * 2, 0.25f);
    const std::string bwf_path = make_temp_path("master_bwf.wav");
    REQUIRE(nle_interop_bwf_wav_export(bwf_path.c_str(), pcm.data(), 4800, 48000, 480000ull, "Scene 1 BWF") == NLE_OK);
    {
        std::ifstream f(bwf_path, std::ios::binary);
        REQUIRE(f.is_open());
        char hdr[16] = {0};
        f.read(hdr, 16);
        REQUIRE(std::memcmp(hdr, "RIFF", 4) == 0);
        REQUIRE(std::memcmp(hdr + 8, "WAVE", 4) == 0);
        REQUIRE(std::memcmp(hdr + 12, "bext", 4) == 0);
    }
    std::cout << "[PASS] Audition .sesx multitrack round-trip + BWF .wav (bext chunk)\n";
}

static void test_epr_preset_import() {
    if (!nle_interop_has_pugixml()) {
        std::cout << "[SKIP] .epr preset import (pugixml disabled in fallback build)\n";
        return;
    }

    const std::string epr =
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
        "<PremiereData Version=\"3\">\n"
        "  <ExportPreset>\n"
        "    <PresetName>YouTube 4K H264 Master</PresetName>\n"
        "    <ExportFormat>H.264 MP4</ExportFormat>\n"
        "    <Width>3840</Width>\n"
        "    <Height>2160</Height>\n"
        "    <FrameRate>60</FrameRate>\n"
        "    <TargetBitrate>35.0</TargetBitrate>\n"
        "    <AudioSampleRate>48000</AudioSampleRate>\n"
        "    <AudioBitrate>320</AudioBitrate>\n"
        "  </ExportPreset>\n"
        "</PremiereData>\n";

    const std::string epr_path = make_temp_path("youtube_4k.epr");
    write_text_file(epr_path, epr);

    std::vector<char> preset_buf(16384, 0);
    char report_buf[4096] = {0};
    REQUIRE(nle_interop_epr_import(epr_path.c_str(), preset_buf.data(), preset_buf.size(), report_buf, sizeof(report_buf)) == NLE_OK);
    const std::string pj(preset_buf.data());
    REQUIRE(pj.find("\"width\": 3840") != std::string::npos);
    REQUIRE(pj.find("\"height\": 2160") != std::string::npos);
    REQUIRE(pj.find("\"fps_num\": 60") != std::string::npos);
    REQUIRE(pj.find("\"video_bitrate_kbps\": 35000") != std::string::npos);
    REQUIRE(pj.find("\"audio_bitrate_kbps\": 320") != std::string::npos);
    std::cout << "[PASS] Media Encoder .epr XML preset import + LGPL capability mapping\n";
}

static void test_fault_tolerance_malformed_inputs() {
    char report_buf[4096] = {0};
    std::vector<char> out_buf(4096, 0);

    const std::string bad_psd = make_temp_path("bad_trunc.psd");
    write_raw_file(bad_psd, {'8', 'B', 'P', 'S', 0, 1, 0, 0, 0, 0});
    NleRasterDocHandle* rdoc = nullptr;
    REQUIRE(nle_interop_psd_import(bad_psd.c_str(), &rdoc, report_buf, sizeof(report_buf)) != NLE_OK);
    REQUIRE(rdoc == nullptr);

    const std::string bad_pr = make_temp_path("bad_gzip.prproj");
    write_raw_file(bad_pr, {0x1F, 0x8B, 0x08, 0x00, 0xDE, 0xAD, 0xBE, 0xEF, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08});
    REQUIRE(nle_interop_prproj_import(bad_pr.c_str(), out_buf.data(), out_buf.size(), report_buf, sizeof(report_buf)) != NLE_OK);

    const std::string bad_xml = make_temp_path("bad_fcp7.xml");
    write_text_file(bad_xml, "<xmeml><sequence><broken");
    REQUIRE(nle_interop_fcp7_xml_import(bad_xml.c_str(), out_buf.data(), out_buf.size(), report_buf, sizeof(report_buf)) != NLE_OK);

    const std::string bad_edl = make_temp_path("bad.edl");
    write_text_file(bad_edl, "TITLE: Broken\nNOT_AN_EVENT garbage\n");
    REQUIRE(nle_interop_edl_import(bad_edl.c_str(), out_buf.data(), out_buf.size(), report_buf, sizeof(report_buf)) != NLE_OK);

    const std::string bad_sesx = make_temp_path("bad.sesx");
    write_text_file(bad_sesx, "<not_sesx><hello/></not_sesx>");
    REQUIRE(nle_interop_sesx_import(bad_sesx.c_str(), out_buf.data(), out_buf.size(), report_buf, sizeof(report_buf)) != NLE_OK);

    const std::string bad_epr = make_temp_path("bad.epr");
    write_text_file(bad_epr, "<<<not xml>>>");
    REQUIRE(nle_interop_epr_import(bad_epr.c_str(), out_buf.data(), out_buf.size(), report_buf, sizeof(report_buf)) != NLE_OK);

    REQUIRE(nle_interop_psd_import(nullptr, &rdoc, report_buf, sizeof(report_buf)) == NLE_ERR_INVALID_ARG);
    REQUIRE(nle_interop_fcp7_xml_import(nullptr, out_buf.data(), out_buf.size(), report_buf, sizeof(report_buf)) == NLE_ERR_INVALID_ARG);
    REQUIRE(nle_interop_bwf_wav_export(nullptr, nullptr, 0, 0, 0, nullptr) == NLE_ERR_INVALID_ARG);

    std::cout << "[PASS] Fault-tolerance & null-pointer ABI guards for all 6 Adobe formats\n";
}

int main() {
    std::cout << "[nle_interop_tests] pugixml=" << nle_interop_has_pugixml()
              << " miniz=" << nle_interop_has_miniz() << "\n";
    test_psd_3_layer_blend_mask_and_composite_roundtrip();
    test_fcp7_xml_roundtrip();
    test_edl_roundtrip();
    test_prproj_best_effort_import();
    test_sesx_and_bwf_roundtrip();
    test_epr_preset_import();
    test_fault_tolerance_malformed_inputs();
    std::cout << "[nle_interop_tests] ALL PASSED\n";
    return 0;
}
