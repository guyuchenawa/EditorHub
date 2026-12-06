#include "encoder/fanout_batch.hpp"
#include "encoder/watch_folder_poller.hpp"
#include "nle_engine_c_api.h"

#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <string>
#include <thread>
#include <vector>

namespace {

int g_fails = 0;

void expect(bool cond, const char* expr, int line) {
    if (!cond) {
        std::fprintf(stderr, "FAIL %s:%d %s\n", "test_encoder_batch.cpp", line, expr);
        ++g_fails;
    }
}

#define EXPECT(cond) expect(static_cast<bool>(cond), #cond, __LINE__)

bool wait_completed(nle::encoder::EncoderQueue& queue, uint64_t id, int spins) {
    for (int i = 0; i < spins; ++i) {
        NleEncoderJobTelemetry tel{};
        if (queue.get_job_telemetry(id, tel) == NLE_OK &&
            (tel.state == NLE_ENC_JOB_COMPLETED || tel.state == NLE_ENC_JOB_FAILED || tel.state == NLE_ENC_JOB_CANCELLED)) {
            return tel.state == NLE_ENC_JOB_COMPLETED;
        }
        std::this_thread::sleep_for(std::chrono::milliseconds(20));
    }
    return false;
}

void write_pcm16_wav(const std::filesystem::path& path) {
    const uint32_t sample_rate = 48000;
    const uint16_t channels = 2;
    const uint16_t bits = 16;
    const uint32_t frames = 4800;
    const uint32_t data_bytes = frames * channels * (bits / 8);
    std::ofstream out(path, std::ios::binary | std::ios::trunc);
    auto write_u16 = [&](uint16_t v) {
        char b[2] = {static_cast<char>(v & 0xFF), static_cast<char>((v >> 8) & 0xFF)};
        out.write(b, 2);
    };
    auto write_u32 = [&](uint32_t v) {
        char b[4] = {
            static_cast<char>(v & 0xFF),
            static_cast<char>((v >> 8) & 0xFF),
            static_cast<char>((v >> 16) & 0xFF),
            static_cast<char>((v >> 24) & 0xFF),
        };
        out.write(b, 4);
    };
    out.write("RIFF", 4);
    write_u32(36 + data_bytes);
    out.write("WAVE", 4);
    out.write("fmt ", 4);
    write_u32(16);
    write_u16(1);
    write_u16(channels);
    write_u32(sample_rate);
    write_u32(sample_rate * channels * (bits / 8));
    write_u16(channels * (bits / 8));
    write_u16(bits);
    out.write("data", 4);
    write_u32(data_bytes);
    for (uint32_t i = 0; i < frames; ++i) {
        const double t = static_cast<double>(i) / static_cast<double>(sample_rate);
        const int16_t s = static_cast<int16_t>(std::sin(2.0 * 3.141592653589793 * 440.0 * t) * 4000.0);
        write_u16(static_cast<uint16_t>(s));
        write_u16(static_cast<uint16_t>(s));
    }
}

void test_probe_has_no_gpl_and_keeps_hw_priority() {
    NleEncoderCapabilities caps{};
    EXPECT(nle_encoder_probe_capabilities(nullptr) == NLE_ERR_INVALID_ARG);
    EXPECT(nle_encoder_probe_capabilities(&caps) == NLE_OK);
    const char* order[] = {"h264_nvenc", "h264_qsv", "h264_amf", "h264_mf", "libopenh264", "mpeg4"};
    int last = -1;
    for (const char* name : order) {
        int found = -1;
        for (uint32_t i = 0; i < caps.count; ++i) {
            if (std::strcmp(caps.codecs[i].codec_name, name) == 0) {
                found = static_cast<int>(i);
                break;
            }
            if (std::strstr(caps.codecs[i].codec_name, "libx264") != nullptr ||
                std::strstr(caps.codecs[i].codec_name, "libx265") != nullptr) {
                EXPECT(false);
            }
        }
        EXPECT(found >= 0);
        EXPECT(found > last);
        last = found;
    }
    for (const char* name : {"prores_ks", "libvpx-vp9", "aac", "flac", "pcm_s24le"}) {
        bool found = false;
        for (uint32_t i = 0; i < caps.count; ++i) {
            if (std::strcmp(caps.codecs[i].codec_name, name) == 0) {
                found = true;
                break;
            }
        }
        EXPECT(found);
    }
}

void test_pause_resume_cancel_and_retry_before_start() {
    namespace fs = std::filesystem;
    const auto root = fs::temp_directory_path() / "nle_cursor01_cancel";
    std::error_code ec;
    fs::remove_all(root, ec);
    fs::create_directories(root, ec);
    const std::string mp4 = (root / "cancel.mp4").string();

    constexpr uint32_t kW = 64;
    constexpr uint32_t kH = 64;
    constexpr uint32_t kFrames = 1;
    std::vector<uint8_t> frame(kW * kH * 4, 32);
    const uint8_t* ptr = frame.data();
    std::vector<float> pcm(4800 * 2, 0.0f);

    nle::encoder::EncoderQueue queue(2);
    nle::encoder::FanOutOutputSpec video;
    video.output_path = mp4;
    video.container_format = "mp4";
    video.video_codec = NLE_ENC_VIDEO_H264;
    video.audio_codec = NLE_ENC_AUDIO_AAC;
    video.width = kW;
    video.height = kH;
    video.fps_num = 30;
    video.fps_den = 1;

    const auto batch = nle::encoder::submit_fanout_frames(
        queue, {video}, &ptr, kFrames, kW, kH, pcm.data(), 4800);
    EXPECT(batch.status == NLE_OK);
    EXPECT(batch.job_ids.size() == 1);
    if (batch.job_ids.empty()) {
        return;
    }
    const uint64_t id = batch.job_ids[0];
    NleEncoderJobTelemetry tel{};
    EXPECT(queue.get_job_telemetry(id, tel) == NLE_OK);
    EXPECT(tel.state == NLE_ENC_JOB_QUEUED);

    EXPECT(queue.pause_job(id) == NLE_OK);
    EXPECT(queue.get_job_telemetry(id, tel) == NLE_OK);
    EXPECT(tel.state == NLE_ENC_JOB_PAUSED);

    EXPECT(queue.resume_job(id) == NLE_OK);
    EXPECT(queue.get_job_telemetry(id, tel) == NLE_OK);
    EXPECT(tel.state == NLE_ENC_JOB_QUEUED);

    EXPECT(queue.cancel_job(id) == NLE_OK);
    EXPECT(queue.get_job_telemetry(id, tel) == NLE_OK);
    EXPECT(tel.state == NLE_ENC_JOB_CANCELLED);
    EXPECT(!fs::exists(mp4));

    EXPECT(queue.retry_job(id) == NLE_OK);
    EXPECT(queue.get_job_telemetry(id, tel) == NLE_OK);
    EXPECT(tel.state == NLE_ENC_JOB_QUEUED);
    EXPECT(tel.progress_pct == 0.0f);

    EXPECT(queue.cancel_job(id) == NLE_OK);
    EXPECT(queue.cancel_job(0) == NLE_ERR_INVALID_ARG);
    EXPECT(queue.get_job_telemetry(id, tel) == NLE_OK);
    EXPECT(tel.state == NLE_ENC_JOB_CANCELLED);
}

void test_fanout_encode_and_duplicate_rejection() {
    namespace fs = std::filesystem;
    const auto root = fs::temp_directory_path() / "nle_cursor01_fanout";
    std::error_code ec;
    fs::remove_all(root, ec);
    fs::create_directories(root, ec);
    const std::string mp4 = (root / "out.mp4").string();
    const std::string wav = (root / "out.wav").string();

    constexpr uint32_t kW = 320;
    constexpr uint32_t kH = 180;
    constexpr uint32_t kFrames = 10;
    std::vector<std::vector<uint8_t>> frames(kFrames, std::vector<uint8_t>(kW * kH * 4, 255));
    std::vector<const uint8_t*> ptrs(kFrames, nullptr);
    for (uint32_t f = 0; f < kFrames; ++f) {
        for (uint32_t y = 0; y < kH; ++y) {
            for (uint32_t x = 0; x < kW; ++x) {
                uint8_t* px = frames[f].data() + (static_cast<size_t>(y) * kW + x) * 4;
                px[0] = static_cast<uint8_t>(x & 0xFF);
                px[1] = static_cast<uint8_t>((f * 20) & 0xFF);
                px[2] = 180;
                px[3] = 255;
            }
        }
        ptrs[f] = frames[f].data();
    }
    std::vector<float> pcm(16000 * 2, 0.0f);
    for (size_t i = 0; i < 16000; ++i) {
        const float s = 0.2f * static_cast<float>(std::sin(2.0 * 3.141592653589793 * 440.0 * static_cast<double>(i) / 48000.0));
        pcm[i * 2] = s;
        pcm[i * 2 + 1] = s;
    }

    nle::encoder::EncoderQueue queue(2);
    EXPECT(queue.start() == NLE_OK);

    nle::encoder::FanOutOutputSpec dup_a;
    dup_a.output_path = mp4;
    dup_a.container_format = "mp4";
    dup_a.width = kW;
    dup_a.height = kH;
    nle::encoder::FanOutOutputSpec dup_b = dup_a;
    size_t before = 0;
    NleEncoderJobTelemetry snap[8]{};
    EXPECT(queue.snapshot(snap, 8, before) == NLE_OK);
    const auto rejected = nle::encoder::submit_fanout_frames(queue, {dup_a, dup_b}, ptrs.data(), kFrames, kW, kH, pcm.data(), 16000);
    EXPECT(rejected.status == NLE_ERR_INVALID_ARG);
    EXPECT(rejected.job_ids.empty());
    size_t after = 99;
    EXPECT(queue.snapshot(snap, 8, after) == NLE_OK);
    EXPECT(after == before);

    nle::encoder::FanOutOutputSpec video;
    video.output_path = mp4;
    video.container_format = "mp4";
    video.video_codec = NLE_ENC_VIDEO_H264;
    video.audio_codec = NLE_ENC_AUDIO_AAC;
    video.width = kW;
    video.height = kH;
    video.fps_num = 30;
    video.fps_den = 1;
    video.video_bitrate_kbps = 2000;
    video.audio_bitrate_kbps = 128;

    nle::encoder::FanOutOutputSpec audio;
    audio.output_path = wav;
    audio.container_format = "wav";
    audio.video_codec = NLE_ENC_VIDEO_NONE;
    audio.audio_codec = NLE_ENC_AUDIO_PCM_S24LE;
    audio.width = 0;
    audio.height = 0;
    audio.audio_sample_rate = 48000;
    audio.audio_channels = 2;

    const auto batch = nle::encoder::submit_fanout_frames(
        queue, {video, audio}, ptrs.data(), kFrames, kW, kH, pcm.data(), 16000);
    EXPECT(batch.status == NLE_OK);
    EXPECT(batch.job_ids.size() == 2);
    if (batch.job_ids.size() == 2) {
        EXPECT(wait_completed(queue, batch.job_ids[0], 500));
        EXPECT(wait_completed(queue, batch.job_ids[1], 500));
    }
    EXPECT(fs::is_regular_file(mp4));
    EXPECT(fs::is_regular_file(wav));

    if (nle_engine_has_ffmpeg() != 0 && fs::is_regular_file(mp4)) {
        NleEngineHandle* engine = nullptr;
        NleEngineConfig cfg{};
        cfg.frame_cache_max_bytes = 8 * 1024 * 1024;
        cfg.decode_threads = 1;
        cfg.prefer_hw_decode = 0;
        EXPECT(nle_engine_create(&cfg, &engine) == NLE_OK);
        NleMediaInfo info{};
        const NleStatus probed = nle_media_probe(engine, mp4.c_str(), &info);
        EXPECT(probed == NLE_OK);
        if (probed == NLE_OK) {
            EXPECT(info.width == kW);
            EXPECT(info.height == kH);
            EXPECT(info.duration_ticks > 0);
        }
        nle_engine_destroy(engine);
    }
}

void test_watch_folder_two_tick_and_archive() {
    namespace fs = std::filesystem;
    const auto root = fs::temp_directory_path() / "nle_cursor01_watch";
    std::error_code ec;
    fs::remove_all(root, ec);
    fs::create_directories(root, ec);
    const auto src = root / "take.wav";
    const auto out_dir = root / "encoded";
    fs::create_directories(out_dir, ec);
    write_pcm16_wav(src);

    nle::encoder::WatchRule rule;
    rule.id = "inbox";
    rule.watch_dir = root.string();
    rule.output_dir = out_dir.string();
    rule.stability_ticks = 2;
    nle::encoder::FanOutOutputSpec out;
    out.output_path = (out_dir / "take_master.wav").string();
    out.container_format = "wav";
    out.video_codec = NLE_ENC_VIDEO_NONE;
    out.audio_codec = NLE_ENC_AUDIO_PCM_S24LE;
    out.width = 0;
    out.height = 0;
    out.audio_sample_rate = 48000;
    out.audio_channels = 2;
    rule.outputs.push_back(out);

    nle::encoder::EncoderQueue queue(1);
    EXPECT(queue.start() == NLE_OK);
    nle::encoder::WatchFolderPoller poller(std::move(rule));
    EXPECT(poller.poll_once(queue) == 0);
    EXPECT(fs::exists(src));
    const size_t queued = poller.poll_once(queue);
    EXPECT(queued == 1);

    bool finished = false;
    uint64_t job_id = 0;
    for (int i = 0; i < 400 && !finished; ++i) {
        NleEncoderJobTelemetry items[4]{};
        size_t count = 0;
        EXPECT(queue.snapshot(items, 4, count) == NLE_OK);
        if (count > 0) {
            job_id = items[0].job_id;
            finished = items[0].state == NLE_ENC_JOB_COMPLETED || items[0].state == NLE_ENC_JOB_FAILED;
        }
        if (!finished) {
            std::this_thread::sleep_for(std::chrono::milliseconds(20));
        }
    }
    EXPECT(finished);
    if (job_id != 0) {
        NleEncoderJobTelemetry tel{};
        EXPECT(queue.get_job_telemetry(job_id, tel) == NLE_OK);
        EXPECT(tel.state == NLE_ENC_JOB_COMPLETED);
    }
    EXPECT(poller.archive_completed_sources(queue) == 1);
    EXPECT(fs::is_regular_file(root / "Source" / "take.wav"));
    EXPECT(!fs::exists(src));
}

} // namespace

int main() {
    test_probe_has_no_gpl_and_keeps_hw_priority();
    test_pause_resume_cancel_and_retry_before_start();
    test_fanout_encode_and_duplicate_rejection();
    test_watch_folder_two_tick_and_archive();
    if (g_fails != 0) {
        std::fprintf(stderr, "%d encoder batch assertion(s) failed\n", g_fails);
        return 1;
    }
    std::printf("nle_encoder_batch_tests passed\n");
    return 0;
}
