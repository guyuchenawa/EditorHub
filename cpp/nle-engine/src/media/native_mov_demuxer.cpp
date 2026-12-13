#include "media/native_mov_demuxer.hpp"

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstring>
#include <limits>
#include <new>
#include <numeric>

#ifdef _WIN32
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#endif

namespace nle::media {
namespace {

constexpr uint64_t kMaxLeafBoxBytes = 256ULL * 1024ULL * 1024ULL;

constexpr uint32_t kBoxFtyp = NativeMovDemuxer::make_fourcc('f', 't', 'y', 'p');
constexpr uint32_t kBoxMoov = NativeMovDemuxer::make_fourcc('m', 'o', 'o', 'v');
constexpr uint32_t kBoxMvhd = NativeMovDemuxer::make_fourcc('m', 'v', 'h', 'd');
constexpr uint32_t kBoxTrak = NativeMovDemuxer::make_fourcc('t', 'r', 'a', 'k');
constexpr uint32_t kBoxTkhd = NativeMovDemuxer::make_fourcc('t', 'k', 'h', 'd');
constexpr uint32_t kBoxEdts = NativeMovDemuxer::make_fourcc('e', 'd', 't', 's');
constexpr uint32_t kBoxElst = NativeMovDemuxer::make_fourcc('e', 'l', 's', 't');
constexpr uint32_t kBoxMdia = NativeMovDemuxer::make_fourcc('m', 'd', 'i', 'a');
constexpr uint32_t kBoxMdhd = NativeMovDemuxer::make_fourcc('m', 'd', 'h', 'd');
constexpr uint32_t kBoxHdlr = NativeMovDemuxer::make_fourcc('h', 'd', 'l', 'r');
constexpr uint32_t kBoxMinf = NativeMovDemuxer::make_fourcc('m', 'i', 'n', 'f');
constexpr uint32_t kBoxStbl = NativeMovDemuxer::make_fourcc('s', 't', 'b', 'l');
constexpr uint32_t kBoxStsd = NativeMovDemuxer::make_fourcc('s', 't', 's', 'd');
constexpr uint32_t kBoxStts = NativeMovDemuxer::make_fourcc('s', 't', 't', 's');
constexpr uint32_t kBoxCtts = NativeMovDemuxer::make_fourcc('c', 't', 't', 's');
constexpr uint32_t kBoxStsc = NativeMovDemuxer::make_fourcc('s', 't', 's', 'c');
constexpr uint32_t kBoxStsz = NativeMovDemuxer::make_fourcc('s', 't', 's', 'z');
constexpr uint32_t kBoxStz2 = NativeMovDemuxer::make_fourcc('s', 't', 'z', '2');
constexpr uint32_t kBoxStco = NativeMovDemuxer::make_fourcc('s', 't', 'c', 'o');
constexpr uint32_t kBoxCo64 = NativeMovDemuxer::make_fourcc('c', 'o', '6', '4');
constexpr uint32_t kBoxStss = NativeMovDemuxer::make_fourcc('s', 't', 's', 's');
constexpr uint32_t kBoxUuid = NativeMovDemuxer::make_fourcc('u', 'u', 'i', 'd');
constexpr uint32_t kBoxColr = NativeMovDemuxer::make_fourcc('c', 'o', 'l', 'r');
constexpr uint32_t kBoxSrat = NativeMovDemuxer::make_fourcc('s', 'r', 'a', 't');
constexpr uint32_t kBoxWave = NativeMovDemuxer::make_fourcc('w', 'a', 'v', 'e');

constexpr uint32_t kHdlrVide = NativeMovDemuxer::make_fourcc('v', 'i', 'd', 'e');
constexpr uint32_t kHdlrSoun = NativeMovDemuxer::make_fourcc('s', 'o', 'u', 'n');

constexpr uint32_t kColrNclc = NativeMovDemuxer::make_fourcc('n', 'c', 'l', 'c');
constexpr uint32_t kColrNclx = NativeMovDemuxer::make_fourcc('n', 'c', 'l', 'x');

inline uint16_t read_be16(const uint8_t* p) noexcept {
    return static_cast<uint16_t>(
        (static_cast<uint16_t>(p[0]) << 8) |
        static_cast<uint16_t>(p[1])
    );
}

inline uint32_t read_be32(const uint8_t* p) noexcept {
    return (static_cast<uint32_t>(p[0]) << 24) |
           (static_cast<uint32_t>(p[1]) << 16) |
           (static_cast<uint32_t>(p[2]) << 8) |
           static_cast<uint32_t>(p[3]);
}

inline uint64_t read_be64(const uint8_t* p) noexcept {
    return (static_cast<uint64_t>(read_be32(p)) << 32) |
           static_cast<uint64_t>(read_be32(p + 4));
}

bool seek_file_64(std::FILE* fp, uint64_t offset, int origin) noexcept {
#ifdef _WIN32
    if (offset > static_cast<uint64_t>(std::numeric_limits<__int64>::max())) {
        return false;
    }
    return _fseeki64(fp, static_cast<__int64>(offset), origin) == 0;
#else
    if (offset > static_cast<uint64_t>(std::numeric_limits<off_t>::max())) {
        return false;
    }
    return fseeko(fp, static_cast<off_t>(offset), origin) == 0;
#endif
}

bool tell_file_64(std::FILE* fp, uint64_t& out_pos) noexcept {
#ifdef _WIN32
    const __int64 pos = _ftelli64(fp);
#else
    const off_t pos = ftello(fp);
#endif
    if (pos < 0) {
        return false;
    }
    out_pos = static_cast<uint64_t>(pos);
    return true;
}

bool read_exact_at(std::FILE* fp, uint64_t offset, uint8_t* dst, size_t len) noexcept {
    if (len == 0) {
        return true;
    }
    if (!seek_file_64(fp, offset, SEEK_SET)) {
        return false;
    }
    size_t total = 0;
    while (total < len) {
        const size_t n = std::fread(dst + total, 1, len - total, fp);
        if (n == 0) {
            return false;
        }
        total += n;
    }
    return true;
}

std::FILE* open_file_utf8(const std::string& path_utf8) noexcept {
    if (path_utf8.empty()) {
        return nullptr;
    }
#ifdef _WIN32
    const int needed = MultiByteToWideChar(
        CP_UTF8,
        MB_ERR_INVALID_CHARS,
        path_utf8.data(),
        static_cast<int>(path_utf8.size()),
        nullptr,
        0
    );
    if (needed <= 0) {
        return nullptr;
    }
    std::wstring wide(static_cast<size_t>(needed), L'\0');
    if (MultiByteToWideChar(
            CP_UTF8,
            MB_ERR_INVALID_CHARS,
            path_utf8.data(),
            static_cast<int>(path_utf8.size()),
            wide.data(),
            needed
        ) != needed) {
        return nullptr;
    }
    std::FILE* fp = nullptr;
    if (_wfopen_s(&fp, wide.c_str(), L"rb") != 0) {
        return nullptr;
    }
    return fp;
#else
    return std::fopen(path_utf8.c_str(), "rb");
#endif
}

uint64_t mul_div_u64(uint64_t val, uint64_t num, uint64_t den) noexcept {
    if (den == 0 || val == 0 || num == 0) {
        return 0;
    }
#if defined(__SIZEOF_INT128__)
    __extension__ using u128 = unsigned __int128;
    const u128 prod = static_cast<u128>(val) * static_cast<u128>(num);
    const u128 res = (prod + (static_cast<u128>(den) / 2U)) / static_cast<u128>(den);
    if (res > static_cast<u128>(std::numeric_limits<uint64_t>::max())) {
        return std::numeric_limits<uint64_t>::max();
    }
    return static_cast<uint64_t>(res);
#else
    const double d = (static_cast<double>(val) * static_cast<double>(num)) / static_cast<double>(den);
    if (d >= static_cast<double>(std::numeric_limits<uint64_t>::max())) {
        return std::numeric_limits<uint64_t>::max();
    }
    return static_cast<uint64_t>(std::llround(d));
#endif
}

int64_t mul_div_i64(int64_t val, int64_t num, int64_t den) noexcept {
    if (den <= 0 || val == 0 || num == 0) {
        return 0;
    }
    const bool neg = (val < 0) ^ (num < 0);
    const uint64_t uval = val < 0
        ? (static_cast<uint64_t>(-(val + 1)) + 1ULL)
        : static_cast<uint64_t>(val);
    const uint64_t unum = num < 0
        ? (static_cast<uint64_t>(-(num + 1)) + 1ULL)
        : static_cast<uint64_t>(num);
    const uint64_t ures = mul_div_u64(uval, unum, static_cast<uint64_t>(den));
    const uint64_t max_pos = static_cast<uint64_t>(std::numeric_limits<int64_t>::max());
    if (!neg) {
        return ures > max_pos ? std::numeric_limits<int64_t>::max() : static_cast<int64_t>(ures);
    }
    if (ures > max_pos) {
        return std::numeric_limits<int64_t>::min();
    }
    return -static_cast<int64_t>(ures);
}

int64_t add_sat_i64(int64_t a, int64_t b) noexcept {
    if (b > 0 && a > (std::numeric_limits<int64_t>::max() - b)) {
        return std::numeric_limits<int64_t>::max();
    }
    if (b < 0 && a < (std::numeric_limits<int64_t>::min() - b)) {
        return std::numeric_limits<int64_t>::min();
    }
    return a + b;
}

int64_t sub_sat_i64(int64_t a, int64_t b) noexcept {
    if (b < 0 && a > (std::numeric_limits<int64_t>::max() + b)) {
        return std::numeric_limits<int64_t>::max();
    }
    if (b > 0 && a < (std::numeric_limits<int64_t>::min() + b)) {
        return std::numeric_limits<int64_t>::min();
    }
    return a - b;
}

struct BoxHeader {
    uint64_t offset = 0;
    uint64_t size = 0;
    uint64_t header_size = 0;
    uint32_t type = 0;

