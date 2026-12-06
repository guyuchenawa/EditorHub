#include "interop/interop_common.hpp"

#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iomanip>
#include <sstream>

#ifdef NLE_HAS_MINIZ
#include "miniz.h"
#endif

namespace nle::interop {

bool has_pugixml() noexcept {
#ifdef NLE_HAS_PUGIXML
    return true;
#else
    return false;
#endif
}

bool has_miniz() noexcept {
#ifdef NLE_HAS_MINIZ
    return true;
#else
    return false;
#endif
}

void InteropReport::add_warning(std::string msg) {
    if (!msg.empty() && warnings.size() < 256) {
        warnings.push_back(std::move(msg));
    }
}

std::string json_escape(const std::string& s) {
    std::string out;
    out.reserve(s.size() + 8);
    for (unsigned char c : s) {
        switch (c) {
            case '"': out += "\\\""; break;
            case '\\': out += "\\\\"; break;
            case '\b': out += "\\b"; break;
            case '\f': out += "\\f"; break;
            case '\n': out += "\\n"; break;
            case '\r': out += "\\r"; break;
            case '\t': out += "\\t"; break;
            default:
                if (c < 0x20) {
                    char buf[8];
                    std::snprintf(buf, sizeof(buf), "\\u%04x", static_cast<unsigned>(c));
                    out += buf;
                } else {
                    out.push_back(static_cast<char>(c));
                }
                break;
        }
    }
    return out;
}

std::string InteropReport::to_json() const {
    std::ostringstream oss;
    oss << "{\"format\":\"" << json_escape(format) << "\","
        << "\"direction\":\"" << json_escape(direction) << "\","
        << "\"ok\":" << (ok ? "true" : "false") << ","
        << "\"summary\":\"" << json_escape(summary) << "\","
        << "\"warnings\":[";
    for (size_t i = 0; i < warnings.size(); ++i) {
        if (i > 0) oss << ",";
        oss << "\"" << json_escape(warnings[i]) << "\"";
    }
    oss << "]}";
    return oss.str();
}

NleStatus copy_string_to_c_buf(const std::string& s, char* buf, size_t cap) {
    if (!buf || cap == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    if (s.size() + 1 > cap) {
        // Copy truncated null-terminated prefix so callers still see diagnostic text,
        // and signal buffer capacity error.
        const size_t n = cap - 1;
        if (n > 0) {
            std::memcpy(buf, s.data(), n);
        }
        buf[n] = '\0';
        return NLE_ERR_INVALID_ARG;
    }
    std::memcpy(buf, s.data(), s.size());
    buf[s.size()] = '\0';
    return NLE_OK;
}

static int hex_val(char c) noexcept {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return 10 + (c - 'a');
    if (c >= 'A' && c <= 'F') return 10 + (c - 'A');
    return -1;
}

std::string path_to_file_url(const std::string& path) {
    if (path.empty()) return "";
    if (path.rfind("file://", 0) == 0) return path;

    std::string norm = path;
    std::replace(norm.begin(), norm.end(), '\\', '/');

    std::string out = "file://localhost/";
    size_t start = 0;
    if (!norm.empty() && norm[0] == '/') {
        start = 1;
    }
    for (size_t i = start; i < norm.size(); ++i) {
        const unsigned char c = static_cast<unsigned char>(norm[i]);
        const bool is_unreserved =
            (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') ||
            c == '-' || c == '_' || c == '.' || c == '~' || c == '/';
        if (is_unreserved) {
            out.push_back(static_cast<char>(c));
        } else {
            char hex[4];
            std::snprintf(hex, sizeof(hex), "%%%02X", static_cast<unsigned>(c));
            out += hex;
        }
    }
    return out;
}

std::string file_url_to_path(const std::string& url) {
    if (url.empty()) return "";
    std::string body = url;
    if (body.rfind("file://localhost/", 0) == 0) {
        body = body.substr(std::strlen("file://localhost/"));
    } else if (body.rfind("file:///", 0) == 0) {
        body = body.substr(std::strlen("file:///"));
    } else if (body.rfind("file://", 0) == 0) {
        body = body.substr(std::strlen("file://"));
    } else {
        return url;
    }

    std::string decoded;
    decoded.reserve(body.size());
    for (size_t i = 0; i < body.size(); ++i) {
        if (body[i] == '%' && i + 2 < body.size()) {
            const int hi = hex_val(body[i + 1]);
            const int lo = hex_val(body[i + 2]);
            if (hi >= 0 && lo >= 0) {
                decoded.push_back(static_cast<char>((hi << 4) | lo));
                i += 2;
                continue;
            }
        }
        decoded.push_back(body[i]);
    }
    // Preserve leading slash for POSIX paths (not Windows drive letters like C:/...)
    if (decoded.size() >= 2 && decoded[1] == ':') {
        return decoded;
    }
    if (!decoded.empty() && decoded[0] != '/') {
        return "/" + decoded;
    }
    return decoded;
}

std::string sanitize_id(const std::string& s) {
    std::string out;
    out.reserve(s.size() + 4);
    for (unsigned char c : s) {
        if (std::isalnum(c)) {
            out.push_back(static_cast<char>(std::tolower(c)));
        } else if (c == '_' || c == '-' || c == ' ') {
            if (!out.empty() && out.back() != '_') out.push_back('_');
        }
    }
    while (!out.empty() && out.back() == '_') out.pop_back();
    if (out.empty()) out = "imported_preset";
    return out;
}

double effective_fps(uint32_t timebase, bool ntsc) noexcept {
    const double tb = (timebase == 0) ? 30.0 : static_cast<double>(timebase);
    return ntsc ? (tb * 1000.0 / 1001.0) : tb;
}

int64_t frames_to_ticks(int64_t frames, uint32_t timebase, bool ntsc) noexcept {
    if (timebase == 0) timebase = 30;
    if (!ntsc && (kTicksPerSecond % static_cast<int64_t>(timebase) == 0)) {
        return frames * (kTicksPerSecond / static_cast<int64_t>(timebase));
    }
    const double fps = effective_fps(timebase, ntsc);
    return static_cast<int64_t>(std::llround((static_cast<double>(frames) * static_cast<double>(kTicksPerSecond)) / fps));
}

int64_t ticks_to_frames(int64_t ticks, uint32_t timebase, bool ntsc) noexcept {
    if (timebase == 0) timebase = 30;
    if (!ntsc && (kTicksPerSecond % static_cast<int64_t>(timebase) == 0)) {
        const int64_t tpf = kTicksPerSecond / static_cast<int64_t>(timebase);
        return (ticks >= 0) ? ((ticks + tpf / 2) / tpf) : -((-ticks + tpf / 2) / tpf);
    }
    const double fps = effective_fps(timebase, ntsc);
    return static_cast<int64_t>(std::llround((static_cast<double>(ticks) * fps) / static_cast<double>(kTicksPerSecond)));
}

std::string InteropTimeline::to_json() const {
    std::ostringstream oss;
    oss << std::setprecision(9);
    oss << "{\"name\":\"" << json_escape(name) << "\","
        << "\"width\":" << width << ","
        << "\"height\":" << height << ","
        << "\"fps_num\":" << fps_num << ","
        << "\"fps_den\":" << fps_den << ","
        << "\"ntsc\":" << (ntsc ? "true" : "false") << ","
        << "\"tracks\":[";
    for (size_t ti = 0; ti < tracks.size(); ++ti) {
        if (ti > 0) oss << ",";
        const auto& tr = tracks[ti];
        oss << "{\"name\":\"" << json_escape(tr.name) << "\","
            << "\"kind\":\"" << json_escape(tr.kind) << "\","
            << "\"muted\":" << (tr.muted ? "true" : "false") << ","
            << "\"locked\":" << (tr.locked ? "true" : "false") << ","
            << "\"clips\":[";
        for (size_t ci = 0; ci < tr.clips.size(); ++ci) {
            if (ci > 0) oss << ",";
            const auto& cl = tr.clips[ci];
            oss << "{\"name\":\"" << json_escape(cl.name) << "\","
                << "\"media_path\":\"" << json_escape(cl.media_path) << "\","
                << "\"start_ticks\":" << cl.start_ticks << ","
                << "\"duration_ticks\":" << cl.duration_ticks << ","
                << "\"source_in_ticks\":" << cl.source_in_ticks << ","
                << "\"opacity\":" << cl.opacity << ","
                << "\"pos_x\":" << cl.pos_x << ","
                << "\"pos_y\":" << cl.pos_y << ","
                << "\"scale_x\":" << cl.scale_x << ","
                << "\"scale_y\":" << cl.scale_y << ","
                << "\"rotation_deg\":" << cl.rotation_deg << ","
                << "\"opacity_keyframes\":[";
            for (size_t ki = 0; ki < cl.opacity_keyframes.size(); ++ki) {
                if (ki > 0) oss << ",";
                oss << "{\"time_ticks\":" << cl.opacity_keyframes[ki].time_ticks
                    << ",\"value\":" << cl.opacity_keyframes[ki].value << "}";
            }
            oss << "],"
                << "\"transition_in_ticks\":" << cl.transition_in_ticks << ","
                << "\"transition_out_ticks\":" << cl.transition_out_ticks << "}";
        }
        oss << "]}";
    }
    oss << "],\"markers\":[";
    for (size_t mi = 0; mi < markers.size(); ++mi) {
        if (mi > 0) oss << ",";
        const auto& mk = markers[mi];
        oss << "{\"name\":\"" << json_escape(mk.name) << "\","
            << "\"comment\":\"" << json_escape(mk.comment) << "\","
            << "\"time_ticks\":" << mk.time_ticks << ","
            << "\"duration_ticks\":" << mk.duration_ticks << "}";
    }
    oss << "]}";
    return oss.str();
}

std::string InteropAudioSession::to_json() const {
    std::ostringstream oss;
    oss << std::setprecision(9);
    oss << "{\"name\":\"" << json_escape(name) << "\","
        << "\"sample_rate\":" << sample_rate << ","
        << "\"bit_depth\":" << bit_depth << ","
        << "\"tracks\":[";
    for (size_t ti = 0; ti < tracks.size(); ++ti) {
        if (ti > 0) oss << ",";
        const auto& tr = tracks[ti];
        oss << "{\"name\":\"" << json_escape(tr.name) << "\","
            << "\"muted\":" << (tr.muted ? "true" : "false") << ","
            << "\"solo\":" << (tr.solo ? "true" : "false") << ","
            << "\"gain_db\":" << tr.gain_db << ","
            << "\"pan\":" << tr.pan << ","
            << "\"clips\":[";
        for (size_t ci = 0; ci < tr.clips.size(); ++ci) {
            if (ci > 0) oss << ",";
            const auto& cl = tr.clips[ci];
            oss << "{\"name\":\"" << json_escape(cl.name) << "\","
                << "\"file_path\":\"" << json_escape(cl.file_path) << "\","
                << "\"start_sample\":" << cl.start_sample << ","
                << "\"length_samples\":" << cl.length_samples << ","
                << "\"source_in_sample\":" << cl.source_in_sample << ","
                << "\"gain_db\":" << cl.gain_db << ","
                << "\"fade_in_samples\":" << cl.fade_in_samples << ","
                << "\"fade_out_samples\":" << cl.fade_out_samples << "}";
        }
        oss << "]}";
    }
    oss << "],\"markers\":[";
    for (size_t mi = 0; mi < markers.size(); ++mi) {
        if (mi > 0) oss << ",";
        const auto& mk = markers[mi];
        oss << "{\"name\":\"" << json_escape(mk.name) << "\","
            << "\"comment\":\"" << json_escape(mk.comment) << "\","
            << "\"sample_offset\":" << mk.sample_offset << ","
            << "\"duration_samples\":" << mk.duration_samples << "}";
    }
    oss << "]}";
    return oss.str();
}

// ==================== Minimal Self-Contained JSON Parser for Exchange Payloads ====================

namespace {

struct JsonValue {
    enum class Type { Null, Bool, Number, String, Array, Object };
    Type type = Type::Null;
    bool b = false;
    double num = 0.0;
    int64_t i64 = 0;
    bool is_int = false;
    std::string str;
    std::vector<JsonValue> arr;
    std::vector<std::pair<std::string, JsonValue>> obj;

    const JsonValue* get(const char* key) const {
        if (type != Type::Object) return nullptr;
        for (const auto& kv : obj) {
            if (kv.first == key) return &kv.second;
        }
        return nullptr;
    }

    std::string as_string(const std::string& def = "") const {
        return (type == Type::String) ? str : def;
    }
    bool as_bool(bool def = false) const {
        return (type == Type::Bool) ? b : def;
    }
    double as_double(double def = 0.0) const {
        return (type == Type::Number) ? num : def;
    }
    int64_t as_i64(int64_t def = 0) const {
        if (type != Type::Number) return def;
        return is_int ? i64 : static_cast<int64_t>(std::llround(num));
    }
};

class MiniJsonParser {
public:
    explicit MiniJsonParser(const std::string& src) : s_(src) {}

    bool parse(JsonValue& out) {
        skip_ws();
        if (!parse_value(out, 0)) return false;
        skip_ws();
        return pos_ == s_.size();
    }

private:
    const std::string& s_;
    size_t pos_ = 0;

    void skip_ws() {
        while (pos_ < s_.size() && std::isspace(static_cast<unsigned char>(s_[pos_]))) {
            ++pos_;
        }
    }

    bool parse_value(JsonValue& out, int depth) {
        if (depth > 32) return false;
        skip_ws();
        if (pos_ >= s_.size()) return false;
        const char c = s_[pos_];
        if (c == '{') return parse_object(out, depth + 1);
        if (c == '[') return parse_array(out, depth + 1);
        if (c == '"') {
            out = JsonValue{};
            out.type = JsonValue::Type::String;
            return parse_string(out.str);
        }
        if (c == 't' && s_.compare(pos_, 4, "true") == 0) {
            pos_ += 4;
            out = JsonValue{};
            out.type = JsonValue::Type::Bool;
            out.b = true;
            return true;
        }
        if (c == 'f' && s_.compare(pos_, 5, "false") == 0) {
            pos_ += 5;
            out = JsonValue{};
            out.type = JsonValue::Type::Bool;
            out.b = false;
            return true;
        }
        if (c == 'n' && s_.compare(pos_, 4, "null") == 0) {
            pos_ += 4;
            out = JsonValue{};
            out.type = JsonValue::Type::Null;
            return true;
        }
        if (c == '-' || std::isdigit(static_cast<unsigned char>(c))) {
            return parse_number(out);
        }
        return false;
    }

    bool parse_string(std::string& out) {
        if (pos_ >= s_.size() || s_[pos_] != '"') return false;
        ++pos_;
        out.clear();
        while (pos_ < s_.size()) {
            const char c = s_[pos_++];
            if (c == '"') return true;
            if (c == '\\') {
                if (pos_ >= s_.size()) return false;
                const char esc = s_[pos_++];
                switch (esc) {
                    case '"': out.push_back('"'); break;
                    case '\\': out.push_back('\\'); break;
                    case '/': out.push_back('/'); break;
                    case 'b': out.push_back('\b'); break;
                    case 'f': out.push_back('\f'); break;
                    case 'n': out.push_back('\n'); break;
                    case 'r': out.push_back('\r'); break;
                    case 't': out.push_back('\t'); break;
                    case 'u': {
                        if (pos_ + 4 > s_.size()) return false;
                        unsigned cp = 0;
                        for (int k = 0; k < 4; ++k) {
                            const int hv = hex_val(s_[pos_++]);
                            if (hv < 0) return false;
                            cp = (cp << 4) | static_cast<unsigned>(hv);
                        }
                        if (cp < 0x80) {
                            out.push_back(static_cast<char>(cp));
                        } else if (cp < 0x800) {
                            out.push_back(static_cast<char>(0xC0 | (cp >> 6)));
                            out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
                        } else {
                            out.push_back(static_cast<char>(0xE0 | (cp >> 12)));
                            out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3F)));
                            out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
                        }
                        break;
                    }
                    default:
                        return false;
                }
            } else {
                out.push_back(c);
            }
        }
        return false;
    }

    bool parse_number(JsonValue& out) {
        const size_t start = pos_;
        if (s_[pos_] == '-') ++pos_;
        if (pos_ >= s_.size() || !std::isdigit(static_cast<unsigned char>(s_[pos_]))) return false;
        while (pos_ < s_.size() && std::isdigit(static_cast<unsigned char>(s_[pos_]))) ++pos_;
        bool is_float = false;
        if (pos_ < s_.size() && s_[pos_] == '.') {
            is_float = true;
            ++pos_;
            if (pos_ >= s_.size() || !std::isdigit(static_cast<unsigned char>(s_[pos_]))) return false;
            while (pos_ < s_.size() && std::isdigit(static_cast<unsigned char>(s_[pos_]))) ++pos_;
        }
        if (pos_ < s_.size() && (s_[pos_] == 'e' || s_[pos_] == 'E')) {
            is_float = true;
            ++pos_;
            if (pos_ < s_.size() && (s_[pos_] == '+' || s_[pos_] == '-')) ++pos_;
            if (pos_ >= s_.size() || !std::isdigit(static_cast<unsigned char>(s_[pos_]))) return false;
            while (pos_ < s_.size() && std::isdigit(static_cast<unsigned char>(s_[pos_]))) ++pos_;
        }
        const std::string tok = s_.substr(start, pos_ - start);
        out = JsonValue{};
        out.type = JsonValue::Type::Number;
        out.num = std::strtod(tok.c_str(), nullptr);
        if (!is_float) {
            out.is_int = true;
            out.i64 = std::strtoll(tok.c_str(), nullptr, 10);
        }
        return true;
    }

    bool parse_array(JsonValue& out, int depth) {
        ++pos_; // '['
        out = JsonValue{};
        out.type = JsonValue::Type::Array;
        skip_ws();
        if (pos_ < s_.size() && s_[pos_] == ']') {
            ++pos_;
            return true;
        }
        while (pos_ < s_.size()) {
            JsonValue elem;
            if (!parse_value(elem, depth)) return false;
            out.arr.push_back(std::move(elem));
            skip_ws();
            if (pos_ < s_.size() && s_[pos_] == ',') {
                ++pos_;
                continue;
            }
            if (pos_ < s_.size() && s_[pos_] == ']') {
                ++pos_;
                return true;
            }
            return false;
        }
        return false;
    }

    bool parse_object(JsonValue& out, int depth) {
        ++pos_; // '{'
        out = JsonValue{};
        out.type = JsonValue::Type::Object;
        skip_ws();
        if (pos_ < s_.size() && s_[pos_] == '}') {
            ++pos_;
            return true;
        }
        while (pos_ < s_.size()) {
            skip_ws();
            std::string key;
            if (!parse_string(key)) return false;
            skip_ws();
            if (pos_ >= s_.size() || s_[pos_] != ':') return false;
            ++pos_;
            JsonValue val;
            if (!parse_value(val, depth)) return false;
            out.obj.emplace_back(std::move(key), std::move(val));
            skip_ws();
            if (pos_ < s_.size() && s_[pos_] == ',') {
                ++pos_;
                continue;
            }
            if (pos_ < s_.size() && s_[pos_] == '}') {
                ++pos_;
                return true;
            }
            return false;
        }
        return false;
    }
};

} // namespace

