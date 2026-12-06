#include "encoder/watch_folder.hpp"

#include <algorithm>
#include <cctype>
#include <system_error>
#include <utility>

namespace nle::encoder {

namespace {

std::string normalize_key(const std::filesystem::path& p) {
    std::error_code ec;
    const auto canonical = std::filesystem::weakly_canonical(p, ec);
    if (!ec) {
        return canonical.string();
    }
    return p.lexically_normal().string();
}

bool ascii_iequals_suffix(std::string_view name, std::string_view suffix) {
    if (name.size() < suffix.size()) {
        return false;
    }
    const auto tail = name.substr(name.size() - suffix.size());
    for (size_t i = 0; i < suffix.size(); ++i) {
        const unsigned char a = static_cast<unsigned char>(tail[i]);
        const unsigned char b = static_cast<unsigned char>(suffix[i]);
        if (std::tolower(a) != std::tolower(b)) {
            return false;
        }
    }
    return true;
}

} // namespace

WatchFolderPoller::WatchFolderPoller(WatchFolderConfig config)
    : config_(std::move(config)) {
    if (config_.stable_polls == 0) {
        config_.stable_polls = 2;
    }
    if (config_.min_bytes == 0) {
        config_.min_bytes = 1;
    }
}

bool WatchFolderPoller::is_incomplete_suffix(std::string_view name) {
    if (name.empty()) {
        return true;
    }
    if (!name.empty() && name.back() == '~') {
        return true;
    }
    return ascii_iequals_suffix(name, ".part")
        || ascii_iequals_suffix(name, ".tmp")
        || ascii_iequals_suffix(name, ".temp")
        || ascii_iequals_suffix(name, ".download")
        || ascii_iequals_suffix(name, ".crdownload")
        || ascii_iequals_suffix(name, ".partial");
}

bool WatchFolderPoller::should_ignore_basename(std::string_view name, bool ignore_hidden) {
    if (name.empty() || name == "." || name == "..") {
        return true;
    }
    if (ignore_hidden && name.front() == '.') {
        return true;
    }
    return is_incomplete_suffix(name);
}

size_t WatchFolderPoller::poll() {
    std::error_code ec;
    if (!std::filesystem::is_directory(config_.watch_dir, ec) || ec) {
        return 0;
    }

    std::unordered_map<std::string, bool> seen;
    size_t newly_enqueued = 0;

    for (const auto& entry : std::filesystem::directory_iterator(
             config_.watch_dir,
             std::filesystem::directory_options::skip_permission_denied,
             ec
         )) {
        if (ec) {
            break;
        }

        std::error_code entry_ec;
        if (!entry.is_regular_file(entry_ec) || entry_ec) {
            continue;
        }

        const auto basename = entry.path().filename().string();
        if (should_ignore_basename(basename, config_.ignore_hidden)) {
            continue;
        }

        const uint64_t size = static_cast<uint64_t>(entry.file_size(entry_ec));
        if (entry_ec) {
            continue;
        }

        const std::string key = normalize_key(entry.path());
        seen[key] = true;

        auto it = tracked_.find(key);
        if (it == tracked_.end()) {
            TrackedFile tf;
            tf.size = size;
            tf.stable_count = 1;
            tf.enqueued = false;
            it = tracked_.emplace(key, tf).first;
        } else if (it->second.size != size) {
            it->second.size = size;
            it->second.stable_count = 1;
            // Size changed after a prior enqueue: allow re-enqueue once stable again.
            it->second.enqueued = false;
        } else {
            if (it->second.stable_count < config_.stable_polls) {
                ++it->second.stable_count;
            }
        }

        if (!it->second.enqueued
            && it->second.stable_count >= config_.stable_polls
            && it->second.size >= config_.min_bytes) {
            queue_.push_back(key);
            it->second.enqueued = true;
            ++newly_enqueued;
        }
    }

    // Forget tracking for paths that disappeared from the watch directory.
    for (auto it = tracked_.begin(); it != tracked_.end();) {
        if (seen.find(it->first) == seen.end()) {
            it = tracked_.erase(it);
        } else {
            ++it;
        }
    }

    // Drop pending queue entries whose files vanished before pop.
    queue_.erase(
        std::remove_if(
            queue_.begin(),
            queue_.end(),
            [&](const std::string& path) { return seen.find(path) == seen.end(); }
        ),
        queue_.end()
    );

    return newly_enqueued;
}

size_t WatchFolderPoller::pending_count() const noexcept {
    return queue_.size();
}

bool WatchFolderPoller::peek_front(std::string& out_path) const {
    if (queue_.empty()) {
        return false;
    }
    out_path = queue_.front();
    return true;
}

bool WatchFolderPoller::try_pop(std::string& out_path) {
    if (queue_.empty()) {
        return false;
    }
    out_path = std::move(queue_.front());
    queue_.pop_front();
    return true;
}

void WatchFolderPoller::clear_pending() {
    queue_.clear();
}

void WatchFolderPoller::forget(const std::string& path) {
    const std::string key = normalize_key(std::filesystem::path(path));
    tracked_.erase(key);
    queue_.erase(std::remove(queue_.begin(), queue_.end(), key), queue_.end());
}

std::vector<std::string> WatchFolderPoller::pending_paths() const {
    return std::vector<std::string>(queue_.begin(), queue_.end());
}

} // namespace nle::encoder