    [[nodiscard]] uint64_t payload_offset() const noexcept { return offset + header_size; }
    [[nodiscard]] uint64_t payload_size() const noexcept { return size - header_size; }
    [[nodiscard]] uint64_t end() const noexcept { return offset + size; }
};

NleStatus read_box_header(
    std::FILE* fp,
    uint64_t offset,
    uint64_t range_end,
    BoxHeader& out
) noexcept {
    if (offset > range_end || (range_end - offset) < 8ULL) {
        return NLE_ERR_PARSE;
    }
    uint8_t hdr[16]{};
    if (!read_exact_at(fp, offset, hdr, 8)) {
        return NLE_ERR_IO;
    }
    const uint32_t size32 = read_be32(hdr);
    const uint32_t type = read_be32(hdr + 4);
    uint64_t box_size = size32;
    uint64_t header_size = 8;

    if (size32 == 1U) {
        if ((range_end - offset) < 16ULL) {
            return NLE_ERR_PARSE;
        }
        if (!read_exact_at(fp, offset + 8ULL, hdr + 8, 8)) {
            return NLE_ERR_IO;
        }
        box_size = read_be64(hdr + 8);
        header_size = 16;
        if (box_size < 16ULL) {
            return NLE_ERR_PARSE;
        }
    } else if (size32 == 0U) {
        box_size = range_end - offset;
    } else if (box_size < 8ULL) {
        return NLE_ERR_PARSE;
    }

    if (type == kBoxUuid) {
        if (box_size < header_size + 16ULL) {
            return NLE_ERR_PARSE;
        }
        header_size += 16ULL;
    }

    if (box_size > (range_end - offset)) {
        return NLE_ERR_PARSE;
    }

    out.offset = offset;
    out.size = box_size;
    out.header_size = header_size;
    out.type = type;
    return NLE_OK;
}

NleStatus read_box_payload(
    std::FILE* fp,
    const BoxHeader& box,
    std::vector<uint8_t>& out_buf
) {
    const uint64_t psz = box.payload_size();
    if (psz > kMaxLeafBoxBytes) {
        return NLE_ERR_PARSE;
    }
    out_buf.resize(static_cast<size_t>(psz));
    if (psz > 0 && !read_exact_at(fp, box.payload_offset(), out_buf.data(), static_cast<size_t>(psz))) {
        return NLE_ERR_IO;
    }
    return NLE_OK;
}

bool is_printable_fourcc(uint32_t fcc) noexcept {
    for (int shift = 24; shift >= 0; shift -= 8) {
        const uint8_t c = static_cast<uint8_t>((fcc >> shift) & 0xFFU);
        if (c < 0x20U || c > 0x7EU) {
            return false;
        }
    }
    return true;
}

bool is_known_brand(uint32_t fcc) noexcept {
    switch (fcc) {
        case NativeMovDemuxer::make_fourcc('q', 't', ' ', ' '):
        case NativeMovDemuxer::make_fourcc('i', 's', 'o', 'm'):
        case NativeMovDemuxer::make_fourcc('i', 's', 'o', '2'):
        case NativeMovDemuxer::make_fourcc('i', 's', 'o', '3'):
        case NativeMovDemuxer::make_fourcc('i', 's', 'o', '4'):
        case NativeMovDemuxer::make_fourcc('i', 's', 'o', '5'):
        case NativeMovDemuxer::make_fourcc('i', 's', 'o', '6'):
        case NativeMovDemuxer::make_fourcc('m', 'p', '4', '1'):
        case NativeMovDemuxer::make_fourcc('m', 'p', '4', '2'):
        case NativeMovDemuxer::make_fourcc('m', 'p', '7', '1'):
        case NativeMovDemuxer::make_fourcc('a', 'v', 'c', '1'):
        case NativeMovDemuxer::make_fourcc('h', 'v', 'c', '1'):
        case NativeMovDemuxer::make_fourcc('h', 'e', 'v', '1'):
        case NativeMovDemuxer::make_fourcc('m', '4', 'v', ' '):
        case NativeMovDemuxer::make_fourcc('m', '4', 'a', ' '):
        case NativeMovDemuxer::make_fourcc('M', '4', 'V', ' '):
        case NativeMovDemuxer::make_fourcc('M', '4', 'A', ' '):
        case NativeMovDemuxer::make_fourcc('M', '4', 'B', ' '):
        case NativeMovDemuxer::make_fourcc('M', '4', 'P', ' '):
        case NativeMovDemuxer::make_fourcc('3', 'g', 'p', '4'):
        case NativeMovDemuxer::make_fourcc('3', 'g', 'p', '5'):
        case NativeMovDemuxer::make_fourcc('3', 'g', 'p', '6'):
        case NativeMovDemuxer::make_fourcc('3', 'g', 'p', '7'):
        case NativeMovDemuxer::make_fourcc('f', '4', 'v', ' '):
        case NativeMovDemuxer::make_fourcc('d', 'a', 's', 'h'):
        case NativeMovDemuxer::make_fourcc('m', 's', 'd', 'h'):
        case NativeMovDemuxer::make_fourcc('m', 's', 'i', 'x'):
        case NativeMovDemuxer::make_fourcc('c', 'm', 'f', 'c'):
        case NativeMovDemuxer::make_fourcc('p', 'i', 'f', 'f'):
        case NativeMovDemuxer::make_fourcc('X', 'A', 'V', 'C'):
        case NativeMovDemuxer::make_fourcc('p', 'a', 'n', 'a'):
        case NativeMovDemuxer::make_fourcc('m', 'j', 'p', '2'):
        case NativeMovDemuxer::make_fourcc('m', 'j', '2', 's'):
            return true;
        default:
            return false;
    }
}

MovCodecKind classify_video_codec(uint32_t fcc) noexcept {
    switch (fcc) {
        case NativeMovDemuxer::make_fourcc('a', 'p', 'c', 'h'): return MovCodecKind::ProRes422Hq;
        case NativeMovDemuxer::make_fourcc('a', 'p', 'c', 'n'): return MovCodecKind::ProRes422;
        case NativeMovDemuxer::make_fourcc('a', 'p', 'c', 's'): return MovCodecKind::ProRes422Lt;
        case NativeMovDemuxer::make_fourcc('a', 'p', 'c', 'o'): return MovCodecKind::ProRes422Proxy;
        case NativeMovDemuxer::make_fourcc('a', 'p', '4', 'h'): return MovCodecKind::ProRes4444;
        case NativeMovDemuxer::make_fourcc('a', 'p', '4', 'x'): return MovCodecKind::ProRes4444Xq;
        case NativeMovDemuxer::make_fourcc('a', 'v', 'c', '1'):
        case NativeMovDemuxer::make_fourcc('a', 'v', 'c', '3'): return MovCodecKind::H264;
        case NativeMovDemuxer::make_fourcc('h', 'v', 'c', '1'):
        case NativeMovDemuxer::make_fourcc('h', 'e', 'v', '1'): return MovCodecKind::Hevc;
        default: return MovCodecKind::Unknown;
    }
}

MovCodecKind classify_audio_codec(uint32_t fcc) noexcept {
    switch (fcc) {
        case NativeMovDemuxer::make_fourcc('m', 'p', '4', 'a'): return MovCodecKind::Aac;
        case NativeMovDemuxer::make_fourcc('l', 'p', 'c', 'm'):
        case NativeMovDemuxer::make_fourcc('s', 'o', 'w', 't'):
        case NativeMovDemuxer::make_fourcc('t', 'w', 'o', 's'):
        case NativeMovDemuxer::make_fourcc('f', 'l', '3', '2'):
        case NativeMovDemuxer::make_fourcc('f', 'l', '6', '4'):
        case NativeMovDemuxer::make_fourcc('i', 'n', '2', '4'):
        case NativeMovDemuxer::make_fourcc('i', 'n', '3', '2'):
        case NativeMovDemuxer::make_fourcc('r', 'a', 'w', ' '):
        case NativeMovDemuxer::make_fourcc('a', 'l', 'a', 'w'):
        case NativeMovDemuxer::make_fourcc('u', 'l', 'a', 'w'): return MovCodecKind::Pcm;
        default: return MovCodecKind::Unknown;
    }
}

MovColorMatrix matrix_from_code(uint16_t matrix_coeff, uint32_t width, uint32_t height) noexcept {
    switch (matrix_coeff) {
        case 1: return MovColorMatrix::Bt709;
        case 5:
        case 6: return MovColorMatrix::Bt601;
        case 9:
        case 10: return MovColorMatrix::Bt2020;
        default:
            return (width >= 1280U || height >= 720U)
                ? MovColorMatrix::Bt709
                : MovColorMatrix::Bt601;
    }
}

struct SttsEntry {
    uint32_t sample_count = 0;
    uint32_t sample_delta = 0;
};

struct CttsEntry {
    uint32_t sample_count = 0;
    int64_t sample_offset = 0;
};

struct StscEntry {
    uint32_t first_chunk = 0;
    uint32_t samples_per_chunk = 0;
    uint32_t sample_description_index = 0;
};

struct EditEntry {
    uint64_t segment_duration = 0;
    int64_t media_time = 0;
    int16_t media_rate_integer = 1;
    int16_t media_rate_fraction = 0;
};

struct ParsedTrack {
    uint32_t track_id = 0;
    uint32_t tkhd_width = 0;
    uint32_t tkhd_height = 0;

