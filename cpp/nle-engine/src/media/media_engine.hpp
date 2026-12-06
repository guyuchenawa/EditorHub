#pragma once

#include "nle_engine_c_api.h"

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <list>
#include <memory>
#include <mutex>
#include <string>
#include <unordered_map>
#include <vector>

namespace nle::media {

constexpr int64_t kTicksPerSecond = 600'000;

struct FrameData {
    uint32_t width = 0;
    uint32_t height = 0;
    uint32_t stride_bytes = 0;
    int64_t pts_ticks = 0;
    std::vector<uint8_t> rgba;
};

class MediaEngine {
public:
    explicit MediaEngine(const NleEngineConfig& config);
    ~MediaEngine() = default;

    MediaEngine(const MediaEngine&) = delete;
    MediaEngine& operator=(const MediaEngine&) = delete;

    NleStatus probe(const std::string& path, NleMediaInfo& out_info);
    NleStatus decode_frame_rgba8(
        const std::string& path,
        int64_t pts_ticks,
        std::shared_ptr<const FrameData>& out_frame
    );
    NleStatus extract_frame_ppm(
        const std::string& media_path,
        int64_t pts_ticks,
        const std::string& output_ppm_path
    );
    NleStatus generate_proxy(
        const std::string& source_path,
        const std::string& output_dir,
        const NleProxyConfig& config,
        std::string& out_proxy_uri
    );
    /**
     * Muxes RGBA8 frames + interleaved PCM. Optional cooperative cancel flag is
     * checked between video frames / audio chunks; optional progress callback is
     * invoked after each processed video frame (done, total).
     */
    NleStatus export_video_audio(
        const std::string& output_path,
        const NleMediaExportConfig& config,
        const uint8_t* const* video_frames_rgba8,
        size_t video_frame_count,
        const float* interleaved_audio_pcm,
        size_t audio_frame_count,
        std::atomic<bool>* cancel_flag = nullptr,
        const std::function<void(uint32_t frames_done, uint32_t frames_total)>& on_progress = {}
    );

    uint64_t cache_hits() const noexcept;
    size_t cache_entries() const;
    void clear_cache();

private:
    struct CacheKey {
        std::string path;
        int64_t quantized_pts = 0;

        bool operator==(const CacheKey& other) const noexcept {
            return quantized_pts == other.quantized_pts && path == other.path;
        }
    };

    struct CacheKeyHash {
        size_t operator()(const CacheKey& k) const noexcept {
            const size_t h1 = std::hash<std::string>{}(k.path);
            const size_t h2 = std::hash<int64_t>{}(k.quantized_pts);
            return h1 ^ (h2 + 0x9e3779b97f4a7c15ULL + (h1 << 6) + (h1 >> 2));
        }
    };

    struct CacheEntry {
        CacheKey key;
        std::shared_ptr<const FrameData> frame;
        size_t bytes = 0;
    };

    static bool is_synthetic_uri(const std::string& path) noexcept;
    static NleStatus parse_synthetic_spec(const std::string& path, NleMediaInfo& out_info);
    static std::shared_ptr<const FrameData> render_synthetic_frame(
        const NleMediaInfo& info,
        int64_t pts_ticks
    );

    NleStatus decode_via_ffmpeg(
        const std::string& path,
        int64_t pts_ticks,
        std::shared_ptr<const FrameData>& out_frame
    );

    std::shared_ptr<const FrameData> lookup_cache(const CacheKey& key);
    void insert_cache(const CacheKey& key, std::shared_ptr<const FrameData> frame);

    size_t max_cache_bytes_ = 256ULL * 1024ULL * 1024ULL;
    uint32_t decode_threads_ = 2;
    bool prefer_hw_decode_ = true;

    mutable std::mutex cache_mutex_;
    std::list<CacheEntry> lru_list_;
    std::unordered_map<CacheKey, std::list<CacheEntry>::iterator, CacheKeyHash> lru_map_;
    size_t current_cache_bytes_ = 0;
    std::atomic<uint64_t> cache_hits_{0};
};

} // namespace nle::media