bool InteropTimeline::from_json(const std::string& json, InteropTimeline& out) {
    JsonValue root;
    MiniJsonParser parser(json);
    if (!parser.parse(root) || root.type != JsonValue::Type::Object) {
        return false;
    }
    out = InteropTimeline{};
    if (const auto* v = root.get("name")) out.name = v->as_string("Imported Sequence");
    if (const auto* v = root.get("width")) out.width = static_cast<uint32_t>(std::max<int64_t>(16, v->as_i64(1920)));
    if (const auto* v = root.get("height")) out.height = static_cast<uint32_t>(std::max<int64_t>(16, v->as_i64(1080)));
    if (const auto* v = root.get("fps_num")) out.fps_num = static_cast<uint32_t>(std::max<int64_t>(1, v->as_i64(30)));
    if (const auto* v = root.get("fps_den")) out.fps_den = static_cast<uint32_t>(std::max<int64_t>(1, v->as_i64(1)));
    if (const auto* v = root.get("ntsc")) out.ntsc = v->as_bool(false);

    if (const auto* trs = root.get("tracks"); trs && trs->type == JsonValue::Type::Array) {
        for (const auto& tv : trs->arr) {
            if (tv.type != JsonValue::Type::Object) continue;
            InteropTrack tr;
            if (const auto* v = tv.get("name")) tr.name = v->as_string();
            if (const auto* v = tv.get("kind")) tr.kind = v->as_string("video");
            if (const auto* v = tv.get("muted")) tr.muted = v->as_bool(false);
            if (const auto* v = tv.get("locked")) tr.locked = v->as_bool(false);
            if (const auto* cls = tv.get("clips"); cls && cls->type == JsonValue::Type::Array) {
                for (const auto& cv : cls->arr) {
                    if (cv.type != JsonValue::Type::Object) continue;
                    InteropClip cl;
                    if (const auto* v = cv.get("name")) cl.name = v->as_string();
                    if (const auto* v = cv.get("media_path")) cl.media_path = v->as_string();
                    if (const auto* v = cv.get("start_ticks")) cl.start_ticks = v->as_i64(0);
                    if (const auto* v = cv.get("duration_ticks")) cl.duration_ticks = v->as_i64(0);
                    if (const auto* v = cv.get("source_in_ticks")) cl.source_in_ticks = v->as_i64(0);
                    if (const auto* v = cv.get("opacity")) cl.opacity = v->as_double(1.0);
                    if (const auto* v = cv.get("pos_x")) cl.pos_x = v->as_double(0.0);
                    if (const auto* v = cv.get("pos_y")) cl.pos_y = v->as_double(0.0);
                    if (const auto* v = cv.get("scale_x")) cl.scale_x = v->as_double(1.0);
                    if (const auto* v = cv.get("scale_y")) cl.scale_y = v->as_double(1.0);
                    if (const auto* v = cv.get("rotation_deg")) cl.rotation_deg = v->as_double(0.0);
                    if (const auto* v = cv.get("transition_in_ticks")) cl.transition_in_ticks = v->as_i64(0);
                    if (const auto* v = cv.get("transition_out_ticks")) cl.transition_out_ticks = v->as_i64(0);
                    if (const auto* kfs = cv.get("opacity_keyframes"); kfs && kfs->type == JsonValue::Type::Array) {
                        for (const auto& kv : kfs->arr) {
                            if (kv.type != JsonValue::Type::Object) continue;
                            InteropKeyframe kf;
                            if (const auto* v = kv.get("time_ticks")) kf.time_ticks = v->as_i64(0);
                            if (const auto* v = kv.get("value")) kf.value = v->as_double(1.0);
                            cl.opacity_keyframes.push_back(kf);
                        }
                    }
                    tr.clips.push_back(std::move(cl));
                }
            }
            out.tracks.push_back(std::move(tr));
        }
    }

    if (const auto* mks = root.get("markers"); mks && mks->type == JsonValue::Type::Array) {
        for (const auto& mv : mks->arr) {
            if (mv.type != JsonValue::Type::Object) continue;
            InteropMarker mk;
            if (const auto* v = mv.get("name")) mk.name = v->as_string();
            if (const auto* v = mv.get("comment")) mk.comment = v->as_string();
            if (const auto* v = mv.get("time_ticks")) mk.time_ticks = v->as_i64(0);
            if (const auto* v = mv.get("duration_ticks")) mk.duration_ticks = v->as_i64(0);
            out.markers.push_back(std::move(mk));
        }
    }
    return true;
}

