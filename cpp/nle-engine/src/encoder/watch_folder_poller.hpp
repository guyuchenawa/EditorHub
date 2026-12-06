#pragma once

#include "encoder/fanout_batch.hpp"

#include <condition_variable>
#include <cstdint>
#include <mutex>
#include <string>
#include <thread>
#include <unordered_map>
#include <vector>

namespace nle::encoder {

struct WatchRule {
    std::string id;
    std::string watch_dir;
    std::string output_dir;
    std::vector<FanOutOutputSpec> outputs;
    bool move_source_to_subdir = true;
    uint32_t stability_ticks = 2;
    uint32_t poll_interval_ms = 2000;
};

/**
 * Cooperative watch-folder poller. `poll_once` is deterministic (no sleep) so
 * tests can advance the 2-tick size-stability state machine explicitly.
 * The background thread is optional and stops via `std::stop_token`.
 */
class WatchFolderPoller {
public:
    explicit WatchFolderPoller(WatchRule rule);
    ~WatchFolderPoller();

    WatchFolderPoller(const WatchFolderPoller&) = delete;
    WatchFolderPoller& operator=(const WatchFolderPoller&) = delete;

    void start(EncoderQueue& queue);
    void stop() noexcept;

    size_t poll_once(EncoderQueue& queue) noexcept;
    size_t archive_completed_sources(EncoderQueue& queue) noexcept;

private:
    struct SourceTrack {
        uint64_t last_size = 0;
        uint32_t stable_count = 0;
        bool dispatched = false;
        bool archived = false;
        std::vector<uint64_t> job_ids;
    };

    void thread_main(std::stop_token stoken, EncoderQueue* queue);

    WatchRule rule_;
    std::mutex mutex_;
    std::condition_variable_any cv_;
    std::jthread thread_;
    std::unordered_map<std::string, SourceTrack> tracks_;
};

} // namespace nle::encoder
