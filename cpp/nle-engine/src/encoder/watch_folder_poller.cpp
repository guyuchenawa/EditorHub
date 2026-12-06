#include "encoder/watch_folder_poller.hpp"

#include <algorithm>
#include <chrono>
#include <filesystem>
#include <system_error>

namespace nle::encoder {

namespace {

bool is_media_extension(const std::filesystem::path& path) {
    std::string ext = path.extension().string();
    for (char& c : ext) {
        if (c >= 'A' && c <= 'Z') {
            c = static_cast<char>(c - 'A' + 'a');
        }
    }
    static constexpr const char* kExts[] = {
        ".mp4", ".mov", ".mkv", ".webm", ".avi", ".m4v",
        ".wav", ".mp3", ".flac", ".aac", ".m4a", ".ogg",
        ".png", ".jpg", ".jpeg", ".bmp",
    };
    for (const char* allowed : kExts) {
        if (ext == allowed) {
            return true;
        }
    }
    return false;
}

std::string container_extension(const FanOutOutputSpec& spec) {
    std::string ext = spec.container_format;
    for (char& c : ext) {
        if (c >= 'A' && c <= 'Z') {
            c = static_cast<char>(c - 'A' + 'a');
        }
    }
    if (ext == "png_seq") {
        return "png";
    }
    if (ext.empty()) {
        if (spec.video_codec == NLE_ENC_VIDEO_NONE && spec.audio_codec == NLE_ENC_AUDIO_PCM_S24LE) {
            return "wav";
        }
        return "mp4";
    }
    return ext;
}

std::string resolve_output_path(
    const WatchRule& rule,
    const std::filesystem::path& source,
    const FanOutOutputSpec& spec,
    size_t index,
    size_t count
) {
    std::filesystem::path base = rule.output_dir.empty()
        ? std::filesystem::path(rule.watch_dir) / "Output"
        : std::filesystem::path(rule.output_dir);
    if (!spec.output_path.empty()) {
        std::filesystem::path given(spec.output_path);
        if (given.is_absolute()) {
            return given.string();
        }
        return (base / given).string();
    }
    std::string name = source.stem().string();
    if (count > 1) {
        name += "_" + std::to_string(index + 1);
    }
    return (base / (name + "." + container_extension(spec))).string();
}

bool move_file(const std::filesystem::path& from, const std::filesystem::path& to) {
    std::error_code ec;
    std::filesystem::create_directories(to.parent_path(), ec);
    std::filesystem::rename(from, to, ec);
    if (!ec) {
        return true;
    }
    ec.clear();
    std::filesystem::copy_file(from, to, std::filesystem::copy_options::overwrite_existing, ec);
    if (ec) {
        return false;
    }
    std::filesystem::remove(from, ec);
    return !ec;
}

} // namespace

WatchFolderPoller::WatchFolderPoller(WatchRule rule)
    : rule_(std::move(rule)) {
    if (rule_.stability_ticks < 2) {
        rule_.stability_ticks = 2;
    }
    if (rule_.poll_interval_ms == 0) {
        rule_.poll_interval_ms = 2000;
    }
}

WatchFolderPoller::~WatchFolderPoller() {
    stop();
}

void WatchFolderPoller::start(EncoderQueue& queue) {
    stop();
    thread_ = std::jthread([this, &queue](std::stop_token st) { thread_main(st, &queue); });
}

void WatchFolderPoller::stop() noexcept {
    if (thread_.joinable()) {
        thread_.request_stop();
        cv_.notify_all();
        thread_.join();
    }
}

void WatchFolderPoller::thread_main(std::stop_token stoken, EncoderQueue* queue) {
    while (!stoken.stop_requested() && queue) {
        (void)poll_once(*queue);
        (void)archive_completed_sources(*queue);
        std::unique_lock<std::mutex> lock(mutex_);
        cv_.wait_for(lock, stoken, std::chrono::milliseconds(rule_.poll_interval_ms), [&] {
            return stoken.stop_requested();
        });
    }
}

size_t WatchFolderPoller::poll_once(EncoderQueue& queue) noexcept {
    try {
        std::lock_guard<std::mutex> lock(mutex_);
        namespace fs = std::filesystem;
        const fs::path root(rule_.watch_dir);
        std::error_code ec;
        if (!fs::is_directory(root, ec)) {
            return 0;
        }

        size_t dispatched_now = 0;
        for (const auto& entry : fs::directory_iterator(root, ec)) {
            if (ec) {
                break;
            }
            if (!entry.is_regular_file(ec)) {
                continue;
            }
            const fs::path path = entry.path();
            if (!is_media_extension(path)) {
                continue;
            }
            const uint64_t size = entry.file_size(ec);
            if (ec || size == 0) {
                continue;
            }
            const std::string key = path.generic_string();
            SourceTrack& track = tracks_[key];
            if (track.dispatched) {
                continue;
            }
            if (track.last_size == size && track.stable_count > 0) {
                ++track.stable_count;
            } else {
                track.last_size = size;
                track.stable_count = 1;
            }
            if (track.stable_count < rule_.stability_ticks) {
                continue;
            }

            std::vector<FanOutOutputSpec> outputs = rule_.outputs;
            if (outputs.empty()) {
                FanOutOutputSpec fallback;
                fallback.video_codec = NLE_ENC_VIDEO_NONE;
                fallback.audio_codec = NLE_ENC_AUDIO_PCM_S24LE;
                fallback.container_format = "wav";
                fallback.width = 0;
                fallback.height = 0;
                outputs.push_back(std::move(fallback));
            }
            for (size_t i = 0; i < outputs.size(); ++i) {
                outputs[i].output_path = resolve_output_path(rule_, path, outputs[i], i, outputs.size());
            }
            const FanOutBatchResult batch = submit_fanout_file(queue, path.string(), outputs);
            if (batch.status != NLE_OK || batch.job_ids.empty()) {
                track.stable_count = 0;
                continue;
            }
            track.job_ids = batch.job_ids;
            track.dispatched = true;
            ++dispatched_now;
        }
        return dispatched_now;
    } catch (...) {
        return 0;
    }
}

size_t WatchFolderPoller::archive_completed_sources(EncoderQueue& queue) noexcept {
    if (!rule_.move_source_to_subdir) {
        return 0;
    }
    try {
        std::lock_guard<std::mutex> lock(mutex_);
        namespace fs = std::filesystem;
        size_t moved = 0;
        for (auto& [key, track] : tracks_) {
            if (!track.dispatched || track.archived || track.job_ids.empty()) {
                continue;
            }
            bool all_done = true;
            for (uint64_t id : track.job_ids) {
                NleEncoderJobTelemetry tel{};
                if (queue.get_job_telemetry(id, tel) != NLE_OK || tel.state != NLE_ENC_JOB_COMPLETED) {
                    all_done = false;
                    break;
                }
            }
            if (!all_done) {
                continue;
            }
            const fs::path source(key);
            const fs::path dest = fs::path(rule_.watch_dir) / "Source" / source.filename();
            if (move_file(source, dest)) {
                track.archived = true;
                ++moved;
            }
        }
        return moved;
    } catch (...) {
        return 0;
    }
}

} // namespace nle::encoder