bool InteropAudioSession::from_json(const std::string& json, InteropAudioSession& out) {
    JsonValue root;
    MiniJsonParser parser(json);
    if (!parser.parse(root) || root.type != JsonValue::Type::Object) {
        return false;
    }
    out = InteropAudioSession{};
    if (const auto* v = root.get("name")) out.name = v->as_string("Audio Session");
    if (const auto* v = root.get("sample_rate")) {
        out.sample_rate = static_cast<uint32_t>(std::clamp<int64_t>(v->as_i64(48000), 8000, 192000));
    }
    if (const auto* v = root.get("bit_depth")) {
        out.bit_depth = static_cast<uint32_t>(std::clamp<int64_t>(v->as_i64(32), 16, 32));
    }
    if (const auto* trs = root.get("tracks"); trs && trs->type == JsonValue::Type::Array) {
        for (const auto& tv : trs->arr) {
            if (tv.type != JsonValue::Type::Object) continue;
            InteropAudioTrack tr;
            if (const auto* v = tv.get("name")) tr.name = v->as_string();
            if (const auto* v = tv.get("muted")) tr.muted = v->as_bool(false);
            if (const auto* v = tv.get("solo")) tr.solo = v->as_bool(false);
            if (const auto* v = tv.get("gain_db")) tr.gain_db = v->as_double(0.0);
            if (const auto* v = tv.get("pan")) tr.pan = v->as_double(0.0);
            if (const auto* cls = tv.get("clips"); cls && cls->type == JsonValue::Type::Array) {
                for (const auto& cv : cls->arr) {
                    if (cv.type != JsonValue::Type::Object) continue;
                    InteropAudioClip cl;
                    if (const auto* v = cv.get("name")) cl.name = v->as_string();
                    if (const auto* v = cv.get("file_path")) cl.file_path = v->as_string();
                    if (const auto* v = cv.get("start_sample")) cl.start_sample = v->as_i64(0);
                    if (const auto* v = cv.get("length_samples")) cl.length_samples = v->as_i64(0);
                    if (const auto* v = cv.get("source_in_sample")) cl.source_in_sample = v->as_i64(0);
                    if (const auto* v = cv.get("gain_db")) cl.gain_db = v->as_double(0.0);
                    if (const auto* v = cv.get("fade_in_samples")) cl.fade_in_samples = v->as_i64(0);
                    if (const auto* v = cv.get("fade_out_samples")) cl.fade_out_samples = v->as_i64(0);
                    tr.clips.push_back(std::move(cl));
                }
            }
            out.tracks.push_back(std::move(tr));
        }
    }
    if (const auto* mks = root.get("markers"); mks && mks->type == JsonValue::Type::Array) {
        for (const auto& mv : mks->arr) {
            if (mv.type != JsonValue::Type::Object) continue;
            InteropAudioMarker mk;
            if (const auto* v = mv.get("name")) mk.name = v->as_string();
            if (const auto* v = mv.get("comment")) mk.comment = v->as_string();
            if (const auto* v = mv.get("sample_offset")) mk.sample_offset = v->as_i64(0);
            if (const auto* v = mv.get("duration_samples")) mk.duration_samples = v->as_i64(0);
            out.markers.push_back(std::move(mk));
        }
    }
    return true;
}

