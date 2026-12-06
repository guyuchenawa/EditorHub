#pragma once

#include "nle_engine_c_api.h"

#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

namespace nle::interop {

constexpr int64_t kTicksPerSecond = 600000;

struct InteropReport {
    std::string format;
    std::string direction; // "import" or "export"
    bool ok = true;
    std::string summary;
    std::vector<std::string> warnings;

    void add_warning(std::string msg);
    std::string to_json() const;
};

struct InteropKeyframe {
    int64_t time_ticks = 0;
    double value = 1.0;
};

struct InteropClip {
    std::string name;
    std::string media_path;
    int64_t start_ticks = 0;
    int64_t duration_ticks = 0;
    int64_t source_in_ticks = 0;
    double opacity = 1.0;
    double pos_x = 0.0;
    double pos_y = 0.0;
    double scale_x = 1.0;
    double scale_y = 1.0;
    double rotation_deg = 0.0;
    std::vector<InteropKeyframe> opacity_keyframes;
    int64_t transition_in_ticks = 0;
    int64_t transition_out_ticks = 0;
};

struct InteropTrack {
    std::string name;
    std::string kind = "video"; // "video" | "audio"
    bool muted = false;
    bool locked = false;
    std::vector<InteropClip> clips;
};

struct InteropMarker {
    std::string name;
    std::string comment;
    int64_t time_ticks = 0;
    int64_t duration_ticks = 0;
};

struct InteropTimeline {
    std::string name = "Imported Sequence";
    uint32_t width = 1920;
    uint32_t height = 1080;
    uint32_t fps_num = 30;
    uint32_t fps_den = 1;
    bool ntsc = false;
    std::vector<InteropTrack> tracks;
    std::vector<InteropMarker> markers;

    std::string to_json() const;
    static bool from_json(const std::string& json, InteropTimeline& out);
};

struct InteropAudioClip {
    std::string name;
    std::string file_path;
    int64_t start_sample = 0;
    int64_t length_samples = 0;
    int64_t source_in_sample = 0;
    double gain_db = 0.0;
    int64_t fade_in_samples = 0;
    int64_t fade_out_samples = 0;
};

struct InteropAudioTrack {
    std::string name;
    bool muted = false;
    bool solo = false;
    double gain_db = 0.0;
    double pan = 0.0;
    std::vector<InteropAudioClip> clips;
};

struct InteropAudioMarker {
    std::string name;
    std::string comment;
    int64_t sample_offset = 0;
    int64_t duration_samples = 0;
};

struct InteropAudioSession {
    std::string name = "Audio Session";
    uint32_t sample_rate = 48000;
    uint32_t bit_depth = 32;
    std::vector<InteropAudioTrack> tracks;
    std::vector<InteropAudioMarker> markers;

    std::string to_json() const;
    static bool from_json(const std::string& json, InteropAudioSession& out);
};

bool has_pugixml() noexcept;
bool has_miniz() noexcept;

std::string json_escape(const std::string& s);
std::string path_to_file_url(const std::string& path);
std::string file_url_to_path(const std::string& url);
std::string sanitize_id(const std::string& s);

NleStatus copy_string_to_c_buf(const std::string& s, char* buf, size_t cap);

// Exact rational framerate <-> TimeTicks helpers
double effective_fps(uint32_t timebase, bool ntsc) noexcept;
int64_t frames_to_ticks(int64_t frames, uint32_t timebase, bool ntsc) noexcept;
int64_t ticks_to_frames(int64_t ticks, uint32_t timebase, bool ntsc) noexcept;

// Gzip / raw zlib helpers (powered by miniz when NLE_HAS_MINIZ=1)
bool inflate_gzip_buffer(
    const uint8_t* src,
    size_t src_len,
    std::vector<uint8_t>& out,
    size_t max_output_bytes = 64u * 1024u * 1024u
);
bool inflate_zlib_buffer(
    const uint8_t* src,
    size_t src_len,
    std::vector<uint8_t>& out,
    size_t expected_len
);
bool deflate_zlib_buffer(const uint8_t* src, size_t src_len, std::vector<uint8_t>& out);

} // namespace nle::interop