    uint32_t media_timescale = 0;
    uint64_t media_duration = 0;
    uint32_t handler_type = 0;

    // Video stsd
    uint32_t video_fourcc = 0;
    MovCodecKind video_codec = MovCodecKind::Unknown;
    uint32_t stsd_width = 0;
    uint32_t stsd_height = 0;
    bool has_colr = false;
    uint16_t colr_matrix_code = 0;
    MovColorRange color_range = MovColorRange::Limited;

    // Audio stsd
    uint32_t audio_fourcc = 0;
    MovCodecKind audio_codec = MovCodecKind::Unknown;
    uint32_t audio_sample_rate = 0;
    uint32_t audio_channels = 0;

    // Sample tables
    bool has_stsz = false;
    uint32_t uniform_sample_size = 0;
    uint32_t stsz_sample_count = 0;
    std::vector<uint32_t> sample_sizes;

    bool has_stts = false;
    std::vector<SttsEntry> stts;
    std::vector<CttsEntry> ctts;
    bool has_stsc = false;
    std::vector<StscEntry> stsc;
    bool has_chunk_offsets = false;
    std::vector<uint64_t> chunk_offsets;
    bool has_stss = false;
    std::vector<uint32_t> sync_samples;

    // Edit list
    bool has_elst = false;
    std::vector<EditEntry> elst;
};

NleStatus parse_ftyp(const std::vector<uint8_t>& buf) noexcept {
    if (buf.size() < 8 || ((buf.size() - 8) % 4 != 0)) {
        return NLE_ERR_PARSE;
    }
    const uint32_t major_brand = read_be32(buf.data());
    if (!is_printable_fourcc(major_brand)) {
        return NLE_ERR_PARSE;
    }
    bool recognized = is_known_brand(major_brand);
    for (size_t i = 8; i + 4 <= buf.size(); i += 4) {
        const uint32_t compat = read_be32(buf.data() + i);
        if (!is_printable_fourcc(compat)) {
            return NLE_ERR_PARSE;
        }
        if (is_known_brand(compat)) {
            recognized = true;
        }
    }
    return recognized ? NLE_OK : NLE_ERR_UNSUPPORTED;
}

NleStatus parse_mvhd(
    const std::vector<uint8_t>& buf,
    uint32_t& out_timescale,
    uint64_t& out_duration
) noexcept {
    if (buf.size() < 4) {
        return NLE_ERR_PARSE;
    }
    const uint8_t version = buf[0];
    if (version == 0) {
        if (buf.size() < 20) {
            return NLE_ERR_PARSE;
        }
        out_timescale = read_be32(buf.data() + 12);
        out_duration = read_be32(buf.data() + 16);
    } else if (version == 1) {
        if (buf.size() < 32) {
            return NLE_ERR_PARSE;
        }
        out_timescale = read_be32(buf.data() + 20);
        out_duration = read_be64(buf.data() + 24);
    } else {
        return NLE_ERR_PARSE;
    }
    return (out_timescale > 0) ? NLE_OK : NLE_ERR_PARSE;
}

NleStatus parse_tkhd(const std::vector<uint8_t>& buf, ParsedTrack& trk) noexcept {
    if (buf.size() < 4) {
        return NLE_ERR_PARSE;
    }
    const uint8_t version = buf[0];
    if (version == 0) {
        if (buf.size() < 84) {
            return NLE_ERR_PARSE;
        }
        trk.track_id = read_be32(buf.data() + 12);
        trk.tkhd_width = read_be32(buf.data() + 76) >> 16;
        trk.tkhd_height = read_be32(buf.data() + 80) >> 16;
    } else if (version == 1) {
        if (buf.size() < 96) {
            return NLE_ERR_PARSE;
        }
        trk.track_id = read_be32(buf.data() + 20);
        trk.tkhd_width = read_be32(buf.data() + 88) >> 16;
        trk.tkhd_height = read_be32(buf.data() + 92) >> 16;
    } else {
        return NLE_ERR_PARSE;
    }
    return NLE_OK;
}

NleStatus parse_mdhd(const std::vector<uint8_t>& buf, ParsedTrack& trk) noexcept {
    if (buf.size() < 4) {
        return NLE_ERR_PARSE;
    }
    const uint8_t version = buf[0];
    if (version == 0) {
        if (buf.size() < 20) {
            return NLE_ERR_PARSE;
        }
        trk.media_timescale = read_be32(buf.data() + 12);
        trk.media_duration = read_be32(buf.data() + 16);
    } else if (version == 1) {
        if (buf.size() < 32) {
            return NLE_ERR_PARSE;
        }
        trk.media_timescale = read_be32(buf.data() + 20);
        trk.media_duration = read_be64(buf.data() + 24);
    } else {
        return NLE_ERR_PARSE;
    }
    return (trk.media_timescale > 0) ? NLE_OK : NLE_ERR_PARSE;
}

NleStatus parse_hdlr(const std::vector<uint8_t>& buf, ParsedTrack& trk) noexcept {
    if (buf.size() < 12) {
        return NLE_ERR_PARSE;
    }
    trk.handler_type = read_be32(buf.data() + 8);
    return NLE_OK;
}

void parse_audio_subboxes(
    const uint8_t* data,
    size_t start,
    size_t end,
    ParsedTrack& trk
) noexcept {
    size_t pos = start;
    while (pos + 8 <= end) {
        const uint32_t sz32 = read_be32(data + pos);
        if (sz32 == 0) {
            break;
        }
        const uint32_t tp = read_be32(data + pos + 4);
        uint64_t sz = sz32;
        size_t hdr = 8;
        if (sz32 == 1U) {
            if (pos + 16 > end) {
                break;
            }
            sz = read_be64(data + pos + 8);
            hdr = 16;
        }
        if (sz < hdr || sz > static_cast<uint64_t>(end - pos)) {
            break;
        }
        const size_t box_end = pos + static_cast<size_t>(sz);
        const size_t pay_start = pos + hdr;
        const size_t pay_len = box_end - pay_start;

        if (tp == kBoxSrat) {
            if (pay_len >= 8) {
                const uint32_t sr = read_be32(data + pay_start + 4);
                if (sr > 0) {
                    trk.audio_sample_rate = sr;
                }
            } else if (pay_len == 4) {
                const uint32_t sr = read_be32(data + pay_start);
                if (sr > 0) {
                    trk.audio_sample_rate = sr;
                }
            }
        } else if (tp == kBoxWave) {
            parse_audio_subboxes(data, pay_start, box_end, trk);
        }
        pos = box_end;
    }
}

NleStatus parse_stsd(const std::vector<uint8_t>& buf, ParsedTrack& trk) noexcept {
    if (buf.size() < 8) {
        return NLE_ERR_PARSE;
    }
    const uint32_t entry_count = read_be32(buf.data() + 4);
    if (entry_count == 0) {
        return NLE_ERR_PARSE;
    }

    size_t pos = 8;
    for (uint32_t e = 0; e < entry_count; ++e) {
        if (pos + 8 > buf.size()) {
            return NLE_ERR_PARSE;
        }
        const uint32_t entry_size = read_be32(buf.data() + pos);
        const uint32_t format = read_be32(buf.data() + pos + 4);
        if (entry_size < 16 || static_cast<uint64_t>(entry_size) > (buf.size() - pos)) {
            return NLE_ERR_PARSE;
        }
        const size_t entry_end = pos + entry_size;

        if (e == 0) {
            if (trk.handler_type == kHdlrVide) {
                trk.video_fourcc = format;
                trk.video_codec = classify_video_codec(format);
                if (entry_size < 86) {
                    return NLE_ERR_PARSE;
                }
                trk.stsd_width = read_be16(buf.data() + pos + 32);
                trk.stsd_height = read_be16(buf.data() + pos + 34);

                size_t sub_pos = pos + 86;
                while (sub_pos + 8 <= entry_end) {
                    const uint32_t sub_sz32 = read_be32(buf.data() + sub_pos);
                    if (sub_sz32 == 0) {
                        break;
                    }
                    const uint32_t sub_tp = read_be32(buf.data() + sub_pos + 4);
                    uint64_t sub_sz = sub_sz32;
                    size_t sub_hdr = 8;
                    if (sub_sz32 == 1U) {
                        if (sub_pos + 16 > entry_end) {
                            break;
                        }
                        sub_sz = read_be64(buf.data() + sub_pos + 8);
                        sub_hdr = 16;
                    }
                    if (sub_sz < sub_hdr || sub_sz > static_cast<uint64_t>(entry_end - sub_pos)) {
                        break;
                    }
                    const size_t sub_end = sub_pos + static_cast<size_t>(sub_sz);
                    const size_t pay_start = sub_pos + sub_hdr;
                    const size_t pay_len = sub_end - pay_start;

                    if (sub_tp == kBoxColr && pay_len >= 4) {
                        const uint32_t color_type = read_be32(buf.data() + pay_start);
                        if (color_type == kColrNclc && pay_len >= 10) {
                            trk.has_colr = true;
                            trk.colr_matrix_code = read_be16(buf.data() + pay_start + 8);
                            trk.color_range = MovColorRange::Limited;
                        } else if (color_type == kColrNclx && pay_len >= 11) {
                            trk.has_colr = true;
                            trk.colr_matrix_code = read_be16(buf.data() + pay_start + 8);
                            const uint8_t full_range_flag = (buf[pay_start + 10] >> 7) & 1U;
                            trk.color_range = (full_range_flag != 0U)
                                ? MovColorRange::Full
                                : MovColorRange::Limited;
                        }
                    }
                    sub_pos = sub_end;
                }
            } else if (trk.handler_type == kHdlrSoun) {
                trk.audio_fourcc = format;
                trk.audio_codec = classify_audio_codec(format);
                if (entry_size < 36) {
                    return NLE_ERR_PARSE;
                }
                const uint16_t version = read_be16(buf.data() + pos + 16);
                size_t sub_start = pos + 36;
                if (version == 0 || version == 1) {
                    trk.audio_channels = read_be16(buf.data() + pos + 24);
                    trk.audio_sample_rate = read_be32(buf.data() + pos + 32) >> 16;
                    if (version == 1) {
                        if (entry_size < 52) {
                            return NLE_ERR_PARSE;
                        }
                        sub_start = pos + 52;
                    }
                } else if (version == 2) {
                    if (entry_size < 72) {
                        return NLE_ERR_PARSE;
                    }
                    const uint32_t struct_size = read_be32(buf.data() + pos + 36);
                    const uint64_t sr_bits = read_be64(buf.data() + pos + 40);
                    const double sr_f64 = std::bit_cast<double>(sr_bits);
                    if (std::isfinite(sr_f64) && sr_f64 > 0.0 && sr_f64 <= 10000000.0) {
                        trk.audio_sample_rate = static_cast<uint32_t>(std::llround(sr_f64));
                    }
                    trk.audio_channels = read_be32(buf.data() + pos + 48);
                    const uint32_t hdr_end = std::max<uint32_t>(72U, struct_size);
                    sub_start = pos + std::min<uint32_t>(entry_size, hdr_end);
                } else {
                    return NLE_ERR_PARSE;
                }
                if (sub_start < entry_end) {
                    parse_audio_subboxes(buf.data(), sub_start, entry_end, trk);
                }
            }
        }
        pos = entry_end;
    }
    return NLE_OK;
}

NleStatus parse_stts(const std::vector<uint8_t>& buf, ParsedTrack& trk) {
    if (buf.size() < 8) {
        return NLE_ERR_PARSE;
    }
    const uint32_t count = read_be32(buf.data() + 4);
    const uint64_t needed = static_cast<uint64_t>(count) * 8ULL;
    if (needed > (buf.size() - 8)) {
        return NLE_ERR_PARSE;
    }
    trk.stts.resize(count);
    for (uint32_t i = 0; i < count; ++i) {
        const size_t off = 8 + static_cast<size_t>(i) * 8;
        trk.stts[i].sample_count = read_be32(buf.data() + off);
        trk.stts[i].sample_delta = read_be32(buf.data() + off + 4);
    }
    trk.has_stts = true;
    return NLE_OK;
}

NleStatus parse_ctts(const std::vector<uint8_t>& buf, ParsedTrack& trk) {
    if (buf.size() < 8) {
        return NLE_ERR_PARSE;
    }
    const uint8_t version = buf[0];
    if (version != 0 && version != 1) {
        return NLE_ERR_PARSE;
    }
    const uint32_t count = read_be32(buf.data() + 4);
    const uint64_t needed = static_cast<uint64_t>(count) * 8ULL;
    if (needed > (buf.size() - 8)) {
        return NLE_ERR_PARSE;
    }
    trk.ctts.resize(count);
    for (uint32_t i = 0; i < count; ++i) {
        const size_t off = 8 + static_cast<size_t>(i) * 8;
        trk.ctts[i].sample_count = read_be32(buf.data() + off);
        const uint32_t raw_offset = read_be32(buf.data() + off + 4);
        if (version == 0) {
            trk.ctts[i].sample_offset = static_cast<int64_t>(raw_offset);
        } else {
            trk.ctts[i].sample_offset = static_cast<int64_t>(static_cast<int32_t>(raw_offset));
        }
    }
    return NLE_OK;
}

NleStatus parse_stsc(const std::vector<uint8_t>& buf, ParsedTrack& trk) {
    if (buf.size() < 8) {
        return NLE_ERR_PARSE;
    }
    const uint32_t count = read_be32(buf.data() + 4);
    const uint64_t needed = static_cast<uint64_t>(count) * 12ULL;
    if (needed > (buf.size() - 8)) {
        return NLE_ERR_PARSE;
    }
    trk.stsc.resize(count);
    uint32_t prev_first_chunk = 0;
    for (uint32_t i = 0; i < count; ++i) {
        const size_t off = 8 + static_cast<size_t>(i) * 12;
        const uint32_t fc = read_be32(buf.data() + off);
        const uint32_t spc = read_be32(buf.data() + off + 4);
        const uint32_t sdi = read_be32(buf.data() + off + 8);
        if (fc == 0 || fc < prev_first_chunk || spc == 0) {
            return NLE_ERR_PARSE;
        }
        prev_first_chunk = fc;
        trk.stsc[i] = {fc, spc, sdi};
    }
    trk.has_stsc = true;
    return NLE_OK;
}

NleStatus parse_stsz(const std::vector<uint8_t>& buf, ParsedTrack& trk) {
    if (buf.size() < 12) {
        return NLE_ERR_PARSE;
    }
    const uint32_t sample_size = read_be32(buf.data() + 4);
    const uint32_t sample_count = read_be32(buf.data() + 8);
    trk.uniform_sample_size = sample_size;
    trk.stsz_sample_count = sample_count;
    if (sample_size == 0) {
        const uint64_t needed = static_cast<uint64_t>(sample_count) * 4ULL;
        if (needed > (buf.size() - 12)) {
            return NLE_ERR_PARSE;
        }
        trk.sample_sizes.resize(sample_count);
        for (uint32_t i = 0; i < sample_count; ++i) {
            trk.sample_sizes[i] = read_be32(buf.data() + 12 + static_cast<size_t>(i) * 4);
        }
    } else {
        trk.sample_sizes.clear();
    }
    trk.has_stsz = true;
    return NLE_OK;
}

NleStatus parse_stz2(const std::vector<uint8_t>& buf, ParsedTrack& trk) {
    if (buf.size() < 12) {
        return NLE_ERR_PARSE;
    }
    const uint8_t field_size = buf[7];
    const uint32_t sample_count = read_be32(buf.data() + 8);
    if (field_size != 4 && field_size != 8 && field_size != 16) {
        return NLE_ERR_PARSE;
    }
    uint64_t needed = 0;
    if (field_size == 4) {
        needed = (static_cast<uint64_t>(sample_count) + 1ULL) / 2ULL;
    } else if (field_size == 8) {
        needed = static_cast<uint64_t>(sample_count);
    } else {
        needed = static_cast<uint64_t>(sample_count) * 2ULL;
    }
    if (needed > (buf.size() - 12)) {
        return NLE_ERR_PARSE;
    }
    trk.uniform_sample_size = 0;
    trk.stsz_sample_count = sample_count;
    trk.sample_sizes.resize(sample_count);
    const uint8_t* p = buf.data() + 12;
    if (field_size == 4) {
        for (uint32_t i = 0; i < sample_count; ++i) {
            const uint8_t b = p[i / 2];
            trk.sample_sizes[i] = ((i & 1U) == 0U) ? ((b >> 4) & 0x0FU) : (b & 0x0FU);
        }
    } else if (field_size == 8) {
        for (uint32_t i = 0; i < sample_count; ++i) {
            trk.sample_sizes[i] = p[i];
        }
    } else {
        for (uint32_t i = 0; i < sample_count; ++i) {
            trk.sample_sizes[i] = read_be16(p + static_cast<size_t>(i) * 2);
        }
    }
    trk.has_stsz = true;
    return NLE_OK;
}

NleStatus parse_stco(const std::vector<uint8_t>& buf, ParsedTrack& trk) {
    if (buf.size() < 8) {
        return NLE_ERR_PARSE;
    }
    const uint32_t count = read_be32(buf.data() + 4);
    const uint64_t needed = static_cast<uint64_t>(count) * 4ULL;
    if (needed > (buf.size() - 8)) {
        return NLE_ERR_PARSE;
    }
    trk.chunk_offsets.resize(count);
    for (uint32_t i = 0; i < count; ++i) {
        trk.chunk_offsets[i] = read_be32(buf.data() + 8 + static_cast<size_t>(i) * 4);
    }
    trk.has_chunk_offsets = true;
    return NLE_OK;
}

NleStatus parse_co64(const std::vector<uint8_t>& buf, ParsedTrack& trk) {
    if (buf.size() < 8) {
        return NLE_ERR_PARSE;
    }
    const uint32_t count = read_be32(buf.data() + 4);
    const uint64_t needed = static_cast<uint64_t>(count) * 8ULL;
    if (needed > (buf.size() - 8)) {
        return NLE_ERR_PARSE;
    }
    trk.chunk_offsets.resize(count);
    for (uint32_t i = 0; i < count; ++i) {
        trk.chunk_offsets[i] = read_be64(buf.data() + 8 + static_cast<size_t>(i) * 8);
    }
    trk.has_chunk_offsets = true;
    return NLE_OK;
}

NleStatus parse_stss(const std::vector<uint8_t>& buf, ParsedTrack& trk) {
    if (buf.size() < 8) {
        return NLE_ERR_PARSE;
    }
    const uint32_t count = read_be32(buf.data() + 4);
    const uint64_t needed = static_cast<uint64_t>(count) * 4ULL;
    if (needed > (buf.size() - 8)) {
        return NLE_ERR_PARSE;
    }
    trk.sync_samples.resize(count);
    for (uint32_t i = 0; i < count; ++i) {
        trk.sync_samples[i] = read_be32(buf.data() + 8 + static_cast<size_t>(i) * 4);
    }
    trk.has_stss = true;
    return NLE_OK;
}

NleStatus parse_elst(const std::vector<uint8_t>& buf, ParsedTrack& trk) {
    if (buf.size() < 8) {
        return NLE_ERR_PARSE;
    }
    const uint8_t version = buf[0];
    if (version != 0 && version != 1) {
        return NLE_ERR_PARSE;
    }
    const uint32_t count = read_be32(buf.data() + 4);
    const size_t entry_bytes = (version == 0) ? 12 : 20;
    const uint64_t needed = static_cast<uint64_t>(count) * static_cast<uint64_t>(entry_bytes);
    if (needed > (buf.size() - 8)) {
        return NLE_ERR_PARSE;
    }
    trk.elst.resize(count);
    for (uint32_t i = 0; i < count; ++i) {
        const size_t off = 8 + static_cast<size_t>(i) * entry_bytes;
        EditEntry e{};
        if (version == 0) {
            e.segment_duration = read_be32(buf.data() + off);
            e.media_time = static_cast<int64_t>(static_cast<int32_t>(read_be32(buf.data() + off + 4)));
            e.media_rate_integer = static_cast<int16_t>(read_be16(buf.data() + off + 8));
            e.media_rate_fraction = static_cast<int16_t>(read_be16(buf.data() + off + 10));
        } else {
            e.segment_duration = read_be64(buf.data() + off);
            e.media_time = static_cast<int64_t>(read_be64(buf.data() + off + 8));
            e.media_rate_integer = static_cast<int16_t>(read_be16(buf.data() + off + 16));
            e.media_rate_fraction = static_cast<int16_t>(read_be16(buf.data() + off + 18));
        }
        trk.elst[i] = e;
    }
    trk.has_elst = true;
    return NLE_OK;
}

NleStatus parse_stbl(std::FILE* fp, uint64_t start, uint64_t end, ParsedTrack& trk) {
    std::vector<uint8_t> buf;
    uint64_t pos = start;
    while (pos < end) {
        BoxHeader box{};
        NleStatus st = read_box_header(fp, pos, end, box);
        if (st != NLE_OK) {
            return st;
        }
        if (box.type == kBoxStsd || box.type == kBoxStts || box.type == kBoxCtts ||
            box.type == kBoxStsc || box.type == kBoxStsz || box.type == kBoxStz2 ||
            box.type == kBoxStco || box.type == kBoxCo64 || box.type == kBoxStss) {
            st = read_box_payload(fp, box, buf);
            if (st != NLE_OK) {
                return st;
            }
            if (box.type == kBoxStsd) {
                st = parse_stsd(buf, trk);
            } else if (box.type == kBoxStts) {
                st = parse_stts(buf, trk);
            } else if (box.type == kBoxCtts) {
                st = parse_ctts(buf, trk);
            } else if (box.type == kBoxStsc) {
                st = parse_stsc(buf, trk);
            } else if (box.type == kBoxStsz) {
                st = parse_stsz(buf, trk);
            } else if (box.type == kBoxStz2) {
                st = parse_stz2(buf, trk);
            } else if (box.type == kBoxStco) {
                st = parse_stco(buf, trk);
            } else if (box.type == kBoxCo64) {
                st = parse_co64(buf, trk);
            } else if (box.type == kBoxStss) {
                st = parse_stss(buf, trk);
            }
            if (st != NLE_OK) {
                return st;
            }
        }
        pos = box.end();
    }
    return NLE_OK;
}

NleStatus parse_minf(std::FILE* fp, uint64_t start, uint64_t end, ParsedTrack& trk) {
    uint64_t pos = start;
    while (pos < end) {
        BoxHeader box{};
        NleStatus st = read_box_header(fp, pos, end, box);
        if (st != NLE_OK) {
            return st;
        }
        if (box.type == kBoxStbl) {
            st = parse_stbl(fp, box.payload_offset(), box.end(), trk);
            if (st != NLE_OK) {
                return st;
            }
        }
        pos = box.end();
    }
    return NLE_OK;
}

NleStatus parse_mdia(std::FILE* fp, uint64_t start, uint64_t end, ParsedTrack& trk) {
    std::vector<uint8_t> buf;
    uint64_t pos = start;
    while (pos < end) {
        BoxHeader box{};
        NleStatus st = read_box_header(fp, pos, end, box);
        if (st != NLE_OK) {
            return st;
        }
        if (box.type == kBoxMdhd) {
            st = read_box_payload(fp, box, buf);
            if (st != NLE_OK) return st;
            st = parse_mdhd(buf, trk);
            if (st != NLE_OK) return st;
        } else if (box.type == kBoxHdlr) {
            st = read_box_payload(fp, box, buf);
            if (st != NLE_OK) return st;
            st = parse_hdlr(buf, trk);
            if (st != NLE_OK) return st;
        } else if (box.type == kBoxMinf) {
            st = parse_minf(fp, box.payload_offset(), box.end(), trk);
            if (st != NLE_OK) return st;
        }
        pos = box.end();
    }
    return NLE_OK;
}

NleStatus parse_edts(std::FILE* fp, uint64_t start, uint64_t end, ParsedTrack& trk) {
    std::vector<uint8_t> buf;
    uint64_t pos = start;
    while (pos < end) {
        BoxHeader box{};
        NleStatus st = read_box_header(fp, pos, end, box);
        if (st != NLE_OK) {
            return st;
        }
        if (box.type == kBoxElst) {
            st = read_box_payload(fp, box, buf);
            if (st != NLE_OK) return st;
            st = parse_elst(buf, trk);
            if (st != NLE_OK) return st;
        }
        pos = box.end();
    }
    return NLE_OK;
}

NleStatus parse_trak(std::FILE* fp, uint64_t start, uint64_t end, ParsedTrack& trk) {
    std::vector<uint8_t> buf;
    uint64_t pos = start;
    while (pos < end) {
        BoxHeader box{};
        NleStatus st = read_box_header(fp, pos, end, box);
        if (st != NLE_OK) {
            return st;
        }
        if (box.type == kBoxTkhd) {
            st = read_box_payload(fp, box, buf);
            if (st != NLE_OK) return st;
            st = parse_tkhd(buf, trk);
            if (st != NLE_OK) return st;
        } else if (box.type == kBoxEdts) {
            st = parse_edts(fp, box.payload_offset(), box.end(), trk);
            if (st != NLE_OK) return st;
        } else if (box.type == kBoxMdia) {
            st = parse_mdia(fp, box.payload_offset(), box.end(), trk);
            if (st != NLE_OK) return st;
        }
        pos = box.end();
    }
    return NLE_OK;
}

struct RawSample {
    uint64_t file_offset = 0;
    uint32_t size_bytes = 0;
    uint32_t is_keyframe = 0;
    int64_t dts_media = 0;
    int64_t pts_media = 0;
    int64_t duration_media = 0;
};

NleStatus build_track_samples(
    const ParsedTrack& trk,
    uint32_t movie_timescale,
    uint64_t file_size,
    std::vector<MovSampleEntry>& out_samples,
    int64_t& out_track_duration_ticks
) {
    out_samples.clear();
    out_track_duration_ticks = 0;

    if (trk.media_timescale == 0) {
        return NLE_ERR_PARSE;
    }

    const uint32_t n = trk.stsz_sample_count;
    if (n == 0) {
        return NLE_OK;
    }
    if (!trk.has_stsz || !trk.has_stsc || !trk.has_chunk_offsets || !trk.has_stts) {
        return NLE_ERR_PARSE;
    }
    if (trk.stsc.empty() || trk.chunk_offsets.empty() || trk.stts.empty()) {
        return NLE_ERR_PARSE;
    }

    // Validate stsc + chunk_offsets coverage and uniform sample byte total before allocating RawSample[n]
    const size_t chunk_count = trk.chunk_offsets.size();
    uint64_t stsc_covered_samples = 0;
    for (size_t i = 0; i < trk.stsc.size(); ++i) {
        const uint64_t fc = trk.stsc[i].first_chunk;
        if (fc > chunk_count) {
            break;
        }
        const uint64_t next_fc = (i + 1 < trk.stsc.size())
            ? std::min<uint64_t>(trk.stsc[i + 1].first_chunk, chunk_count + 1ULL)
            : (chunk_count + 1ULL);
        if (next_fc < fc) {
            return NLE_ERR_PARSE;
        }
        const uint64_t num_chunks = next_fc - fc;
        const uint64_t spc = trk.stsc[i].samples_per_chunk;
        if (num_chunks > 0 && spc > (std::numeric_limits<uint64_t>::max() - stsc_covered_samples) / num_chunks) {
            stsc_covered_samples = std::numeric_limits<uint64_t>::max();
            break;
        }
        stsc_covered_samples += num_chunks * spc;
    }
    if (static_cast<uint64_t>(n) > stsc_covered_samples) {
        return NLE_ERR_PARSE;
    }
    if (trk.uniform_sample_size != 0U) {
        const uint64_t total_sample_bytes =
            static_cast<uint64_t>(n) * static_cast<uint64_t>(trk.uniform_sample_size);
        if (total_sample_bytes > file_size) {
            return NLE_ERR_PARSE;
        }
    }

    std::vector<RawSample> raw(n);

    // 1. Sizes & chunk offsets via stsc + stco/co64
    size_t stsc_idx = 0;
    uint32_t sample_idx = 0;
    for (size_t c = 0; c < chunk_count && sample_idx < n; ++c) {
        const uint32_t chunk_1based = static_cast<uint32_t>(c + 1);
        while (stsc_idx + 1 < trk.stsc.size() &&
               chunk_1based >= trk.stsc[stsc_idx + 1].first_chunk) {
            ++stsc_idx;
        }
        if (chunk_1based < trk.stsc[stsc_idx].first_chunk) {
            return NLE_ERR_PARSE;
        }
        const uint32_t spc = trk.stsc[stsc_idx].samples_per_chunk;
        uint64_t offset = trk.chunk_offsets[c];
        for (uint32_t k = 0; k < spc && sample_idx < n; ++k) {
            const uint32_t sz = (trk.uniform_sample_size != 0U)
                ? trk.uniform_sample_size
                : trk.sample_sizes[sample_idx];
            if (static_cast<uint64_t>(sz) > (std::numeric_limits<uint64_t>::max() - offset)) {
                return NLE_ERR_PARSE;
            }
            raw[sample_idx].file_offset = offset;
            raw[sample_idx].size_bytes = sz;
            offset += sz;
            ++sample_idx;
        }
    }
    if (sample_idx < n) {
        return NLE_ERR_PARSE;
    }

    // 2. Decoding timestamps & durations from stts
    int64_t dts = 0;
    uint32_t last_delta = 0;
    sample_idx = 0;
    for (const auto& e : trk.stts) {
        last_delta = e.sample_delta;
        for (uint32_t k = 0; k < e.sample_count && sample_idx < n; ++k) {
            raw[sample_idx].dts_media = dts;
            raw[sample_idx].pts_media = dts;
            raw[sample_idx].duration_media = static_cast<int64_t>(e.sample_delta);
            dts = add_sat_i64(dts, static_cast<int64_t>(e.sample_delta));
            ++sample_idx;
        }
        if (sample_idx >= n) {
            break;
        }
    }
    while (sample_idx < n) {
        raw[sample_idx].dts_media = dts;
        raw[sample_idx].pts_media = dts;
        raw[sample_idx].duration_media = static_cast<int64_t>(last_delta);
        dts = add_sat_i64(dts, static_cast<int64_t>(last_delta));
        ++sample_idx;
    }

    // 3. Composition time offsets from ctts (optional)
    if (!trk.ctts.empty()) {
        sample_idx = 0;
        for (const auto& e : trk.ctts) {
            for (uint32_t k = 0; k < e.sample_count && sample_idx < n; ++k) {
                raw[sample_idx].pts_media = add_sat_i64(raw[sample_idx].dts_media, e.sample_offset);
                ++sample_idx;
            }
            if (sample_idx >= n) {
                break;
            }
        }
    }

    // 4. Keyframes from stss (absent => all keyframes)
    if (!trk.has_stss) {
        for (uint32_t i = 0; i < n; ++i) {
            raw[i].is_keyframe = 1U;
        }
    } else {
        for (uint32_t sync_1based : trk.sync_samples) {
            if (sync_1based >= 1U && sync_1based <= n) {
                raw[sync_1based - 1U].is_keyframe = 1U;
            }
        }
    }

    // Compute max media end for segment_duration == 0 handling
    int64_t max_media_end = 0;
    for (const auto& r : raw) {
        max_media_end = std::max(max_media_end, add_sat_i64(r.pts_media, r.duration_media));
    }
    if (trk.media_duration <= static_cast<uint64_t>(std::numeric_limits<int64_t>::max())) {
        max_media_end = std::max(max_media_end, static_cast<int64_t>(trk.media_duration));
    }

    // 5. Apply edit list (edts/elst) if present and non-empty
    const int64_t media_ts = static_cast<int64_t>(trk.media_timescale);
    if (!trk.has_elst || trk.elst.empty()) {
        out_samples.resize(n);
        for (uint32_t i = 0; i < n; ++i) {
            out_samples[i].file_offset = raw[i].file_offset;
            out_samples[i].size_bytes = raw[i].size_bytes;
            out_samples[i].is_keyframe = raw[i].is_keyframe;
            out_samples[i].pts_ticks = mul_div_i64(raw[i].pts_media, kMovTicksPerSecond, media_ts);
            out_samples[i].dts_ticks = mul_div_i64(raw[i].dts_media, kMovTicksPerSecond, media_ts);
            out_samples[i].duration_ticks = mul_div_i64(raw[i].duration_media, kMovTicksPerSecond, media_ts);
            out_track_duration_ticks = std::max(
                out_track_duration_ticks,
                add_sat_i64(out_samples[i].pts_ticks, out_samples[i].duration_ticks)
            );
        }
    } else {
        if (movie_timescale == 0) {
            return NLE_ERR_PARSE;
        }
        // Build index sorted by pts_media for O(log N + K) edit slicing
        std::vector<uint32_t> by_pts(n);
        std::iota(by_pts.begin(), by_pts.end(), 0U);
        std::stable_sort(by_pts.begin(), by_pts.end(), [&](uint32_t a, uint32_t b) {
            return raw[a].pts_media < raw[b].pts_media;
        });

        int64_t movie_cursor_ticks = 0;
        for (const auto& edit : trk.elst) {
            if (edit.media_time < 0) {
                const uint64_t seg_ticks_u = mul_div_u64(
                    edit.segment_duration,
                    static_cast<uint64_t>(kMovTicksPerSecond),
                    static_cast<uint64_t>(movie_timescale)
                );
                const int64_t seg_ticks = static_cast<int64_t>(std::min<uint64_t>(
                    seg_ticks_u,
                    static_cast<uint64_t>(std::numeric_limits<int64_t>::max())
                ));
                movie_cursor_ticks = add_sat_i64(movie_cursor_ticks, seg_ticks);
                continue;
            }

            int64_t seg_end_media = edit.media_time;
            int64_t seg_ticks = 0;
            if (edit.segment_duration == 0) {
                if (max_media_end > edit.media_time) {
                    seg_end_media = max_media_end;
                    seg_ticks = mul_div_i64(
                        sub_sat_i64(seg_end_media, edit.media_time),
                        kMovTicksPerSecond,
                        media_ts
                    );
                } else {
                    continue;
                }
            } else {
                const uint64_t seg_media_u = mul_div_u64(
                    edit.segment_duration,
                    static_cast<uint64_t>(trk.media_timescale),
                    static_cast<uint64_t>(movie_timescale)
                );
                const uint64_t seg_ticks_u = mul_div_u64(
                    edit.segment_duration,
                    static_cast<uint64_t>(kMovTicksPerSecond),
                    static_cast<uint64_t>(movie_timescale)
                );
                const int64_t seg_media_i = static_cast<int64_t>(std::min<uint64_t>(
                    seg_media_u,
                    static_cast<uint64_t>(std::numeric_limits<int64_t>::max())
                ));
                seg_end_media = add_sat_i64(edit.media_time, seg_media_i);
                seg_ticks = static_cast<int64_t>(std::min<uint64_t>(
                    seg_ticks_u,
                    static_cast<uint64_t>(std::numeric_limits<int64_t>::max())
                ));
            }

            auto it = std::lower_bound(
                by_pts.begin(),
                by_pts.end(),
                edit.media_time,
                [&](uint32_t idx, int64_t target) {
                    return raw[idx].pts_media < target;
                }
            );
            for (; it != by_pts.end(); ++it) {
                const RawSample& r = raw[*it];
                if (r.pts_media >= seg_end_media) {
                    break;
                }
                MovSampleEntry entry{};
                entry.file_offset = r.file_offset;
                entry.size_bytes = r.size_bytes;
                entry.is_keyframe = r.is_keyframe;
                const int64_t rel_pts_ticks = mul_div_i64(
                    sub_sat_i64(r.pts_media, edit.media_time),
                    kMovTicksPerSecond,
                    media_ts
                );
                const int64_t rel_dts_ticks = mul_div_i64(
                    sub_sat_i64(r.dts_media, edit.media_time),
                    kMovTicksPerSecond,
                    media_ts
                );
                entry.pts_ticks = add_sat_i64(movie_cursor_ticks, rel_pts_ticks);
                entry.dts_ticks = add_sat_i64(movie_cursor_ticks, rel_dts_ticks);
                entry.duration_ticks = mul_div_i64(r.duration_media, kMovTicksPerSecond, media_ts);
                out_samples.push_back(entry);
            }

            movie_cursor_ticks = add_sat_i64(movie_cursor_ticks, seg_ticks);
        }
        out_track_duration_ticks = movie_cursor_ticks;
    }

    // 6. Presentation sort and assign contiguous 0-based sample_index
    std::stable_sort(
        out_samples.begin(),
        out_samples.end(),
        [](const MovSampleEntry& a, const MovSampleEntry& b) {
            return a.pts_ticks < b.pts_ticks;
        }
    );
    for (size_t i = 0; i < out_samples.size(); ++i) {
        out_samples[i].sample_index = static_cast<uint64_t>(i);
    }
    return NLE_OK;
}

void compute_fps(const ParsedTrack& trk, uint32_t& out_num, uint32_t& out_den) noexcept {
    out_num = 0;
    out_den = 1;
    if (trk.media_timescale == 0 || trk.stts.empty()) {
        return;
    }
    uint64_t total_samples = 0;
    uint64_t total_delta = 0;
    for (const auto& e : trk.stts) {
        total_samples += e.sample_count;
        total_delta += static_cast<uint64_t>(e.sample_count) * static_cast<uint64_t>(e.sample_delta);
    }
    if (total_samples == 0 || total_delta == 0) {
        return;
    }
    // Check if CFR (all non-zero-count entries share same delta)
    bool cfr = true;
    uint32_t common_delta = 0;
    for (const auto& e : trk.stts) {
        if (e.sample_count == 0) {
            continue;
        }
        if (common_delta == 0) {
            common_delta = e.sample_delta;
        } else if (e.sample_delta != common_delta) {
            cfr = false;
            break;
        }
    }
    if (cfr && common_delta > 0) {
        const uint32_t g = std::gcd(trk.media_timescale, common_delta);
        out_num = trk.media_timescale / g;
        out_den = common_delta / g;
        return;
    }
    // VFR average frame rate
    const uint64_t g = std::gcd(static_cast<uint64_t>(trk.media_timescale) * total_samples, total_delta);
    const uint64_t num = (static_cast<uint64_t>(trk.media_timescale) * total_samples) / (g > 0 ? g : 1);
    const uint64_t den = total_delta / (g > 0 ? g : 1);
    if (num <= std::numeric_limits<uint32_t>::max() &&
        den <= std::numeric_limits<uint32_t>::max() &&
        den > 0) {
        out_num = static_cast<uint32_t>(num);
        out_den = static_cast<uint32_t>(den);
    } else {
        const double fps = (static_cast<double>(trk.media_timescale) * static_cast<double>(total_samples)) /
                           static_cast<double>(total_delta);
        out_num = static_cast<uint32_t>(std::llround(fps * 1000.0));
        out_den = 1000U;
    }
}

} // namespace

NativeMovDemuxer::~NativeMovDemuxer() {
    close();
}

void NativeMovDemuxer::close() noexcept {
    std::lock_guard<std::mutex> lock(io_mutex_);
    if (file_ != nullptr) {
        std::fclose(file_);
        file_ = nullptr;
    }
    file_size_ = 0;
    info_ = MovInfo{};
    samples_.clear();
    audio_samples_.clear();
}

NleStatus NativeMovDemuxer::open(
    const std::string& path_utf8,
    std::unique_ptr<NativeMovDemuxer>& out_demuxer
) {
    out_demuxer.reset();
    if (path_utf8.empty()) {
        return NLE_ERR_INVALID_ARG;
    }
    try {
        auto demuxer = std::make_unique<NativeMovDemuxer>();
        const NleStatus st = demuxer->open_internal(path_utf8);
        if (st != NLE_OK) {
            return st;
        }
        out_demuxer = std::move(demuxer);
        return NLE_OK;
    } catch (const std::bad_alloc&) {
        out_demuxer.reset();
        return NLE_ERR_OUT_OF_MEMORY;
    }
}

NleStatus NativeMovDemuxer::open_internal(const std::string& path_utf8) {
    close();

    std::FILE* fp = open_file_utf8(path_utf8);
    if (fp == nullptr) {
        return NLE_ERR_IO;
    }

    if (!seek_file_64(fp, 0, SEEK_END)) {
        std::fclose(fp);
        return NLE_ERR_IO;
    }
    uint64_t fsz = 0;
    if (!tell_file_64(fp, fsz) || fsz < 8ULL) {
        std::fclose(fp);
        return NLE_ERR_PARSE;
    }
    if (!seek_file_64(fp, 0, SEEK_SET)) {
        std::fclose(fp);
        return NLE_ERR_IO;
    }

    file_ = fp;
    file_size_ = fsz;

    bool saw_ftyp = false;
    bool saw_moov = false;
    bool saw_mvhd = false;
    uint32_t movie_timescale = 0;
    uint64_t movie_duration = 0;
    std::vector<ParsedTrack> tracks;
    std::vector<uint8_t> scratch;

    uint64_t pos = 0;
    while (pos < file_size_) {
        BoxHeader box{};
        NleStatus st = read_box_header(file_, pos, file_size_, box);
        if (st != NLE_OK) {
            close();
            return st;
        }
        if (box.type == kBoxFtyp) {
            st = read_box_payload(file_, box, scratch);
            if (st != NLE_OK) {
                close();
                return st;
            }
            st = parse_ftyp(scratch);
            if (st != NLE_OK) {
                close();
                return st;
            }
            saw_ftyp = true;
        } else if (box.type == kBoxMoov) {
            saw_moov = true;
            uint64_t mpos = box.payload_offset();
            const uint64_t mend = box.end();
            while (mpos < mend) {
                BoxHeader child{};
                st = read_box_header(file_, mpos, mend, child);
                if (st != NLE_OK) {
                    close();
                    return st;
                }
                if (child.type == kBoxMvhd) {
                    st = read_box_payload(file_, child, scratch);
                    if (st != NLE_OK) {
                        close();
                        return st;
                    }
                    st = parse_mvhd(scratch, movie_timescale, movie_duration);
                    if (st != NLE_OK) {
                        close();
                        return st;
                    }
                    saw_mvhd = true;
                } else if (child.type == kBoxTrak) {
                    ParsedTrack trk{};
                    st = parse_trak(file_, child.payload_offset(), child.end(), trk);
                    if (st != NLE_OK) {
                        close();
                        return st;
                    }
                    tracks.push_back(std::move(trk));
                }
                mpos = child.end();
            }
        }
        pos = box.end();
    }

    (void)saw_ftyp;
    if (!saw_moov || !saw_mvhd || movie_timescale == 0) {
        close();
        return NLE_ERR_PARSE;
    }

    const int64_t mvhd_duration_ticks = static_cast<int64_t>(std::min<uint64_t>(
        mul_div_u64(
            movie_duration,
            static_cast<uint64_t>(kMovTicksPerSecond),
            static_cast<uint64_t>(movie_timescale)
        ),
        static_cast<uint64_t>(std::numeric_limits<int64_t>::max())
    ));

    bool selected_video = false;
    bool selected_audio = false;
    int64_t video_duration_ticks = 0;
    int64_t audio_duration_ticks = 0;

    for (const auto& trk : tracks) {
        if (trk.handler_type == kHdlrVide && !selected_video) {
            std::vector<MovSampleEntry> built;
            int64_t trk_dur = 0;
            const NleStatus st = build_track_samples(trk, movie_timescale, file_size_, built, trk_dur);
            if (st != NLE_OK) {
                close();
                return st;
            }
            const uint32_t w = (trk.stsd_width > 0U) ? trk.stsd_width : trk.tkhd_width;
            const uint32_t h = (trk.stsd_height > 0U) ? trk.stsd_height : trk.tkhd_height;

            info_.has_video = 1U;
            info_.width = w;
            info_.height = h;
            info_.video_fourcc = trk.video_fourcc;
            info_.video_codec = trk.video_codec;
            info_.color_matrix = matrix_from_code(
                trk.has_colr ? trk.colr_matrix_code : 0U,
                w,
                h
            );
            info_.color_range = trk.has_colr ? trk.color_range : MovColorRange::Limited;
            compute_fps(trk, info_.fps_num, info_.fps_den);
            samples_ = std::move(built);
            info_.video_frame_count = static_cast<uint64_t>(samples_.size());
            video_duration_ticks = trk_dur;
            selected_video = true;
        } else if (trk.handler_type == kHdlrSoun && !selected_audio) {
            std::vector<MovSampleEntry> built;
            int64_t trk_dur = 0;
            const NleStatus st = build_track_samples(trk, movie_timescale, file_size_, built, trk_dur);
            if (st != NLE_OK) {
                close();
                return st;
            }
            info_.has_audio = 1U;
            info_.audio_sample_rate = trk.audio_sample_rate;
            info_.audio_channels = trk.audio_channels;
            info_.audio_codec = trk.audio_codec;
            info_.audio_fourcc = trk.audio_fourcc;
            audio_samples_ = std::move(built);
            audio_duration_ticks = trk_dur;
            selected_audio = true;
        }
    }

    if (!selected_video && !selected_audio) {
        close();
        return NLE_ERR_PARSE;
    }

    if (video_duration_ticks > 0) {
        info_.duration_ticks = video_duration_ticks;
    } else if (mvhd_duration_ticks > 0) {
        info_.duration_ticks = mvhd_duration_ticks;
    } else {
        info_.duration_ticks = audio_duration_ticks;
    }

    return NLE_OK;
}

NleStatus NativeMovDemuxer::get_sample_info(
    uint64_t sample_index,
    MovSampleEntry& out_sample
) const noexcept {
    if (sample_index >= samples_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    out_sample = samples_[static_cast<size_t>(sample_index)];
    return NLE_OK;
}

NleStatus NativeMovDemuxer::seek_pts(
    int64_t pts_ticks,
    MovSampleEntry& out_sample
) const noexcept {
    if (samples_.empty()) {
        return NLE_ERR_PARSE;
    }
    if (pts_ticks <= samples_.front().pts_ticks) {
        out_sample = samples_.front();
        return NLE_OK;
    }
    auto it = std::upper_bound(
        samples_.begin(),
        samples_.end(),
        pts_ticks,
        [](int64_t target, const MovSampleEntry& entry) noexcept {
            return target < entry.pts_ticks;
        }
    );
    --it;
    out_sample = *it;
    return NLE_OK;
}

NleStatus NativeMovDemuxer::read_sample(
    uint64_t sample_index,
    std::vector<uint8_t>& out_bytes
) {
    if (sample_index >= samples_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    const MovSampleEntry entry = samples_[static_cast<size_t>(sample_index)];
    try {
        out_bytes.resize(entry.size_bytes);
    } catch (const std::bad_alloc&) {
        out_bytes.clear();
        return NLE_ERR_OUT_OF_MEMORY;
    }
    size_t read_len = 0;
    const NleStatus st = read_sample_entry_into(entry, out_bytes.data(), out_bytes.size(), read_len);
    if (st != NLE_OK) {
        out_bytes.clear();
        return st;
    }
    return NLE_OK;
}

NleStatus NativeMovDemuxer::read_sample_into(
    uint64_t sample_index,
    uint8_t* dst,
    size_t cap,
    size_t& out_len
) {
    out_len = 0;
    if (sample_index >= samples_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    const MovSampleEntry entry = samples_[static_cast<size_t>(sample_index)];
    return read_sample_entry_into(entry, dst, cap, out_len);
}

NleStatus NativeMovDemuxer::get_audio_sample_info(
    uint64_t sample_index,
    MovSampleEntry& out_sample
) const noexcept {
    if (sample_index >= audio_samples_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    out_sample = audio_samples_[static_cast<size_t>(sample_index)];
    return NLE_OK;
}

NleStatus NativeMovDemuxer::seek_audio_pts(
    int64_t pts_ticks,
    MovSampleEntry& out_sample
) const noexcept {
    if (audio_samples_.empty()) {
        return NLE_ERR_PARSE;
    }
    if (pts_ticks <= audio_samples_.front().pts_ticks) {
        out_sample = audio_samples_.front();
        return NLE_OK;
    }
    auto it = std::upper_bound(
        audio_samples_.begin(),
        audio_samples_.end(),
        pts_ticks,
        [](int64_t target, const MovSampleEntry& entry) noexcept {
            return target < entry.pts_ticks;
        }
    );
    --it;
    out_sample = *it;
    return NLE_OK;
}

NleStatus NativeMovDemuxer::read_audio_sample(
    uint64_t sample_index,
    std::vector<uint8_t>& out_bytes
) {
    if (sample_index >= audio_samples_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    const MovSampleEntry entry = audio_samples_[static_cast<size_t>(sample_index)];
    try {
        out_bytes.resize(entry.size_bytes);
    } catch (const std::bad_alloc&) {
        out_bytes.clear();
        return NLE_ERR_OUT_OF_MEMORY;
    }
    size_t read_len = 0;
    const NleStatus st = read_sample_entry_into(entry, out_bytes.data(), out_bytes.size(), read_len);
    if (st != NLE_OK) {
        out_bytes.clear();
        return st;
    }
    return NLE_OK;
}

NleStatus NativeMovDemuxer::read_audio_sample_into(
    uint64_t sample_index,
    uint8_t* dst,
    size_t cap,
    size_t& out_len
) {
    out_len = 0;
    if (sample_index >= audio_samples_.size()) {
        return NLE_ERR_INVALID_ARG;
    }
    const MovSampleEntry entry = audio_samples_[static_cast<size_t>(sample_index)];
    return read_sample_entry_into(entry, dst, cap, out_len);
}

NleStatus NativeMovDemuxer::read_sample_entry_into(
    const MovSampleEntry& entry,
    uint8_t* dst,
    size_t cap,
    size_t& out_len
) {
    out_len = entry.size_bytes;
    if (entry.size_bytes == 0) {
        return NLE_OK;
    }
    if (dst == nullptr || cap < entry.size_bytes) {
        return NLE_ERR_INVALID_ARG;
    }
    std::lock_guard<std::mutex> lock(io_mutex_);
    if (file_ == nullptr) {
        return NLE_ERR_IO;
    }
    if (entry.file_offset > file_size_ ||
        static_cast<uint64_t>(entry.size_bytes) > (file_size_ - entry.file_offset)) {
        return NLE_ERR_PARSE;
    }
    if (!read_exact_at(file_, entry.file_offset, dst, entry.size_bytes)) {
        return NLE_ERR_IO;
    }
    return NLE_OK;
}

} // namespace nle::media