// ==================== miniz Gzip / Zlib Compression Helpers ====================

bool inflate_gzip_buffer(
    const uint8_t* src,
    size_t src_len,
    std::vector<uint8_t>& out,
    size_t max_output_bytes
) {
    out.clear();
#ifndef NLE_HAS_MINIZ
    (void)src;
    (void)src_len;
    (void)max_output_bytes;
    return false;
#else
    if (!src || src_len < 18 || src[0] != 0x1F || src[1] != 0x8B || src[2] != 8) {
        return false;
    }
    const uint8_t flags = src[3];
    size_t pos = 10;
    if ((flags & 0x04u) != 0) { // FEXTRA
        if (pos + 2 > src_len) return false;
        const uint16_t xlen = static_cast<uint16_t>(src[pos] | (src[pos + 1] << 8));
        pos += 2 + xlen;
    }
    if ((flags & 0x08u) != 0) { // FNAME
        while (pos < src_len && src[pos] != 0) ++pos;
        ++pos;
    }
    if ((flags & 0x10u) != 0) { // FCOMMENT
        while (pos < src_len && src[pos] != 0) ++pos;
        ++pos;
    }
    if ((flags & 0x02u) != 0) { // FHCRC
        pos += 2;
    }
    if (pos + 8 > src_len) {
        return false;
    }

    const uint8_t* deflate_ptr = src + pos;
    const size_t deflate_len = src_len - pos - 8;

    mz_stream stream{};
    stream.next_in = deflate_ptr;
    stream.avail_in = static_cast<unsigned int>(deflate_len);
    if (mz_inflateInit2(&stream, -MZ_DEFAULT_WINDOW_BITS) != MZ_OK) {
        return false;
    }

    uint8_t chunk[32768];
    int status = MZ_OK;
    while (status == MZ_OK) {
        stream.next_out = chunk;
        stream.avail_out = sizeof(chunk);
        status = mz_inflate(&stream, MZ_NO_FLUSH);
        const size_t produced = sizeof(chunk) - stream.avail_out;
        if (produced > 0) {
            if (out.size() + produced > max_output_bytes) {
                mz_inflateEnd(&stream);
                out.clear();
                return false;
            }
            out.insert(out.end(), chunk, chunk + produced);
        }
        if (status == MZ_STREAM_END) {
            break;
        }
        if (status != MZ_OK) {
            mz_inflateEnd(&stream);
            out.clear();
            return false;
        }
    }
    mz_inflateEnd(&stream);
    return status == MZ_STREAM_END;
#endif
}

