#pragma once

#include "nle_engine_c_api.h"

#include <cstdint>
#include <deque>
#include <filesystem>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

namespace nle::encoder {

/** Configuration for directory polling with size-stable enqueue. */
struct WatchFolderConfig {
    std::filesystem::path watch_dir;
    /** Consecutive same-size polls required before enqueue (default 2). */
    uint32_t stable_polls = 2;
    /** Ignore files smaller than this many bytes (default 1). */
    uint64_t min_bytes = 1;
    /** Skip dotfiles / hidden basenames (default true). */
    bool ignore_hidden = true;
};

/**
 * Polls a watch directory and enqueues regular files only after their size
 * has been unchanged for `stable_polls` consecutive polls (size-stable gate).
 *
 * Incomplete download / temp suffixes (.part, .tmp, .download, trailing ~)
 * are ignored. Disappeared paths are forgotten so a later re-drop can enqueue
 * again. Already-enqueued paths are not re-enqueued while they remain present.
 */
class WatchFolderPoller {
public:
    explicit WatchFolderPoller(WatchFolderConfig config);

    WatchFolderPoller(const WatchFolderPoller&) = delete;
    WatchFolderPoller& operator=(const WatchFolderPoller&) = delete;

    const WatchFolderConfig& config() const noexcept { return config_; }

    /** One poll tick. Returns how many paths were newly enqueued. */
    size_t poll();

    size_t pending_count() const noexcept;
    /** Returns false when the queue is empty. Does not dequeue. */
    bool peek_front(std::string& out_path) const;
    bool try_pop(std::string& out_path);
    void clear_pending();

    /** Drop tracking + pending entries for `path` so a future drop can enqueue. */
    void forget(const std::string& path);

    /** Snapshot of currently pending absolute paths (FIFO order). */
    std::vector<std::string> pending_paths() const;

private:
    struct TrackedFile {
        uint64_t size = 0;
        uint32_t stable_count = 0;
        bool enqueued = false;
    };

    static bool should_ignore_basename(std::string_view name, bool ignore_hidden);
    static bool is_incomplete_suffix(std::string_view name);

    WatchFolderConfig config_;
    std::unordered_map<std::string, TrackedFile> tracked_;
    std::deque<std::string> queue_;
};

} // namespace nle::encoder
