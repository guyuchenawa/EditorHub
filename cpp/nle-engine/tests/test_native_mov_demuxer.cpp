#include "media/native_mov_demuxer.hpp"

#include <bit>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <memory>
#include <string>
#include <thread>
#include <vector>

#define CHECK(expr)                                                                 \
    do {                                                                            \
        if (!(expr)) {                                                              \
            std::fprintf(stderr, "CHECK failed at %s:%d: %s\n", __FILE__, __LINE__, #expr); \
            std::abort();                                                           \
        }                                                                           \
    } while (false)

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <winioctl.h>
#endif

namespace {

using namespace nle::media;

void push_u8(std::vector<uint8_t>& out, uint8_t v) {
    out.push_back(v);
}

void push_be16(std::vector<uint8_t>& out, uint16_t v) {
    out.push_back(static_cast<uint8_t>((v >> 8) & 0xFF));
    out.push_back(static_cast<uint8_t>(v & 0xFF));
}

void push_be32(std::vector<uint8_t>& out, uint32_t v) {
    out.push_back(static_cast<uint8_t>((v >> 24) & 0xFF));
    out.push_back(static_cast<uint8_t>((v >> 16) & 0xFF));
    out.push_back(static_cast<uint8_t>((v >> 8) & 0xFF));
    out.push_back(static_cast<uint8_t>(v & 0xFF));
}

void push_be64(std::vector<uint8_t>& out, uint64_t v) {
    push_be32(out, static_cast<uint32_t>((v >> 32) & 0xFFFFFFFFULL));
    push_be32(out, static_cast<uint32_t>(v & 0xFFFFFFFFULL));
}

void push_fourcc(std::vector<uint8_t>& out, const char fcc[5]) {
    out.push_back(static_cast<uint8_t>(fcc[0]));
    out.push_back(static_cast<uint8_t>(fcc[1]));
    out.push_back(static_cast<uint8_t>(fcc[2]));
    out.push_back(static_cast<uint8_t>(fcc[3]));
}

std::vector<uint8_t> make_box(const char type[5], const std::vector<uint8_t>& payload) {
    std::vector<uint8_t> out;
    out.reserve(8 + payload.size());
    push_be32(out, static_cast<uint32_t>(8 + payload.size()));
    push_fourcc(out, type);
    out.insert(out.end(), payload.begin(), payload.end());
    return out;
}

std::vector<uint8_t> make_large_box(const char type[5], const std::vector<uint8_t>& payload) {
    std::vector<uint8_t> out;
    out.reserve(16 + payload.size());
    push_be32(out, 1U);
    push_fourcc(out, type);
    push_be64(out, static_cast<uint64_t>(16 + payload.size()));
    out.insert(out.end(), payload.begin(), payload.end());
    return out;
}

std::vector<uint8_t> make_fullbox(
    const char type[5],
    uint8_t version,
    uint32_t flags,
    const std::vector<uint8_t>& body
) {
    std::vector<uint8_t> payload;
    payload.reserve(4 + body.size());
    push_u8(payload, version);
    push_u8(payload, static_cast<uint8_t>((flags >> 16) & 0xFF));
    push_u8(payload, static_cast<uint8_t>((flags >> 8) & 0xFF));
    push_u8(payload, static_cast<uint8_t>(flags & 0xFF));
    payload.insert(payload.end(), body.begin(), body.end());
    return make_box(type, payload);
}

void append_vec(std::vector<uint8_t>& dst, const std::vector<uint8_t>& src) {
    dst.insert(dst.end(), src.begin(), src.end());
}

std::vector<uint8_t> make_ftyp(const char major[5], const char compat[5]) {
    std::vector<uint8_t> p;
    push_fourcc(p, major);
    push_be32(p, 0x20050300U);
    push_fourcc(p, compat);
    return make_box("ftyp", p);
}

std::vector<uint8_t> make_mvhd(uint32_t timescale, uint32_t duration) {
    std::vector<uint8_t> b;
    push_be32(b, 0); // ctime
    push_be32(b, 0); // mtime
    push_be32(b, timescale);
    push_be32(b, duration);
    b.resize(96, 0);
    return make_fullbox("mvhd", 0, 0, b);
}

std::vector<uint8_t> make_tkhd(uint32_t track_id, uint16_t w, uint16_t h) {
    std::vector<uint8_t> b;
    push_be32(b, 0); // ctime
    push_be32(b, 0); // mtime
    push_be32(b, track_id);
    push_be32(b, 0); // reserved
    push_be32(b, 0); // duration
    b.resize(72, 0);
    push_be32(b, static_cast<uint32_t>(w) << 16);
    push_be32(b, static_cast<uint32_t>(h) << 16);
    return make_fullbox("tkhd", 0, 7, b);
}

std::vector<uint8_t> make_mdhd(uint32_t timescale, uint32_t duration) {
    std::vector<uint8_t> b;
    push_be32(b, 0);
    push_be32(b, 0);
    push_be32(b, timescale);
    push_be32(b, duration);
    push_be32(b, 0); // language + quality
    return make_fullbox("mdhd", 0, 0, b);
}

std::vector<uint8_t> make_hdlr(const char handler_type[5]) {
    std::vector<uint8_t> b;
    push_be32(b, 0); // pre_defined
    push_fourcc(b, handler_type);
    b.resize(20, 0);
    return make_fullbox("hdlr", 0, 0, b);
}

std::vector<uint8_t> make_colr_nclc(uint16_t primaries, uint16_t transfer, uint16_t matrix) {
    std::vector<uint8_t> p;
    push_fourcc(p, "nclc");
    push_be16(p, primaries);
    push_be16(p, transfer);
    push_be16(p, matrix);
    return make_box("colr", p);
}

std::vector<uint8_t> make_colr_nclx(
    uint16_t primaries,
    uint16_t transfer,
    uint16_t matrix,
    bool full_range
) {
    std::vector<uint8_t> p;
    push_fourcc(p, "nclx");
    push_be16(p, primaries);
    push_be16(p, transfer);
    push_be16(p, matrix);
    push_u8(p, full_range ? 0x80U : 0x00U);
    return make_box("colr", p);
}

std::vector<uint8_t> make_video_stsd(
    const char fourcc[5],
    uint16_t w,
    uint16_t h,
    const std::vector<uint8_t>& subbox
) {
    std::vector<uint8_t> entry_payload;
    entry_payload.resize(78, 0);
    entry_payload[7] = 1; // data_reference_index = 1
    // VisualSampleEntry width/height at entry offset 32/34 => payload offset 24/26
    entry_payload[24] = static_cast<uint8_t>((w >> 8) & 0xFF);
    entry_payload[25] = static_cast<uint8_t>(w & 0xFF);
    entry_payload[26] = static_cast<uint8_t>((h >> 8) & 0xFF);
    entry_payload[27] = static_cast<uint8_t>(h & 0xFF);
    entry_payload[66] = 0x00;
    entry_payload[67] = 0x18; // depth = 24
    append_vec(entry_payload, subbox);

    std::vector<uint8_t> stsd_body;
    push_be32(stsd_body, 1); // entry_count
    append_vec(stsd_body, make_box(fourcc, entry_payload));
    return make_fullbox("stsd", 0, 0, stsd_body);
}

std::vector<uint8_t> make_audio_v2_stsd(
    const char fourcc[5],
    double sample_rate,
    uint32_t channels,
    uint32_t srat_override_hz
) {
    std::vector<uint8_t> entry_payload(64, 0);
    // entry offset +8..+15 is reserved(6) + dref_idx(2), so payload +0..+7
    entry_payload[7] = 1;
    // version = 2 at entry +16 => payload +8
    entry_payload[8] = 0;
    entry_payload[9] = 2;
    // sizeOfStructOnly = 72 at entry +36 => payload +28
    entry_payload[28] = 0;
    entry_payload[29] = 0;
    entry_payload[30] = 0;
    entry_payload[31] = 72;
    // sampleRate float64 BE at entry +40 => payload +32
    const uint64_t sr_bits = std::bit_cast<uint64_t>(sample_rate);
    for (int i = 0; i < 8; ++i) {
        entry_payload[32 + static_cast<size_t>(i)] =
            static_cast<uint8_t>((sr_bits >> (56 - i * 8)) & 0xFF);
    }
    // channels uint32 BE at entry +48 => payload +40
    entry_payload[40] = static_cast<uint8_t>((channels >> 24) & 0xFF);
    entry_payload[41] = static_cast<uint8_t>((channels >> 16) & 0xFF);
    entry_payload[42] = static_cast<uint8_t>((channels >> 8) & 0xFF);
    entry_payload[43] = static_cast<uint8_t>(channels & 0xFF);

    if (srat_override_hz > 0) {
        std::vector<uint8_t> srat_body;
        push_be32(srat_body, srat_override_hz);
        append_vec(entry_payload, make_fullbox("srat", 0, 0, srat_body));
    }

    std::vector<uint8_t> stsd_body;
    push_be32(stsd_body, 1);
    append_vec(stsd_body, make_box(fourcc, entry_payload));
    return make_fullbox("stsd", 0, 0, stsd_body);
}

std::vector<uint8_t> make_stts(const std::vector<std::pair<uint32_t, uint32_t>>& entries) {
    std::vector<uint8_t> b;
    push_be32(b, static_cast<uint32_t>(entries.size()));
    for (const auto& [cnt, delta] : entries) {
        push_be32(b, cnt);
        push_be32(b, delta);
    }
    return make_fullbox("stts", 0, 0, b);
}

std::vector<uint8_t> make_ctts(uint8_t version, const std::vector<std::pair<uint32_t, int32_t>>& entries) {
    std::vector<uint8_t> b;
    push_be32(b, static_cast<uint32_t>(entries.size()));
    for (const auto& [cnt, off] : entries) {
        push_be32(b, cnt);
        push_be32(b, static_cast<uint32_t>(off));
    }
    return make_fullbox("ctts", version, 0, b);
}

std::vector<uint8_t> make_stsc(const std::vector<std::tuple<uint32_t, uint32_t, uint32_t>>& entries) {
    std::vector<uint8_t> b;
    push_be32(b, static_cast<uint32_t>(entries.size()));
    for (const auto& [fc, spc, sdi] : entries) {
        push_be32(b, fc);
        push_be32(b, spc);
        push_be32(b, sdi);
    }
    return make_fullbox("stsc", 0, 0, b);
}

std::vector<uint8_t> make_stsz(uint32_t uniform_size, const std::vector<uint32_t>& sizes, uint32_t count) {
    std::vector<uint8_t> b;
    push_be32(b, uniform_size);
    push_be32(b, count);
    if (uniform_size == 0) {
        for (uint32_t s : sizes) {
            push_be32(b, s);
        }
    }
    return make_fullbox("stsz", 0, 0, b);
}

std::vector<uint8_t> make_stco(const std::vector<uint32_t>& offsets) {
    std::vector<uint8_t> b;
    push_be32(b, static_cast<uint32_t>(offsets.size()));
    for (uint32_t o : offsets) {
        push_be32(b, o);
    }
    return make_fullbox("stco", 0, 0, b);
}

std::vector<uint8_t> make_co64(const std::vector<uint64_t>& offsets) {
    std::vector<uint8_t> b;
    push_be32(b, static_cast<uint32_t>(offsets.size()));
    for (uint64_t o : offsets) {
        push_be64(b, o);
    }
    return make_fullbox("co64", 0, 0, b);
}

std::vector<uint8_t> make_stss(const std::vector<uint32_t>& keyframes) {
    std::vector<uint8_t> b;
    push_be32(b, static_cast<uint32_t>(keyframes.size()));
    for (uint32_t k : keyframes) {
        push_be32(b, k);
    }
    return make_fullbox("stss", 0, 0, b);
}

struct ElstSpec {
    uint64_t segment_duration;
    int64_t media_time;
    int16_t rate_int;
    int16_t rate_frac;
};

std::vector<uint8_t> make_elst(uint8_t version, const std::vector<ElstSpec>& entries) {
    std::vector<uint8_t> b;
    push_be32(b, static_cast<uint32_t>(entries.size()));
    for (const auto& e : entries) {
        if (version == 0) {
            push_be32(b, static_cast<uint32_t>(e.segment_duration));
            push_be32(b, static_cast<uint32_t>(static_cast<int32_t>(e.media_time)));
        } else {
            push_be64(b, e.segment_duration);
            push_be64(b, static_cast<uint64_t>(e.media_time));
        }
        push_be16(b, static_cast<uint16_t>(e.rate_int));
        push_be16(b, static_cast<uint16_t>(e.rate_frac));
    }
    return make_fullbox("elst", version, 0, b);
}

void write_bytes_file(const std::filesystem::path& p, const std::vector<uint8_t>& data) {
    std::ofstream ofs(p, std::ios::binary | std::ios::trunc);
    CHECK(ofs.good());
    ofs.write(reinterpret_cast<const char*>(data.data()), static_cast<std::streamsize>(data.size()));
    CHECK(ofs.good());
}

void test_prores_bframe_ctts_elst_seek_and_concurrency(const std::filesystem::path& tmp_dir) {
    // Test:
    // - mdat-first layout with large box (size == 1) + uuid box + QuickTime minf/hdlr trap
    // - Video: apch (ProRes 422 HQ), 1920x1080, colr nclx (BT.2020, Full Range)
    // - 5 decode-order frames with ctts v1 negative offsets (B-frame reordering):
    //   decode idx: 0(P0), 1(P1), 2(P2), 3(P3), 4(P4)
    //   dts_media:  0,     1000,  2000,  3000,  4000
    //   ctts_v1:    0,     +2000, -1000, +1000, -2000
    //   pts_media:  0,     3000,  1000,  4000,  2000  (sorted: P0@0, P2@1000, P4@2000, P1@3000, P3@4000)
    // - stsc: chunk 1 has 2 samples, chunk 2.. has 1 sample each -> 4 chunks for 5 samples
    // - stss: keyframes at decode 1-based {1, 4} (P0 and P3)
    // - edts/elst (v1):
    //   1) Empty edit: segment_duration = 500 (at movie_ts = 1000 => 300,000 ticks = 0.5s), media_time = -1
    //   2) Active trim edit: segment_duration = 3000 (3.0s at movie_ts = 1000), media_time = 1000 (at media_ts = 1000)
    //      Selects pts_media in [1000, 4000) => P2@1000, P4@2000, P1@3000 (P0@0 and P3@4000 trimmed!)
    //      Mapped pts_ticks:
    //        P2 -> 300,000 + 0 = 300,000
    //        P4 -> 300,000 + 600,000 = 900,000
    //        P1 -> 300,000 + 1,200,000 = 1,500,000
    // - Audio track: lpcm v2 (96000.0 Hz, 6 ch) + srat override to 48000 Hz, stsz uniform 16 bytes, 2 samples

    std::vector<std::vector<uint8_t>> payloads = {
        {0xA0, 0x00, 0x01, 0x02},                   // P0 (4 bytes)
        {0xB1, 0x10, 0x11, 0x12, 0x13, 0x14},       // P1 (6 bytes)
        {0xC2, 0x20, 0x21, 0x22, 0x23},             // P2 (5 bytes)
        {0xD3, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35}, // P3 (7 bytes)
        {0xE4, 0x40, 0x41}                          // P4 (3 bytes)
    };
    std::vector<uint8_t> audio_payload(32, 0x5A);

    std::vector<uint8_t> file;
    append_vec(file, make_ftyp("qt  ", "qt  "));

    // UUID box (16-byte usertype + 4-byte dummy)
    {
        std::vector<uint8_t> uuid_payload(20, 0x77);
        append_vec(file, make_box("uuid", uuid_payload));
    }

    // Build mdat using size==1 (largesize)
    std::vector<uint8_t> mdat_body;
    const uint64_t mdat_data_start = file.size() + 16; // 16-byte largesize header
    const uint64_t chunk0_off = mdat_data_start + mdat_body.size();
    append_vec(mdat_body, payloads[0]);
    append_vec(mdat_body, payloads[1]);
    const uint64_t chunk1_off = mdat_data_start + mdat_body.size();
    append_vec(mdat_body, payloads[2]);
    const uint64_t chunk2_off = mdat_data_start + mdat_body.size();
    append_vec(mdat_body, payloads[3]);
    const uint64_t chunk3_off = mdat_data_start + mdat_body.size();
    append_vec(mdat_body, payloads[4]);
    const uint64_t audio_chunk_off = mdat_data_start + mdat_body.size();
    append_vec(mdat_body, audio_payload);

    append_vec(file, make_large_box("mdat", mdat_body));

    // Video stbl
    std::vector<uint8_t> v_stbl;
    append_vec(v_stbl, make_video_stsd("apch", 1920, 1080, make_colr_nclx(9, 16, 9, true)));
    append_vec(v_stbl, make_stts({{5, 1000}}));
    append_vec(v_stbl, make_ctts(1, {{1, 0}, {1, 2000}, {1, -1000}, {1, 1000}, {1, -2000}}));
    append_vec(v_stbl, make_stsc({{1, 2, 1}, {2, 1, 1}}));
    append_vec(v_stbl, make_stsz(0, {4, 6, 5, 7, 3}, 5));
    append_vec(v_stbl, make_co64({chunk0_off, chunk1_off, chunk2_off, chunk3_off}));
    append_vec(v_stbl, make_stss({1, 4}));

    // QuickTime minf with nested dhlr hdlr to verify minf/hdlr does not clobber mdia/hdlr
    std::vector<uint8_t> v_minf;
    append_vec(v_minf, make_hdlr("alis"));
    append_vec(v_minf, make_box("stbl", v_stbl));

    std::vector<uint8_t> v_mdia;
    append_vec(v_mdia, make_mdhd(1000, 5000));
    append_vec(v_mdia, make_hdlr("vide"));
    append_vec(v_mdia, make_box("minf", v_minf));

    std::vector<uint8_t> v_edts;
    append_vec(v_edts, make_elst(1, {{500, -1, 1, 0}, {3000, 1000, 1, 0}}));

    std::vector<uint8_t> v_trak;
    append_vec(v_trak, make_tkhd(1, 1920, 1080));
    append_vec(v_trak, make_box("edts", v_edts));
    append_vec(v_trak, make_box("mdia", v_mdia));

    // Audio track (v2 + srat override)
    std::vector<uint8_t> a_stbl;
    append_vec(a_stbl, make_audio_v2_stsd("lpcm", 96000.0, 6, 48000));
    append_vec(a_stbl, make_stts({{2, 1024}}));
    append_vec(a_stbl, make_stsc({{1, 2, 1}}));
    append_vec(a_stbl, make_stsz(16, {}, 2));
    append_vec(a_stbl, make_stco({static_cast<uint32_t>(audio_chunk_off)}));

    std::vector<uint8_t> a_mdia;
    append_vec(a_mdia, make_mdhd(48000, 2048));
    append_vec(a_mdia, make_hdlr("soun"));
    append_vec(a_mdia, make_box("minf", make_box("stbl", a_stbl)));

    std::vector<uint8_t> a_trak;
    append_vec(a_trak, make_tkhd(2, 0, 0));
    append_vec(a_trak, make_box("mdia", a_mdia));

    // moov with size==0 (to EOF)
    std::vector<uint8_t> moov_payload;
    append_vec(moov_payload, make_mvhd(1000, 3500));
    append_vec(moov_payload, make_box("trak", v_trak));
    append_vec(moov_payload, make_box("trak", a_trak));
    std::vector<uint8_t> moov_eof;
    push_be32(moov_eof, 0U); // size == 0 -> extends to EOF
    push_fourcc(moov_eof, "moov");
    append_vec(moov_eof, moov_payload);
    append_vec(file, moov_eof);

    const auto path = tmp_dir / "synthetic_prores_bframe_elst.mov";
    write_bytes_file(path, file);

    std::unique_ptr<NativeMovDemuxer> demuxer;
    CHECK(NativeMovDemuxer::open(path.string(), demuxer) == NLE_OK);
    CHECK(demuxer != nullptr);

    const MovInfo& info = demuxer->info();
    CHECK(info.has_video == 1);
    CHECK(info.width == 1920);
    CHECK(info.height == 1080);
    CHECK(info.video_codec == MovCodecKind::ProRes422Hq);
    CHECK(info.color_matrix == MovColorMatrix::Bt2020);
    CHECK(info.color_range == MovColorRange::Full);
    CHECK(info.fps_num == 1 && info.fps_den == 1);
    CHECK(info.video_frame_count == 3);
    CHECK(info.duration_ticks == 2'100'000); // 0.5s empty + 3.0s active = 3.5s = 2,100,000 ticks

    CHECK(info.has_audio == 1);
    CHECK(info.audio_codec == MovCodecKind::Pcm);
    CHECK(info.audio_channels == 6);
    CHECK(info.audio_sample_rate == 48000); // srat override applied over 96000.0
    CHECK(demuxer->audio_sample_count() == 2);

    // Check presentation order, sample_index == i, keyframes, and leading delay preserved
    MovSampleEntry s0{}, s1{}, s2{};
    CHECK(demuxer->get_sample_info(0, s0) == NLE_OK);
    CHECK(demuxer->get_sample_info(1, s1) == NLE_OK);
    CHECK(demuxer->get_sample_info(2, s2) == NLE_OK);
    CHECK(s0.sample_index == 0 && s0.pts_ticks == 300'000 && s0.is_keyframe == 0); // P2
    CHECK(s1.sample_index == 1 && s1.pts_ticks == 900'000 && s1.is_keyframe == 0); // P4
    CHECK(s2.sample_index == 2 && s2.pts_ticks == 1'500'000 && s2.is_keyframe == 0); // P1

    // O(log N) seek_pts checks
    MovSampleEntry seek_res{};
    CHECK(demuxer->seek_pts(-100, seek_res) == NLE_OK && seek_res.sample_index == 0);
    CHECK(demuxer->seek_pts(0, seek_res) == NLE_OK && seek_res.sample_index == 0);
    CHECK(demuxer->seek_pts(300'000, seek_res) == NLE_OK && seek_res.sample_index == 0);
    CHECK(demuxer->seek_pts(899'999, seek_res) == NLE_OK && seek_res.sample_index == 0);
    CHECK(demuxer->seek_pts(900'000, seek_res) == NLE_OK && seek_res.sample_index == 1);
    CHECK(demuxer->seek_pts(1'499'999, seek_res) == NLE_OK && seek_res.sample_index == 1);
    CHECK(demuxer->seek_pts(1'500'000, seek_res) == NLE_OK && seek_res.sample_index == 2);
    CHECK(demuxer->seek_pts(99'000'000, seek_res) == NLE_OK && seek_res.sample_index == 2);

    // Payload verification in presentation order
    std::vector<uint8_t> bytes;
    CHECK(demuxer->read_sample(0, bytes) == NLE_OK && bytes == payloads[2]);
    CHECK(demuxer->read_sample(1, bytes) == NLE_OK && bytes == payloads[4]);
    CHECK(demuxer->read_sample(2, bytes) == NLE_OK && bytes == payloads[1]);

    // read_sample_into bounds checks
    size_t out_len = 0;
    uint8_t small_buf[2]{};
    CHECK(demuxer->read_sample_into(2, nullptr, 10, out_len) == NLE_ERR_INVALID_ARG);
    CHECK(out_len == payloads[1].size());
    CHECK(demuxer->read_sample_into(2, small_buf, sizeof(small_buf), out_len) == NLE_ERR_INVALID_ARG);
    CHECK(out_len == payloads[1].size());
    CHECK(demuxer->read_sample_into(99, small_buf, sizeof(small_buf), out_len) == NLE_ERR_INVALID_ARG);

    // Concurrent read_sample stress test (mutex safety)
    std::vector<std::thread> workers;
    for (int t = 0; t < 4; ++t) {
        workers.emplace_back([&, t]() {
            for (int iter = 0; iter < 50; ++iter) {
                const uint64_t idx = static_cast<uint64_t>((t + iter) % 3);
                std::vector<uint8_t> local;
                CHECK(demuxer->read_sample(idx, local) == NLE_OK);
                if (idx == 0) CHECK(local == payloads[2]);
                if (idx == 1) CHECK(local == payloads[4]);
                if (idx == 2) CHECK(local == payloads[1]);
            }
        });
    }
    for (auto& w : workers) {
        w.join();
    }
}

void test_mp4_ctts_v0_elst_zero_duration_and_nclc(const std::filesystem::path& tmp_dir) {
    // Tests:
    // - MP4 ftyp ('isom'), avc1 + colr 'nclc' (BT.601 matrix=6, default Limited)
    // - ctts v0, stz2 (8-bit), stss absent -> all keyframes
    // - elst v0 with segment_duration == 0 (spans remaining media duration without div-by-zero)
    // - Audio mp4a v0 (44100 Hz, 2 ch)
    std::vector<uint8_t> file;
    append_vec(file, make_ftyp("isom", "mp42"));

    const std::vector<uint8_t> f0 = {1, 2, 3, 4};
    const std::vector<uint8_t> f1 = {5, 6, 7, 8, 9};
    const std::vector<uint8_t> audio_bytes = {10, 20, 30, 40};

    std::vector<uint8_t> mdat_body;
    const uint64_t mdat_base = file.size() + 8;
    const uint64_t v_off = mdat_base;
    append_vec(mdat_body, f0);
    append_vec(mdat_body, f1);
    const uint64_t a_off = mdat_base + mdat_body.size();
    append_vec(mdat_body, audio_bytes);
    append_vec(file, make_box("mdat", mdat_body));

    // stz2 8-bit
    std::vector<uint8_t> stz2_b;
    push_be32(stz2_b, 8U); // reserved(3) + field_size(1) = 8
    push_be32(stz2_b, 2U); // sample_count
    push_u8(stz2_b, 4);
    push_u8(stz2_b, 5);

    std::vector<uint8_t> v_stbl;
    append_vec(v_stbl, make_video_stsd("avc1", 720, 480, make_colr_nclc(6, 6, 6)));
    append_vec(v_stbl, make_stts({{2, 1000}}));
    append_vec(v_stbl, make_ctts(0, {{1, 500}, {1, 500}}));
    append_vec(v_stbl, make_stsc({{1, 2, 1}}));
    append_vec(v_stbl, make_fullbox("stz2", 0, 0, stz2_b));
    append_vec(v_stbl, make_stco({static_cast<uint32_t>(v_off)}));

    std::vector<uint8_t> v_mdia;
    append_vec(v_mdia, make_mdhd(30000, 2000));
    append_vec(v_mdia, make_hdlr("vide"));
    append_vec(v_mdia, make_box("minf", make_box("stbl", v_stbl)));

    std::vector<uint8_t> v_trak;
    append_vec(v_trak, make_tkhd(1, 720, 480));
    append_vec(v_trak, make_box("edts", make_elst(0, {{0, 0, 1, 0}})));
    append_vec(v_trak, make_box("mdia", v_mdia));

    // Audio v0 mp4a
    std::vector<uint8_t> a_entry(28, 0);
    a_entry[7] = 1;  // dref
    a_entry[17] = 2; // channels = 2 at +24 (payload +16)
    a_entry[24] = 0xAC;
    a_entry[25] = 0x44; // 44100 << 16 = 0xAC440000 at +32 (payload +24)
    std::vector<uint8_t> a_stsd_b;
    push_be32(a_stsd_b, 1);
    append_vec(a_stsd_b, make_box("mp4a", a_entry));

    std::vector<uint8_t> a_stbl;
    append_vec(a_stbl, make_fullbox("stsd", 0, 0, a_stsd_b));
    append_vec(a_stbl, make_stts({{1, 1024}}));
    append_vec(a_stbl, make_stsc({{1, 1, 1}}));
    append_vec(a_stbl, make_stsz(4, {}, 1));
    append_vec(a_stbl, make_stco({static_cast<uint32_t>(a_off)}));

    std::vector<uint8_t> a_mdia;
    append_vec(a_mdia, make_mdhd(44100, 1024));
    append_vec(a_mdia, make_hdlr("soun"));
    append_vec(a_mdia, make_box("minf", make_box("stbl", a_stbl)));

    std::vector<uint8_t> a_trak;
    append_vec(a_trak, make_tkhd(2, 0, 0));
    append_vec(a_trak, make_box("mdia", a_mdia));

    std::vector<uint8_t> moov_b;
    append_vec(moov_b, make_mvhd(30000, 2000));
    append_vec(moov_b, make_box("trak", v_trak));
    append_vec(moov_b, make_box("trak", a_trak));
    append_vec(file, make_box("moov", moov_b));

    const auto path = tmp_dir / "synthetic_mp4_nclc.mp4";
    write_bytes_file(path, file);

    std::unique_ptr<NativeMovDemuxer> demuxer;
    CHECK(NativeMovDemuxer::open(path.string(), demuxer) == NLE_OK);
    const MovInfo& info = demuxer->info();
    CHECK(info.video_codec == MovCodecKind::H264);
    CHECK(info.color_matrix == MovColorMatrix::Bt601);
    CHECK(info.color_range == MovColorRange::Limited);
    CHECK(info.video_frame_count == 2);
    CHECK(info.fps_num == 30 && info.fps_den == 1);
    CHECK(info.audio_codec == MovCodecKind::Aac);
    CHECK(info.audio_sample_rate == 44100);
    CHECK(info.audio_channels == 2);

    MovSampleEntry s0{}, s1{};
    CHECK(demuxer->get_sample_info(0, s0) == NLE_OK);
    CHECK(demuxer->get_sample_info(1, s1) == NLE_OK);
    CHECK(s0.is_keyframe == 1 && s1.is_keyframe == 1);
    CHECK(s0.pts_ticks == 10'000); // 500 / 30000 * 600000
    CHECK(s1.pts_ticks == 30'000); // 1500 / 30000 * 600000
}

void test_co64_gt_4gib(const std::filesystem::path& tmp_dir) {
    // 1. Metadata >4 GiB co64 index verification
    constexpr uint64_t kHighOffset = (1ULL << 32) + 0x2000ULL;
    {
        std::vector<uint8_t> file;
        append_vec(file, make_ftyp("qt  ", "qt  "));

        std::vector<uint8_t> stbl;
        append_vec(stbl, make_video_stsd("apcn", 1280, 720, {}));
        append_vec(stbl, make_stts({{1, 1000}}));
        append_vec(stbl, make_stsc({{1, 1, 1}}));
        append_vec(stbl, make_stsz(64, {}, 1));
        append_vec(stbl, make_co64({kHighOffset}));

        std::vector<uint8_t> mdia;
        append_vec(mdia, make_mdhd(24000, 1000));
        append_vec(mdia, make_hdlr("vide"));
        append_vec(mdia, make_box("minf", make_box("stbl", stbl)));

        std::vector<uint8_t> trak;
        append_vec(trak, make_tkhd(1, 1280, 720));
        append_vec(trak, make_box("mdia", mdia));

        std::vector<uint8_t> moov;
        append_vec(moov, make_mvhd(24000, 1000));
        append_vec(moov, make_box("trak", trak));
        append_vec(file, make_box("moov", moov));

        const auto path = tmp_dir / "co64_index.mov";
        write_bytes_file(path, file);

        std::unique_ptr<NativeMovDemuxer> demuxer;
        CHECK(NativeMovDemuxer::open(path.string(), demuxer) == NLE_OK);
        MovSampleEntry s{};
        CHECK(demuxer->get_sample_info(0, s) == NLE_OK);
        CHECK(s.file_offset == kHighOffset);
        CHECK(s.size_bytes == 64);
        // Reading past actual file size must fail cleanly
        std::vector<uint8_t> out;
        CHECK(demuxer->read_sample(0, out) == NLE_ERR_PARSE);
    }

#ifdef _WIN32
    // 2. Real sparse >4 GiB file I/O test on NTFS (0 disk space allocated for sparse hole)
    const auto sparse_path = tmp_dir / "co64_sparse_gt4g.mov";
    HANDLE h = CreateFileW(
        sparse_path.c_str(),
        GENERIC_WRITE | GENERIC_READ,
        0,
        nullptr,
        CREATE_ALWAYS,
        FILE_ATTRIBUTE_NORMAL,
        nullptr
    );
    if (h != INVALID_HANDLE_VALUE) {
        DWORD bytes_ret = 0;
        const BOOL sparse_ok = DeviceIoControl(
            h, FSCTL_SET_SPARSE, nullptr, 0, nullptr, 0, &bytes_ret, nullptr
        );
        if (sparse_ok) {
            const std::vector<uint8_t> magic = {'i', 'c', 'p', 'f', 0xCA, 0xFE, 0xBA, 0xBE};
            const uint64_t sample_offset = (1ULL << 32) + 4096ULL;
            const uint64_t mdat_total = sample_offset + magic.size() - 20ULL; // after 20-byte ftyp

            auto write_at = [&](uint64_t off, const void* ptr, DWORD len) {
                LARGE_INTEGER li{};
                li.QuadPart = static_cast<LONGLONG>(off);
                CHECK(SetFilePointerEx(h, li, nullptr, FILE_BEGIN));
                DWORD written = 0;
                CHECK(WriteFile(h, ptr, len, &written, nullptr) && written == len);
            };

            const auto ftyp = make_ftyp("qt  ", "qt  ");
            CHECK(ftyp.size() == 20);
            write_at(0, ftyp.data(), static_cast<DWORD>(ftyp.size()));

            // largesize mdat header at offset 20
            std::vector<uint8_t> mdat_hdr;
            push_be32(mdat_hdr, 1U);
            push_fourcc(mdat_hdr, "mdat");
            push_be64(mdat_hdr, mdat_total);
            write_at(20, mdat_hdr.data(), static_cast<DWORD>(mdat_hdr.size()));

            // Write sample payload at >4 GiB offset
            write_at(sample_offset, magic.data(), static_cast<DWORD>(magic.size()));

            // Write moov right after sample_offset + magic.size()
            std::vector<uint8_t> stbl;
            append_vec(stbl, make_video_stsd("apcn", 3840, 2160, {}));
            append_vec(stbl, make_stts({{1, 1001}}));
            append_vec(stbl, make_stsc({{1, 1, 1}}));
            append_vec(stbl, make_stsz(static_cast<uint32_t>(magic.size()), {}, 1));
            append_vec(stbl, make_co64({sample_offset}));

            std::vector<uint8_t> mdia;
            append_vec(mdia, make_mdhd(60000, 1001));
            append_vec(mdia, make_hdlr("vide"));
            append_vec(mdia, make_box("minf", make_box("stbl", stbl)));

            std::vector<uint8_t> trak;
            append_vec(trak, make_tkhd(1, 3840, 2160));
            append_vec(trak, make_box("mdia", mdia));

            std::vector<uint8_t> moov_b;
            append_vec(moov_b, make_mvhd(60000, 1001));
            append_vec(moov_b, make_box("trak", trak));
            const auto moov = make_box("moov", moov_b);
            write_at(sample_offset + magic.size(), moov.data(), static_cast<DWORD>(moov.size()));

            CloseHandle(h);
            h = INVALID_HANDLE_VALUE;

            std::unique_ptr<NativeMovDemuxer> demuxer;
            CHECK(NativeMovDemuxer::open(sparse_path.string(), demuxer) == NLE_OK);
            CHECK(demuxer->file_size() > (1ULL << 32));
            std::vector<uint8_t> read_back;
            CHECK(demuxer->read_sample(0, read_back) == NLE_OK);
            CHECK(read_back == magic);
            demuxer->close();
        }
        if (h != INVALID_HANDLE_VALUE) {
            CloseHandle(h);
        }
        std::filesystem::remove(sparse_path);
    }
#endif
}

void test_corrupt_and_truncated_errors(const std::filesystem::path& tmp_dir) {
    std::unique_ptr<NativeMovDemuxer> d;
    CHECK(NativeMovDemuxer::open("", d) == NLE_ERR_INVALID_ARG);
    CHECK(NativeMovDemuxer::open((tmp_dir / "does_not_exist.mov").string(), d) == NLE_ERR_IO);

    // 1. Empty file
    {
        const auto p = tmp_dir / "empty.mov";
        write_bytes_file(p, {});
        CHECK(NativeMovDemuxer::open(p.string(), d) == NLE_ERR_PARSE);
    }
    // 2. Truncated box extending past EOF
    {
        std::vector<uint8_t> bad;
        push_be32(bad, 1000U);
        push_fourcc(bad, "moov");
        const auto p = tmp_dir / "trunc_box.mov";
        write_bytes_file(p, bad);
        CHECK(NativeMovDemuxer::open(p.string(), d) == NLE_ERR_PARSE);
    }
    // 3. Invalid largesize < 16
    {
        std::vector<uint8_t> bad;
        push_be32(bad, 1U);
        push_fourcc(bad, "free");
        push_be64(bad, 12ULL);
        const auto p = tmp_dir / "bad_largesize.mov";
        write_bytes_file(p, bad);
        CHECK(NativeMovDemuxer::open(p.string(), d) == NLE_ERR_PARSE);
    }
    // 4. Corrupt stsz entry_count overflow
    {
        std::vector<uint8_t> bad_stsz;
        push_be32(bad_stsz, 0U);          // sample_size = 0
        push_be32(bad_stsz, 0xFFFFFFFFU); // huge count!
        std::vector<uint8_t> stbl;
        append_vec(stbl, make_video_stsd("apcn", 640, 360, {}));
        append_vec(stbl, make_fullbox("stsz", 0, 0, bad_stsz));
        std::vector<uint8_t> mdia;
        append_vec(mdia, make_mdhd(24000, 1000));
        append_vec(mdia, make_hdlr("vide"));
        append_vec(mdia, make_box("minf", make_box("stbl", stbl)));
        std::vector<uint8_t> trak;
        append_vec(trak, make_tkhd(1, 640, 360));
        append_vec(trak, make_box("mdia", mdia));
        std::vector<uint8_t> moov;
        append_vec(moov, make_mvhd(24000, 1000));
        append_vec(moov, make_box("trak", trak));
        std::vector<uint8_t> file;
        append_vec(file, make_ftyp("qt  ", "qt  "));
        append_vec(file, make_box("moov", moov));
        const auto p = tmp_dir / "overflow_stsz.mov";
        write_bytes_file(p, file);
        CHECK(NativeMovDemuxer::open(p.string(), d) == NLE_ERR_PARSE);
    }
    // 5. Unknown ftyp brand
    {
        const auto p = tmp_dir / "bad_ftyp.mov";
        write_bytes_file(p, make_ftyp("AVI ", "RIFF"));
        CHECK(NativeMovDemuxer::open(p.string(), d) == NLE_ERR_UNSUPPORTED);
    }
    // 6. Regression: uniform stsz (sample_size != 0) with forged sample_count = 0xFFFFFFFF
    //    must fail cleanly with NLE_ERR_PARSE instead of attempting ~172 GB allocation / throwing bad_alloc
    {
        std::vector<uint8_t> stbl;
        append_vec(stbl, make_video_stsd("apcn", 640, 360, {}));
        append_vec(stbl, make_stts({{1, 1000}}));
        append_vec(stbl, make_stsc({{1, 1, 1}}));
        append_vec(stbl, make_stsz(16U, {}, 0xFFFFFFFFU));
        append_vec(stbl, make_stco({28U}));
        std::vector<uint8_t> mdia;
        append_vec(mdia, make_mdhd(24000, 1000));
        append_vec(mdia, make_hdlr("vide"));
        append_vec(mdia, make_box("minf", make_box("stbl", stbl)));
        std::vector<uint8_t> trak;
        append_vec(trak, make_tkhd(1, 640, 360));
        append_vec(trak, make_box("mdia", mdia));
        std::vector<uint8_t> moov;
        append_vec(moov, make_mvhd(24000, 1000));
        append_vec(moov, make_box("trak", trak));
        std::vector<uint8_t> file;
        append_vec(file, make_ftyp("qt  ", "qt  "));
        append_vec(file, make_box("mdat", {1, 2, 3, 4}));
        append_vec(file, make_box("moov", moov));
        const auto p = tmp_dir / "uniform_stsz_forged_count.mov";
        write_bytes_file(p, file);
        CHECK(NativeMovDemuxer::open(p.string(), d) == NLE_ERR_PARSE);
    }
    // 7. Regression: elst active edits with huge segment_duration must saturate instead of
    //    signed int64 overflow UB wrapping video_duration_ticks negative
    {
        std::vector<uint8_t> file;
        append_vec(file, make_ftyp("qt  ", "qt  "));
        const uint64_t mdat_off = file.size() + 8;
        append_vec(file, make_box("mdat", {1, 2, 3, 4}));

        std::vector<uint8_t> stbl;
        append_vec(stbl, make_video_stsd("apcn", 640, 360, {}));
        append_vec(stbl, make_stts({{1, 1000}}));
        append_vec(stbl, make_stsc({{1, 1, 1}}));
        append_vec(stbl, make_stsz(4U, {}, 1U));
        append_vec(stbl, make_co64({mdat_off}));
        std::vector<uint8_t> mdia;
        append_vec(mdia, make_mdhd(600000, 1000));
        append_vec(mdia, make_hdlr("vide"));
        append_vec(mdia, make_box("minf", make_box("stbl", stbl)));
        std::vector<uint8_t> trak;
        append_vec(trak, make_tkhd(1, 640, 360));
        append_vec(trak, make_box("edts", make_elst(1, {
            {0x7FFFFFFFFFFFFFFFULL, 0, 1, 0},
            {0x7FFFFFFFFFFFFFFFULL, 0, 1, 0},
        })));
        append_vec(trak, make_box("mdia", mdia));
        std::vector<uint8_t> moov;
        append_vec(moov, make_mvhd(600000, 100));
        append_vec(moov, make_box("trak", trak));
        append_vec(file, make_box("moov", moov));
        const auto p = tmp_dir / "elst_active_duration_saturate.mov";
        write_bytes_file(p, file);
        CHECK(NativeMovDemuxer::open(p.string(), d) == NLE_OK);
        CHECK(d->info().duration_ticks > 100);
    }
}

void test_real_4k_prores_fixture_if_present() {
    const std::filesystem::path fixture(R"(D:\ysjfvpa\4k59.94fps.mov)");
    if (!std::filesystem::exists(fixture)) {
        return;
    }

    std::unique_ptr<NativeMovDemuxer> demuxer;
    CHECK(NativeMovDemuxer::open(fixture.string(), demuxer) == NLE_OK);
    const MovInfo& info = demuxer->info();
    CHECK(info.has_video == 1);
    CHECK(info.width == 3840);
    CHECK(info.height == 2160);
    CHECK(info.video_codec == MovCodecKind::ProRes422);
    CHECK(info.fps_num == 60000);
    CHECK(info.fps_den == 1001);
    CHECK(info.video_frame_count == 191);
    CHECK(info.color_matrix == MovColorMatrix::Bt709);
    CHECK(info.color_range == MovColorRange::Limited);

    // Seek to 1.0 second (600,000 ticks) -> frame 59 (59 * 10010 = 590,590 <= 600,000 < 600,600)
    MovSampleEntry s{};
    CHECK(demuxer->seek_pts(600'000, s) == NLE_OK);
    CHECK(s.sample_index == 59);

    // Verify frame 0 and frame 190 begin with ProRes 'icpf' frame magic at offset 4
    std::vector<uint8_t> pkt;
    for (uint64_t idx : {uint64_t{0}, uint64_t{190}}) {
        CHECK(demuxer->read_sample(idx, pkt) == NLE_OK);
        CHECK(pkt.size() >= 28);
        CHECK(pkt[4] == 'i' && pkt[5] == 'c' && pkt[6] == 'p' && pkt[7] == 'f');
    }
}

} // namespace

int main() {
    const auto tmp_dir = std::filesystem::temp_directory_path() / "nle_native_mov_demuxer_test";
    std::filesystem::create_directories(tmp_dir);

    test_prores_bframe_ctts_elst_seek_and_concurrency(tmp_dir);
    test_mp4_ctts_v0_elst_zero_duration_and_nclc(tmp_dir);
    test_co64_gt_4gib(tmp_dir);
    test_corrupt_and_truncated_errors(tmp_dir);
    test_real_4k_prores_fixture_if_present();

    std::error_code ec;
    std::filesystem::remove_all(tmp_dir, ec);
    return 0;
}