bool inflate_zlib_buffer(
    const uint8_t* src,
    size_t src_len,
    std::vector<uint8_t>& out,
    size_t expected_len
) {
    out.clear();
#ifndef NLE_HAS_MINIZ
    (void)src;
    (void)src_len;
    (void)expected_len;
    return false;
#else
    if (!src || src_len == 0 || expected_len == 0 || expected_len > 128u * 1024u * 1024u) {
        return false;
    }
    out.resize(expected_len);
    mz_ulong dst_len = static_cast<mz_ulong>(expected_len);
    const int rc = mz_uncompress(out.data(), &dst_len, src, static_cast<mz_ulong>(src_len));
    if (rc != MZ_OK) {
        out.clear();
        return false;
    }
    out.resize(static_cast<size_t>(dst_len));
    return true;
#endif
}

bool deflate_zlib_buffer(const uint8_t* src, size_t src_len, std::vector<uint8_t>& out) {
    out.clear();
#ifndef NLE_HAS_MINIZ
    (void)src;
    (void)src_len;
    return false;
#else
    if (!src || src_len == 0) return false;
    mz_ulong bound = mz_compressBound(static_cast<mz_ulong>(src_len));
    out.resize(static_cast<size_t>(bound));
    const int rc = mz_compress(out.data(), &bound, src, static_cast<mz_ulong>(src_len));
    if (rc != MZ_OK) {
        out.clear();
        return false;
    }
    out.resize(static_cast<size_t>(bound));
    return true;
#endif
}

} // namespace nle::interop
