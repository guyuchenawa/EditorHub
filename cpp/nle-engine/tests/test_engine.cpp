#include "nle_engine_c_api.h"
#include "raster/raster_engine.hpp"
#include "raster/tile_store.hpp"

#include <atomic>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <string>
#include <vector>

namespace {

int g_failures = 0;

void check(bool cond, const char* expr, int line) {
    if (!cond) {
        std::cerr << "[FAIL] Line " << line << ": " << expr << '\n';
        ++g_failures;
    }
}

#define NLE_EXPECT(expr) check((expr), #expr, __LINE__)

void test_engine_lifecycle_and_null_guards() {
    uint32_t maj = 99, min = 99, pat = 99;
    nle_engine_version(&maj, &min, &pat);
    NLE_EXPECT(maj == 1 && min == 0 && pat == 1);

    NLE_EXPECT(nle_engine_create(nullptr, nullptr) == NLE_ERR_INVALID_ARG);
    NLE_EXPECT(nle_media_probe(nullptr, "synthetic://bars", nullptr) == NLE_ERR_INVALID_ARG);

    NleEngineConfig cfg{};
    cfg.frame_cache_max_bytes = 256 * 1024;
    cfg.decode_threads = 2;
    cfg.prefer_hw_decode = 1;

    NleEngineHandle* engine = nullptr;
    NLE_EXPECT(nle_engine_create(&cfg, &engine) == NLE_OK);
    NLE_EXPECT(engine != nullptr);

    nle_engine_destroy(engine);
    nle_engine_destroy(nullptr);
}

void test_media_synthetic_decode_lru_cache_and_ppm_export() {
    // Allow at most 2 frames of 64x36x4 (= 9216 bytes each -> budget 20,000 bytes)
    NleEngineConfig cfg{};
    cfg.frame_cache_max_bytes = 20000;
    cfg.decode_threads = 1;
    cfg.prefer_hw_decode = 0;

    NleEngineHandle* engine = nullptr;
    NLE_EXPECT(nle_engine_create(&cfg, &engine) == NLE_OK);

    const char* uri = "synthetic://bars?w=64&h=36&fps=30&dur=4";
    NleMediaInfo info{};
    NLE_EXPECT(nle_media_probe(engine, uri, &info) == NLE_OK);
    NLE_EXPECT(info.width == 64);
    NLE_EXPECT(info.height == 36);
    NLE_EXPECT(info.fps_num == 30 && info.fps_den == 1);
    NLE_EXPECT(info.duration_ticks == 4 * 600000);

    NleFrameBuffer* f0 = nullptr;
    NLE_EXPECT(nle_media_decode_frame_rgba8(engine, uri, 0, &f0) == NLE_OK);
    NLE_EXPECT(f0 != nullptr);
    NleFrameInfo fi{};
    NLE_EXPECT(nle_frame_buffer_info(f0, &fi) == NLE_OK);
    NLE_EXPECT(fi.width == 64 && fi.height == 36 && fi.byte_len == 64u * 36u * 4u);
    const uint8_t* px = nle_frame_buffer_data(f0);
    NLE_EXPECT(px != nullptr && px[0] == 235 && px[3] == 255); // White bar alpha=255
    nle_frame_buffer_release(f0);

    // Repeat same PTS -> LRU cache hit
    NleFrameBuffer* f0_cached = nullptr;
    NLE_EXPECT(nle_media_decode_frame_rgba8(engine, uri, 0, &f0_cached) == NLE_OK);
    NLE_EXPECT(nle_media_cache_hits(engine) == 1);
    NLE_EXPECT(nle_media_cache_entries(engine) == 1);
    nle_frame_buffer_release(f0_cached);

    // Insert 2 more distinct frames -> 3rd frame forces eviction down to 2 entries
    NleFrameBuffer* f1 = nullptr;
    NleFrameBuffer* f2 = nullptr;
    NLE_EXPECT(nle_media_decode_frame_rgba8(engine, uri, 20000, &f1) == NLE_OK);
    NLE_EXPECT(nle_media_decode_frame_rgba8(engine, uri, 40000, &f2) == NLE_OK);
    NLE_EXPECT(nle_media_cache_entries(engine) == 2);
    nle_frame_buffer_release(f1);
    nle_frame_buffer_release(f2);

    // Extract PPM frame to temp path
    const auto ppm_path = std::filesystem::temp_directory_path() / "nle_test_frame.ppm";
    NLE_EXPECT(nle_media_extract_frame_ppm(engine, uri, 20000, ppm_path.string().c_str()) == NLE_OK);
    {
        std::ifstream in(ppm_path, std::ios::binary);
        std::string magic;
        uint32_t w = 0, h = 0, maxv = 0;
        in >> magic >> w >> h >> maxv;
        NLE_EXPECT(magic == "P6" && w == 64 && h == 36 && maxv == 255);
    }
    std::error_code ec;
    std::filesystem::remove(ppm_path, ec);

    nle_media_cache_clear(engine);
    NLE_EXPECT(nle_media_cache_entries(engine) == 0);
    nle_engine_destroy(engine);
}

void test_audio_lock_free_ring_clock_dsp_and_peaks() {
    NleAudioEngineHandle* audio = nullptr;
    NLE_EXPECT(nle_audio_create(48000, 2, 128, &audio) == NLE_OK);
    NLE_EXPECT(audio != nullptr);

    // Push 100 stereo frames of 0.5f
    std::vector<float> input(100 * 2, 0.5f);
    size_t written = 0;
    NLE_EXPECT(nle_audio_push_pcm(audio, input.data(), 100, &written) == NLE_OK);
    NLE_EXPECT(written == 100);

    // Apply +12 dB gain (~3.98x -> 1.99f) with limiter ceiling 0.8f
    NleDspParams dsp{};
    dsp.gain_db = 12.0f;
    dsp.limiter_ceiling = 0.8f;
    dsp.muted = 0;
    NLE_EXPECT(nle_audio_set_dsp(audio, &dsp) == NLE_OK);

    // Render 120 frames (100 valid + 20 underrun silence)
    std::vector<float> output(120 * 2, -99.0f);
    NLE_EXPECT(nle_audio_render_mix(audio, output.data(), 120) == NLE_OK);

    // Check limiter clamped active samples strictly <= 0.8f and > 0.7f
    NLE_EXPECT(output[0] <= 0.8f && output[0] > 0.7f);
    // Check underrun tail is zeroed
    NLE_EXPECT(output[119 * 2] == 0.0f && output[119 * 2 + 1] == 0.0f);

    // Check Master Audio Clock advanced by 120 frames
    NLE_EXPECT(nle_audio_clock_samples(audio) == 120);
    NLE_EXPECT(std::fabs(nle_audio_clock_seconds(audio) - (120.0 / 48000.0)) < 1e-9);

    // Test wrap-around by pushing another 100 frames
    NLE_EXPECT(nle_audio_push_pcm(audio, input.data(), 100, &written) == NLE_OK);
    NLE_EXPECT(written == 100);

    // Mute test
    dsp.muted = 1;
    NLE_EXPECT(nle_audio_set_dsp(audio, &dsp) == NLE_OK);
    NLE_EXPECT(nle_audio_render_mix(audio, output.data(), 100) == NLE_OK);
    NLE_EXPECT(output[0] == 0.0f);
    NLE_EXPECT(nle_audio_clock_samples(audio) == 220);

    // Reset clock
    nle_audio_clock_reset(audio, 48000);
    NLE_EXPECT(std::fabs(nle_audio_clock_seconds(audio) - 1.0) < 1e-9);

    // Peak computation test
    const float pcm[8] = {-0.5f, 0.5f, -1.0f, 1.0f, 0.25f, -0.25f, 0.25f, -0.25f};
    NlePeakBin bins[2]{};
    size_t bin_count = 0;
    NLE_EXPECT(nle_audio_compute_peaks(pcm, 4, 2, 2, bins, 2, &bin_count) == NLE_OK);
    NLE_EXPECT(bin_count == 2);
    NLE_EXPECT(std::fabs(bins[0].min_sample - (-1.0f)) < 1e-6f);
    NLE_EXPECT(std::fabs(bins[0].max_sample - 1.0f) < 1e-6f);
    NLE_EXPECT(std::fabs(bins[1].rms - 0.25f) < 1e-5f);

    nle_audio_destroy(audio);
}

void test_lut_3d_cube_and_color_processing() {
    // 2x2x2 channel-swap LUT: maps (R, G, B) -> (B, G, R)
    const std::string swap_cube =
        "# Test swap LUT\n"
        "TITLE \"SwapRB\"\n"
        "LUT_3D_SIZE 2\n"
        "DOMAIN_MIN 0.0 0.0 0.0\n"
        "DOMAIN_MAX 1.0 1.0 1.0\n"
        "0.0 0.0 0.0\n" // r=0 g=0 b=0 -> (0,0,0)
        "0.0 0.0 1.0\n" // r=1 g=0 b=0 -> (0,0,1)
        "0.0 1.0 0.0\n" // r=0 g=1 b=0 -> (0,1,0)
        "0.0 1.0 1.0\n" // r=1 g=1 b=0 -> (0,1,1)
        "1.0 0.0 0.0\n" // r=0 g=0 b=1 -> (1,0,0)
        "1.0 0.0 1.0\n" // r=1 g=0 b=1 -> (1,0,1)
        "1.0 1.0 0.0\n" // r=0 g=1 b=1 -> (1,1,0)
        "1.0 1.0 1.0\n"; // r=1 g=1 b=1 -> (1,1,1)

    NleLutHandle* lut = nullptr;
    NLE_EXPECT(nle_lut_load_cube_memory(swap_cube.data(), swap_cube.size(), &lut) == NLE_OK);
    NLE_EXPECT(lut != nullptr && nle_lut_grid_size(lut) == 2);

    uint8_t pixel[4] = {200, 100, 50, 255};
    NLE_EXPECT(nle_lut_apply_rgba8_inplace(lut, pixel, 1, 1, 1.0f) == NLE_OK);
    NLE_EXPECT(std::abs(int(pixel[0]) - 50) <= 1);
    NLE_EXPECT(std::abs(int(pixel[1]) - 100) <= 1);
    NLE_EXPECT(std::abs(int(pixel[2]) - 200) <= 1);
    NLE_EXPECT(pixel[3] == 255);

    // Malformed LUT must fail cleanly
    const std::string bad_cube = "LUT_3D_SIZE 2\n0.0 0.0 0.0\n";
    NleLutHandle* bad_lut = nullptr;
    NLE_EXPECT(nle_lut_load_cube_memory(bad_cube.data(), bad_cube.size(), &bad_lut) == NLE_ERR_PARSE);
    NLE_EXPECT(bad_lut == nullptr);

    nle_lut_destroy(lut);

    // BT.709 NV12 -> RGBA8: Y=16, U=128, V=128 => pure black; Y=235, U=128, V=128 => pure white
    const uint8_t y_plane[4] = {16, 235, 16, 235};
    const uint8_t uv_plane[2] = {128, 128};
    uint8_t rgba[16]{};
    NLE_EXPECT(nle_proc_nv12_to_rgba8(y_plane, 2, uv_plane, 2, 2, 2, rgba, 8) == NLE_OK);
    NLE_EXPECT(rgba[0] == 0 && rgba[1] == 0 && rgba[2] == 0 && rgba[3] == 255);
    NLE_EXPECT(rgba[4] == 255 && rgba[5] == 255 && rgba[6] == 255 && rgba[7] == 255);

    // Polygon mask rasterization: centered square [0.25, 0.75] on 16x16 grid
    const NleVec2 quad[4] = {
        {0.25f, 0.25f}, {0.75f, 0.25f}, {0.75f, 0.75f}, {0.25f, 0.75f}
    };
    uint8_t mask[16 * 16]{};
    NLE_EXPECT(nle_proc_rasterize_polygon_mask(quad, 4, 16, 16, mask) == NLE_OK);
    NLE_EXPECT(mask[0] == 0);                  // Corner outside
    NLE_EXPECT(mask[8 * 16 + 8] == 255);       // Center inside
    NLE_EXPECT(mask[15 * 16 + 15] == 0);       // Opposite corner outside
}

void test_miniaudio_device_lifecycle() {
    // Null safety checks
    NLE_EXPECT(nle_audio_device_is_running(nullptr) == 0);
    nle_audio_device_stop(nullptr);
    NLE_EXPECT(nle_audio_device_start(nullptr) == NLE_ERR_INVALID_ARG);

    NleAudioEngineHandle* audio = nullptr;
    NLE_EXPECT(nle_audio_create(48000, 2, 1024, &audio) == NLE_OK);
    NLE_EXPECT(audio != nullptr);

    // nle_audio_create MUST NOT auto-open hardware devices
    NLE_EXPECT(nle_audio_device_is_running(audio) == 0);

    const uint32_t has_ma = nle_audio_has_miniaudio();
    const NleStatus start_st = nle_audio_device_start(audio);
    if (has_ma == 0) {
        NLE_EXPECT(start_st == NLE_ERR_UNSUPPORTED);
        NLE_EXPECT(nle_audio_device_is_running(audio) == 0);
    } else {
        // Headless CI hosts may have no audio device -> NLE_ERR_IO is acceptable
        NLE_EXPECT(start_st == NLE_OK || start_st == NLE_ERR_IO);
        if (start_st == NLE_OK) {
            NLE_EXPECT(nle_audio_device_is_running(audio) == 1);
            // Idempotent start
            NLE_EXPECT(nle_audio_device_start(audio) == NLE_OK);
            // SPSC single-consumer guard: external render_mix rejected while device is active
            float dummy[16]{};
            NLE_EXPECT(nle_audio_render_mix(audio, dummy, 8) == NLE_ERR_INTERNAL);
            nle_audio_device_stop(audio);
            NLE_EXPECT(nle_audio_device_is_running(audio) == 0);
            NLE_EXPECT(nle_audio_render_mix(audio, dummy, 8) == NLE_OK);
        }
    }

    nle_audio_destroy(audio);
}

std::filesystem::path find_ffmpeg_cli() {
    std::error_code ec;
#ifdef NLE_FFMPEG_BIN_DIR
    {
#ifdef _WIN32
        auto exe = std::filesystem::path(NLE_FFMPEG_BIN_DIR) / "ffmpeg.exe";
#else
        auto exe = std::filesystem::path(NLE_FFMPEG_BIN_DIR) / "ffmpeg";
#endif
        if (std::filesystem::exists(exe, ec)) {
            return exe;
        }
    }
#endif
    if (const char* env_dir = std::getenv("FFMPEG_DIR")) {
        std::filesystem::path p(env_dir);
#ifdef _WIN32
        auto exe = p / "bin" / "ffmpeg.exe";
#else
        auto exe = p / "bin" / "ffmpeg";
#endif
        if (std::filesystem::exists(exe, ec)) {
            return exe;
        }
    }
    const auto cwd = std::filesystem::current_path(ec);
    const std::filesystem::path candidates[] = {
        cwd / ".ffmpeg" / "bin" / "ffmpeg.exe",
        cwd / ".." / ".." / ".ffmpeg" / "bin" / "ffmpeg.exe",
        cwd / ".." / ".." / ".." / ".ffmpeg" / "bin" / "ffmpeg.exe",
    };
    for (const auto& c : candidates) {
        if (std::filesystem::exists(c, ec)) {
            return c;
        }
    }
    return {};
}

void test_ffmpeg_real_media_probe_and_decode() {
    if (nle_engine_has_ffmpeg() == 0) {
        return;
    }

    const auto ffmpeg_exe = find_ffmpeg_cli();
    if (ffmpeg_exe.empty()) {
        std::cout << "[INFO] Skipping real FFmpeg file test (ffmpeg CLI not found).\n";
        return;
    }

    const auto temp_dir = std::filesystem::temp_directory_path();
    const auto video_path = temp_dir / "nle_engine_test_clip.mp4";
    std::error_code ec;
    std::filesystem::remove(video_path, ec);

    // Generate a 1-second 64x36 testsrc clip via ffmpeg CLI (mpeg4 is universally available in LGPL builds)
    const std::string inner_cmd = "\"" + ffmpeg_exe.string() +
                                  "\" -y -v error -f lavfi -i testsrc=duration=1:size=64x36:rate=30 -c:v mpeg4 -pix_fmt yuv420p \"" +
                                  video_path.string() + "\"";
#ifdef _WIN32
    // Wrap in outer quotes for cmd.exe /c when both executable and path are quoted
    const std::string cmd = "\"" + inner_cmd + "\"";
#else
    const std::string& cmd = inner_cmd;
#endif
    const int rc = std::system(cmd.c_str());
    if (rc != 0 || !std::filesystem::exists(video_path, ec)) {
        std::cout << "[INFO] Skipping real FFmpeg file test (ffmpeg clip generation failed with rc=" << rc << ").\n";
        std::filesystem::remove(video_path, ec);
        return;
    }

    NleEngineConfig cfg{};
    cfg.frame_cache_max_bytes = 4 * 1024 * 1024;
    cfg.decode_threads = 2;
    cfg.prefer_hw_decode = 1; // Also exercises D3D11VA->SW fallback on small/mpeg4 streams

    NleEngineHandle* engine = nullptr;
    NLE_EXPECT(nle_engine_create(&cfg, &engine) == NLE_OK);

    NleMediaInfo info{};
    NLE_EXPECT(nle_media_probe(engine, video_path.string().c_str(), &info) == NLE_OK);
    NLE_EXPECT(info.has_video == 1);
    NLE_EXPECT(info.width == 64);
    NLE_EXPECT(info.height == 36);
    NLE_EXPECT(info.duration_ticks > 0);

    NleFrameBuffer* frame0 = nullptr;
    NLE_EXPECT(nle_media_decode_frame_rgba8(engine, video_path.string().c_str(), 0, &frame0) == NLE_OK);
    NLE_EXPECT(frame0 != nullptr);
    NleFrameInfo fi{};
    NLE_EXPECT(nle_frame_buffer_info(frame0, &fi) == NLE_OK);
    NLE_EXPECT(fi.width == 64 && fi.height == 36 && fi.byte_len == 64u * 36u * 4u);
    NLE_EXPECT(nle_frame_buffer_data(frame0) != nullptr);
    nle_frame_buffer_release(frame0);

    // Second decode at same PTS hits LRU cache
    NleFrameBuffer* frame0_cached = nullptr;
    NLE_EXPECT(nle_media_decode_frame_rgba8(engine, video_path.string().c_str(), 0, &frame0_cached) == NLE_OK);
    NLE_EXPECT(nle_media_cache_hits(engine) == 1);
    nle_frame_buffer_release(frame0_cached);

    // Decode mid-clip PTS
    NleFrameBuffer* frame_mid = nullptr;
    NLE_EXPECT(nle_media_decode_frame_rgba8(engine, video_path.string().c_str(), 300000, &frame_mid) == NLE_OK);
    NLE_EXPECT(frame_mid != nullptr);
    nle_frame_buffer_release(frame_mid);

    nle_engine_destroy(engine);
    std::filesystem::remove(video_path, ec);
}

void test_phase3_hsl_bezier_tracker() {
    // 1. HSL Secondary: shift red pixel (hue=0) to blue (+240 deg) while leaving green untouched
    uint8_t pixels[8] = {
        255, 0, 0, 255,   // pure red
        0, 255, 0, 255,   // pure green
    };
    NleHslSecondaryParams hsl{};
    hsl.hue_center_deg = 0.0f;
    hsl.hue_width_deg = 30.0f;
    hsl.sat_min = 0.3f;
    hsl.sat_max = 1.0f;
    hsl.lum_min = 0.1f;
    hsl.lum_max = 0.9f;
    hsl.softness = 0.1f;
    hsl.hue_shift_deg = 240.0f;
    hsl.sat_scale = 1.0f;
    hsl.lum_offset = 0.0f;
    hsl.show_mask = 0;

    NLE_EXPECT(nle_proc_apply_hsl_secondary_rgba8(&hsl, pixels, 2, 1) == NLE_OK);
    NLE_EXPECT(pixels[2] > 230 && pixels[0] < 20);      // red shifted to blue
    NLE_EXPECT(pixels[5] > 240 && pixels[4] < 10);      // green untouched

    // Matte preview check
    uint8_t matte_px[8] = {255, 0, 0, 255, 0, 255, 0, 255};
    hsl.show_mask = 1;
    NLE_EXPECT(nle_proc_apply_hsl_secondary_rgba8(&hsl, matte_px, 2, 1) == NLE_OK);
    NLE_EXPECT(matte_px[0] == 255 && matte_px[4] == 0);

    // 2. Cubic Bezier mask with feather + invert
    const NleBezierVertex bez[4] = {
        {{0.25f, 0.25f}, {0.25f, 0.25f}, {0.50f, 0.25f}},
        {{0.75f, 0.25f}, {0.50f, 0.25f}, {0.75f, 0.50f}},
        {{0.75f, 0.75f}, {0.75f, 0.50f}, {0.50f, 0.75f}},
        {{0.25f, 0.75f}, {0.50f, 0.75f}, {0.25f, 0.50f}},
    };
    uint8_t mask[32 * 32]{};
    NLE_EXPECT(nle_proc_rasterize_bezier_mask(bez, 4, 32, 32, 2.0f, 0, mask) == NLE_OK);
    NLE_EXPECT(mask[16 * 32 + 16] == 255);
    NLE_EXPECT(mask[0] == 0);

    uint8_t inv_mask[32 * 32]{};
    NLE_EXPECT(nle_proc_rasterize_bezier_mask(bez, 4, 32, 32, 0.0f, 1, inv_mask) == NLE_OK);
    NLE_EXPECT(inv_mask[16 * 32 + 16] == 0);
    NLE_EXPECT(inv_mask[0] == 255);

    // 3. SAD Patch Tracker: bright 5x5 square shifts by (+4, +3) pixels on 32x32 frame
    std::vector<uint8_t> f0(32 * 32 * 4, 20);
    std::vector<uint8_t> f1(32 * 32 * 4, 20);
    auto draw_box = [](std::vector<uint8_t>& buf, int cx, int cy) {
        for (int dy = -2; dy <= 2; ++dy) {
            for (int dx = -2; dx <= 2; ++dx) {
                const size_t idx = (static_cast<size_t>(cy + dy) * 32 + static_cast<size_t>(cx + dx)) * 4;
                buf[idx + 0] = 240;
                buf[idx + 1] = 240;
                buf[idx + 2] = 240;
                buf[idx + 3] = 255;
            }
        }
    };
    draw_box(f0, 12, 12);
    draw_box(f1, 16, 15);
    NleVec2 next_pos{};
    float conf = 0.0f;
    NLE_EXPECT(nle_proc_track_patch_rgba8(
        f0.data(), f1.data(), 32, 32, NleVec2{12.0f / 32.0f, 12.0f / 32.0f}, 3, 6, &next_pos, &conf
    ) == NLE_OK);
    NLE_EXPECT(std::abs(std::lround(next_pos.x * 32.0f) - 16) <= 1);
    NLE_EXPECT(std::abs(std::lround(next_pos.y * 32.0f) - 15) <= 1);
    NLE_EXPECT(conf > 0.95f);
}

void test_phase3_audio_dsp_chain_meters_and_mixer() {
    NleAudioEngineHandle* audio = nullptr;
    NLE_EXPECT(nle_audio_create(48000, 2, 1024, &audio) == NLE_OK);

    NleDspChainParams chain{};
    chain.gain_db = 0.0f;
    chain.limiter_ceiling = 0.95f;
    chain.muted = 0;
    chain.eq_low_db = 3.0f;
    chain.eq_mid_db = -2.0f;
    chain.eq_high_db = 2.0f;
    chain.comp_threshold_db = -12.0f;
    chain.comp_ratio = 4.0f;
    chain.denoise_floor_db = -40.0f;
    chain.denoise_strength = 0.8f;
    NLE_EXPECT(nle_audio_set_dsp_chain(audio, &chain) == NLE_OK);

    // Push a 1kHz stereo sine wave at 0.5 amplitude
    std::vector<float> sine(512 * 2, 0.0f);
    for (size_t i = 0; i < 512; ++i) {
        const float s = 0.5f * std::sin(2.0f * 3.14159265f * 1000.0f * static_cast<float>(i) / 48000.0f);
        sine[i * 2 + 0] = s;
        sine[i * 2 + 1] = s * 0.5f;
    }
    size_t written = 0;
    NLE_EXPECT(nle_audio_push_pcm(audio, sine.data(), 512, &written) == NLE_OK);
    NLE_EXPECT(written == 512);

    std::vector<float> out(512 * 2, 0.0f);
    NLE_EXPECT(nle_audio_render_mix(audio, out.data(), 512) == NLE_OK);

    NleAudioMeterLevels meters{};
    NLE_EXPECT(nle_audio_get_meter_levels(audio, &meters) == NLE_OK);
    NLE_EXPECT(meters.peak_l > 0.1f && meters.peak_l <= 0.95f);
    NLE_EXPECT(meters.peak_l > meters.peak_r);
    NLE_EXPECT(meters.rms_l > 0.05f);

    nle_audio_destroy(audio);

    // Multi-track stereo mixer with Solo & Pan
    const float stem1[4] = {0.5f, 0.5f, 0.5f, 0.5f};
    const float stem2[4] = {0.8f, 0.8f, 0.8f, 0.8f};
    NleAudioMixTrack tracks[2]{};
    tracks[0] = {stem1, 2, 0.0f, -1.0f, 0, 1}; // soloed hard-left
    tracks[1] = {stem2, 2, 0.0f, 1.0f, 0, 0};  // not soloed -> silenced
    float mixed[4]{};
    NLE_EXPECT(nle_audio_mix_tracks(tracks, 2, mixed, 2) == NLE_OK);
    NLE_EXPECT(mixed[0] > 0.6f && std::fabs(mixed[1]) < 1e-4f);
}

void test_phase3_offline_vad_subtitles() {
    // 2 seconds @ 16kHz mono: 0.2s silence -> 0.5s tone -> 0.5s silence -> 0.5s tone -> 0.3s silence
    const uint32_t sr = 16000;
    std::vector<float> pcm(sr * 2, 0.0f);
    for (size_t i = sr / 5; i < (sr * 7) / 10; ++i) {
        pcm[i] = 0.25f * std::sin(2.0f * 3.14159265f * 440.0f * static_cast<float>(i) / sr);
    }
    for (size_t i = (sr * 12) / 10; i < (sr * 17) / 10; ++i) {
        pcm[i] = 0.30f * std::sin(2.0f * 3.14159265f * 520.0f * static_cast<float>(i) / sr);
    }

    NleSubtitleCue cues[8]{};
    size_t count = 0;
    NLE_EXPECT(nle_subtitle_transcribe_pcm(pcm.data(), pcm.size(), sr, 1, nullptr, cues, 8, &count) == NLE_OK);
    NLE_EXPECT(count == 2);
    NLE_EXPECT(cues[0].end_ticks > cues[0].start_ticks);
    NLE_EXPECT(cues[1].start_ticks > cues[0].end_ticks);
    NLE_EXPECT(std::strlen(cues[0].text) > 0);
}

void test_phase4_proxy_smart_matting_and_vst3_host() {
    // 1. Proxy media generation for 4K source -> 1/4-res proxy
    NleEngineConfig cfg{};
    NleEngineHandle* engine = nullptr;
    NLE_EXPECT(nle_engine_create(&cfg, &engine) == NLE_OK);
    NleProxyConfig pcfg{320, 180, 1500};
    char proxy_uri[256]{};
    NLE_EXPECT(nle_media_generate_proxy(
        engine, "synthetic://bars?w=1280&h=720&fps=30&dur=6", nullptr, &pcfg, proxy_uri, sizeof(proxy_uri)
    ) == NLE_OK);
    NleMediaInfo proxy_info{};
    NLE_EXPECT(nle_media_probe(engine, proxy_uri, &proxy_info) == NLE_OK);
    NLE_EXPECT(proxy_info.width == 320 && proxy_info.height == 180);
    nle_engine_destroy(engine);

    // 2. Smart Matting (green-screen removal -> background alpha=0, foreground red alpha=255)
    uint8_t matte_src[8] = {
        20, 220, 30, 255,   // green screen pixel
        220, 40, 40, 255,   // foreground subject pixel
    };
    NleSmartMatteParams mparams{20, 220, 30, 0, 0.25f, 0.10f, 0};
    uint8_t matte_out[2]{};
    NLE_EXPECT(nle_proc_smart_matte_rgba8(matte_src, 2, 1, nullptr, &mparams, matte_out) == NLE_OK);
    NLE_EXPECT(matte_out[0] == 0 && matte_out[1] == 255);

    // 3. VST3 Host scan, load, param update, and stereo DSP processing
    NleVst3PluginInfo plugins[8]{};
    size_t count = 0;
    NLE_EXPECT(nle_vst3_scan_directory(nullptr, plugins, 8, &count) == NLE_OK);
    NLE_EXPECT(count >= 2);

    NleVst3PluginHandle* vst = nullptr;
    NLE_EXPECT(nle_vst3_load_plugin("builtin://stereo-widener", &vst) == NLE_OK);
    NLE_EXPECT(vst != nullptr && nle_vst3_param_count(vst) == 2);
    NLE_EXPECT(nle_vst3_set_param(vst, 0, 0.0f) == NLE_OK); // width=0 => pure mono collapse
    float read_back = -1.0f;
    NLE_EXPECT(nle_vst3_get_param(vst, 0, &read_back) == NLE_OK && std::fabs(read_back) < 1e-6f);

    float stereo[4] = {0.8f, 0.2f, 0.6f, -0.2f};
    NLE_EXPECT(nle_vst3_process_stereo(vst, stereo, 2) == NLE_OK);
    NLE_EXPECT(std::fabs(stereo[0] - 0.5f) < 1e-4f && std::fabs(stereo[1] - 0.5f) < 1e-4f);
    nle_vst3_unload_plugin(vst);
}

void test_phase5_eval_png_midi_synth_smf_bounce_and_export() {
    // 1. Tempo Map 960 PPQ Tick <-> 48kHz sample precision (with mid-song tempo change)
    NleTempoChange tempos[2] = {
        {0, 120.0, 4, 4},     // 0.5s per beat (960 ticks) -> 1920 ticks = 1.0s = 48000 samples
        {1920, 60.0, 4, 4},   // 1.0s per beat after tick 1920 -> tick 2880 = 2.0s = 96000 samples
    };
    int64_t s1 = 0, s2 = 0, back_tick = 0;
    NLE_EXPECT(nle_eval_midi_tick_to_sample(tempos, 2, 1920, 48000, &s1) == NLE_OK);
    NLE_EXPECT(s1 == 48000);
    NLE_EXPECT(nle_eval_midi_tick_to_sample(tempos, 2, 2880, 48000, &s2) == NLE_OK);
    NLE_EXPECT(s2 == 96000);
    NLE_EXPECT(nle_eval_sample_to_midi_tick(tempos, 2, 96000, 48000, &back_tick) == NLE_OK);
    NLE_EXPECT(back_tick == 2880);
    const float bez = nle_eval_cubic_bezier(0.25f, 0.1f, 0.25f, 1.0f, 0.5f);
    NLE_EXPECT(bez > 0.7f && bez < 0.9f);

    // 2. C++20 PNG & Base64 encoding (stb_image_write when enabled, RFC 2083 fallback otherwise)
    std::vector<uint8_t> rgba(4 * 4 * 4, 0xA0);
    std::vector<uint8_t> png_buf(4096);
    size_t png_len = 0;
    NLE_EXPECT(nle_proc_encode_rgba8_to_png(rgba.data(), 4, 4, png_buf.data(), png_buf.size(), &png_len) == NLE_OK);
    NLE_EXPECT(png_len > 32 && png_buf[0] == 0x89 && png_buf[1] == 'P' && png_buf[2] == 'N' && png_buf[3] == 'G');

    std::vector<char> b64_buf(8192);
    size_t b64_len = 0;
    NLE_EXPECT(nle_proc_encode_rgba8_to_base64_png(rgba.data(), 4, 4, b64_buf.data(), b64_buf.size(), &b64_len) == NLE_OK);
    NLE_EXPECT(b64_len > 40 && std::strncmp(b64_buf.data(), "iVBORw0KGgo", 11) == 0);

    // 3. SMF (.mid) Format 1 export & import round-trip + quantization
    NleMidiNote src_notes[3] = {
        {12, 480, 60, 100, 0, 0},
        {475, 480, 64, 96, 0, 0},
        {970, 960, 67, 110, 0, 0},
    };
    NLE_EXPECT(nle_midi_quantize_notes(src_notes, 3, 240, 1.0f) == NLE_OK);
    NLE_EXPECT(src_notes[0].start_tick == 0 && src_notes[1].start_tick == 480 && src_notes[2].start_tick == 960);

    const auto mid_path = std::filesystem::temp_directory_path() / "nle_test_phase5.mid";
    NLE_EXPECT(nle_midi_export_smf_file(mid_path.string().c_str(), src_notes, 3, nullptr, 0, tempos, 1) == NLE_OK);

    NleMidiNote loaded_notes[16]{};
    NleTempoChange loaded_tempos[8]{};
    size_t loaded_note_count = 0, loaded_tempo_count = 0;
    int64_t loaded_dur = 0;
    NLE_EXPECT(nle_midi_import_smf_file(
        mid_path.string().c_str(),
        loaded_notes, 16, &loaded_note_count,
        loaded_tempos, 8, &loaded_tempo_count,
        &loaded_dur
    ) == NLE_OK);
    NLE_EXPECT(loaded_note_count == 3);
    NLE_EXPECT(loaded_notes[0].pitch == 60 && loaded_notes[1].pitch == 64 && loaded_notes[2].pitch == 67);
    NLE_EXPECT(loaded_notes[2].start_tick == 960 && loaded_notes[2].duration_tick == 960);
    NLE_EXPECT(loaded_dur == 1920);
    std::error_code ec;
    std::filesystem::remove(mid_path, ec);

    // 4. PolySynth offline clip render (non-silent) + WAV bounce + VSTi sample-accurate MIDI render
    NleMidiEngineHandle* midi = nullptr;
    NLE_EXPECT(nle_midi_create(48000, &midi) == NLE_OK && midi != nullptr);
    std::vector<float> clip_pcm(24000 * 2, 0.0f);
    NLE_EXPECT(nle_midi_render_clip_pcm(
        midi, src_notes, 3, nullptr, 0, nullptr, 0, tempos, 1, nullptr, clip_pcm.data(), 24000
    ) == NLE_OK);
    float peak = 0.0f;
    for (float s : clip_pcm) peak = std::max(peak, std::fabs(s));
    NLE_EXPECT(peak > 0.02f && peak <= 1.0f);

    const auto wav_path = std::filesystem::temp_directory_path() / "nle_test_phase5_bounce.wav";
    NLE_EXPECT(nle_midi_bounce_clip_wav(
        midi, src_notes, 3, nullptr, 0, nullptr, 0, tempos, 1, nullptr, 24000, wav_path.string().c_str()
    ) == NLE_OK);
    NLE_EXPECT(std::filesystem::exists(wav_path) && std::filesystem::file_size(wav_path) == 44 + 24000 * 4);
    std::filesystem::remove(wav_path, ec);

    // VSTi sample-accurate MIDI render
    NleVst3PluginHandle* vsti = nullptr;
    NLE_EXPECT(nle_vst3_load_plugin("builtin://polysynth-vsti", &vsti) == NLE_OK && vsti != nullptr);
    NLE_EXPECT(nle_midi_set_synth_mode(midi, NLE_MIDI_SYNTH_VSTI) == NLE_OK);
    std::vector<float> vsti_pcm(4800 * 2, 0.0f);
    NLE_EXPECT(nle_midi_render_clip_pcm(
        midi, src_notes, 3, nullptr, 0, nullptr, 0, tempos, 1, vsti, vsti_pcm.data(), 4800
    ) == NLE_OK);
    float vsti_peak = 0.0f;
    for (float s : vsti_pcm) vsti_peak = std::max(vsti_peak, std::fabs(s));
    NLE_EXPECT(vsti_peak > 0.02f);
    nle_vst3_unload_plugin(vsti);
    nle_midi_destroy(midi);

    // 5. Real-time lock-free AudioEngine + embedded MIDI synth + Metronome
    NleAudioEngineHandle* audio = nullptr;
    NLE_EXPECT(nle_audio_create(48000, 2, 4096, &audio) == NLE_OK && audio != nullptr);
    NleMidiEngineHandle* live_midi = nle_audio_get_midi_engine(audio);
    NLE_EXPECT(live_midi != nullptr);
    NLE_EXPECT(nle_midi_note_on(live_midi, 0, 69, 110) == NLE_OK);
    NLE_EXPECT(nle_midi_set_metronome(live_midi, 1, 120.0, 4, 0.4f) == NLE_OK);
    NLE_EXPECT(nle_midi_set_transport_playing(live_midi, 1) == NLE_OK);
    std::vector<float> live_out(1024 * 2, 0.0f);
    NLE_EXPECT(nle_audio_render_mix(audio, live_out.data(), 1024) == NLE_OK);
    float live_peak = 0.0f;
    for (float s : live_out) live_peak = std::max(live_peak, std::fabs(s));
    NLE_EXPECT(live_peak > 0.02f);
    NleAudioMeterLevels meters{};
    NLE_EXPECT(nle_audio_get_meter_levels(audio, &meters) == NLE_OK);
    NLE_EXPECT(meters.peak_l > 0.02f);
    nle_audio_destroy(audio);

    // 6. Hardware MIDI enumeration (must succeed cleanly even with 0 connected keyboards)
    NleMidiDeviceInfo devs[8]{};
    size_t dev_count = 999;
    NLE_EXPECT(nle_midi_list_input_devices(devs, 8, &dev_count) == NLE_OK);
    NLE_EXPECT(dev_count <= 8);

    // 7. Multi-track Video + Audio/MIDI FFmpeg Export
    NleEngineConfig ecfg{};
    NleEngineHandle* eng = nullptr;
    NLE_EXPECT(nle_engine_create(&ecfg, &eng) == NLE_OK);
    std::vector<uint8_t> vf0(64 * 64 * 4, 0x80);
    std::vector<uint8_t> vf1(64 * 64 * 4, 0xC0);
    const uint8_t* vptrs[2] = {vf0.data(), vf1.data()};
    NleMediaExportConfig xcfg{64, 64, 30, 1, 800, 48000, 2, 128};
    const auto exp_path = std::filesystem::temp_directory_path() / "nle_test_phase5_export.mkv";
    NLE_EXPECT(nle_media_export_video_audio(eng, exp_path.string().c_str(), &xcfg, vptrs, 2, clip_pcm.data(), 4800) == NLE_OK);
    NLE_EXPECT(std::filesystem::exists(exp_path) && std::filesystem::file_size(exp_path) > 32);
    std::filesystem::remove(exp_path, ec);
    nle_engine_destroy(eng);
}

void test_tilestore_rasterlayer_cow_256() {
    using nle::raster::kTileSize;
    using nle::raster::MaskTile;
    using nle::raster::RasterDocument;
    using nle::raster::RasterLayer;
    using nle::raster::RgbaTile;
    using nle::raster::TileCoord;
    using nle::raster::TileStore;

    NLE_EXPECT(kTileSize == 256u);

    // TileStore: sparse allocate + shallow snapshot + single-tile CoW clone
    TileStore<RgbaTile> store;
    NLE_EXPECT(store.empty());
    auto& tile_a = store.ensure_unique(TileCoord{0, 0});
    tile_a.pixels[0] = 11;
    tile_a.pixels[1] = 22;
    tile_a.pixels[2] = 33;
    tile_a.pixels[3] = 255;
    NLE_EXPECT(store.size() == 1);
    NLE_EXPECT(store.use_count(TileCoord{0, 0}) == 1);

    TileStore<RgbaTile> snapshot = store; // shallow shared_ptr copy
    NLE_EXPECT(snapshot.size() == 1);
    NLE_EXPECT(store.use_count(TileCoord{0, 0}) == 2);
    NLE_EXPECT(snapshot.use_count(TileCoord{0, 0}) == 2);
    NLE_EXPECT(store.shared_get(TileCoord{0, 0}).get() == snapshot.shared_get(TileCoord{0, 0}).get());

    auto& tile_b = store.ensure_unique(TileCoord{0, 0});
    NLE_EXPECT(store.use_count(TileCoord{0, 0}) == 1);
    NLE_EXPECT(snapshot.use_count(TileCoord{0, 0}) == 1);
    NLE_EXPECT(store.shared_get(TileCoord{0, 0}).get() != snapshot.shared_get(TileCoord{0, 0}).get());
    tile_b.pixels[0] = 99;
    NLE_EXPECT(snapshot.get(TileCoord{0, 0})->pixels[0] == 11);
    NLE_EXPECT(store.get(TileCoord{0, 0})->pixels[0] == 99);

    // Untouched second tile stays unallocated (sparse)
    NLE_EXPECT(store.get(TileCoord{1, 0}) == nullptr);

    // RasterLayer owns color + mask TileStores
    RasterLayer layer;
    layer.name = "CowLayer";
    auto& color = layer.ensure_unique_tile(TileCoord{2, 3});
    color.pixels[4] = 7;
    auto& mask = layer.ensure_unique_mask_tile(TileCoord{2, 3});
    mask.alpha[0] = 64;
    NLE_EXPECT(layer.has_mask);
    NLE_EXPECT(layer.allocated_tile_count() == 2);
    NLE_EXPECT(layer.color.size() == 1);
    NLE_EXPECT(layer.mask.size() == 1);

    // RasterDocument: paint allocates only the touched 256x256 tile; undo is CoW-safe
    RasterDocument doc(512, 512);
    const size_t before = doc.allocated_tile_count();
    NleBrushStroke stroke{10.0f, 10.0f, 20.0f, 20.0f, 8.0f, 1.0f, 200, 10, 10, 255, 0, 0, 1.0f, 4.0f};
    NLE_EXPECT(doc.paint_stroke(1, stroke) == NLE_OK);
    NLE_EXPECT(doc.allocated_tile_count() == before + 1);
    const auto* paint_layer = doc.layer_at(1);
    NLE_EXPECT(paint_layer != nullptr);
    NLE_EXPECT(paint_layer->color.get(TileCoord{0, 0}) != nullptr);
    NLE_EXPECT(paint_layer->color.get(TileCoord{1, 0}) == nullptr);
    NLE_EXPECT(doc.undo());
    NLE_EXPECT(doc.allocated_tile_count() == before);
}

void test_stft_hann_ola_heatmap() {
    // PocketFFT (or radix-2 fallback) STFT with Hann window @ 75% overlap → RGBA magma heatmap.
    const uint32_t sr = 48000;
    const uint32_t fft = 512;
    const uint32_t hop = fft / 4; // COLA hop for Hann
    const size_t n = 8192;
    const double tone_hz = 3000.0;
    std::vector<float> tone(n, 0.0f);
    for (size_t i = 0; i < n; ++i) {
        const double t = static_cast<double>(i) / static_cast<double>(sr);
        tone[i] = 0.5f * static_cast<float>(std::sin(2.0 * 3.14159265358979 * tone_hz * t));
    }

    const uint32_t width = 64;
    const uint32_t height = 128;
    std::vector<uint8_t> rgba(static_cast<size_t>(width) * height * 4, 0);
    NLE_EXPECT(nle_audio_render_spectrogram_rgba8(
        tone.data(), n, 1, fft, hop, width, height, rgba.data()
    ) == NLE_OK);
    NLE_EXPECT(rgba[3] == 255);

    // Brightest row should sit near the 3 kHz bin (low freq at bottom of the image).
    const size_t bins = fft / 2 + 1;
    const size_t expected_bin = static_cast<size_t>(std::lround(tone_hz * static_cast<double>(fft) / static_cast<double>(sr)));
    NLE_EXPECT(expected_bin > 0 && expected_bin < bins);
    size_t best_y = 0;
    double best_lum = -1.0;
    for (uint32_t y = 0; y < height; ++y) {
        double lum = 0.0;
        for (uint32_t x = 0; x < width; ++x) {
            const size_t off = (static_cast<size_t>(y) * width + x) * 4;
            lum += 0.299 * rgba[off] + 0.587 * rgba[off + 1] + 0.114 * rgba[off + 2];
        }
        if (lum > best_lum) {
            best_lum = lum;
            best_y = y;
        }
    }
    const float fy = static_cast<float>(expected_bin) / static_cast<float>(bins - 1);
    const size_t expected_y = static_cast<size_t>(
        std::lround((1.0f - fy) * static_cast<float>(height - 1))
    );
    const size_t y_tol = height / 16;
    NLE_EXPECT(best_y + y_tol >= expected_y && expected_y + y_tol >= best_y);

    // Null / invalid argument guards for the heatmap path.
    NLE_EXPECT(nle_audio_render_spectrogram_rgba8(
        nullptr, n, 1, fft, hop, width, height, rgba.data()
    ) == NLE_ERR_INVALID_ARG);
    NLE_EXPECT(nle_audio_render_spectrogram_rgba8(
        tone.data(), n, 1, fft, hop, width, height, nullptr
    ) == NLE_ERR_INVALID_ARG);
}

/** Reference SNR vs clean mono signal (left channel of interleaved buffers). */
double measure_snr_db(
    const float* clean,
    const float* estimate,
    size_t frame_count,
    uint32_t channels,
    size_t i0,
    size_t i1
) {
    double signal_e = 0.0;
    double error_e = 0.0;
    for (size_t i = i0; i < i1 && i < frame_count; ++i) {
        const float s = clean[i * channels];
        const float e = estimate[i * channels] - s;
        signal_e += static_cast<double>(s) * static_cast<double>(s);
        error_e += static_cast<double>(e) * static_cast<double>(e);
    }
    return 10.0 * std::log10(signal_e / std::max(error_e, 1e-18));
}

/**
 * Hard SNR gates for noise-print denoise + soft TF-region repair (no UI).
 * Synthetic 1s @ 48kHz: clean voice harmonics + hum + light broadband noise.
 */
void test_spectral_snr_noise_print_and_tf_region() {
    const uint32_t sr = 48000;
    const size_t n = 48000; // 1.0s mono-as-stereo
    const uint32_t ch = 2;
    const uint32_t fft = 512;
    std::vector<float> clean(n * ch, 0.0f);
    std::vector<float> noise(n * ch, 0.0f);
    std::vector<float> mix(n * ch, 0.0f);
    uint32_t rng = 0xC0FFEEu;
    auto urand = [&]() -> float {
        rng = rng * 1664525u + 1013904223u;
        return static_cast<float>((rng >> 8) & 0xFFFFFFu) / 16777216.0f * 2.0f - 1.0f;
    };

    for (size_t i = 0; i < n; ++i) {
        const double t = static_cast<double>(i) / static_cast<double>(sr);
        const float voice = 0.35f * static_cast<float>(std::sin(2.0 * 3.14159265358979 * 440.0 * t))
            + 0.12f * static_cast<float>(std::sin(2.0 * 3.14159265358979 * 880.0 * t));
        const float hum = 0.22f * static_cast<float>(std::sin(2.0 * 3.14159265358979 * 3000.0 * t));
        const float hiss = 0.06f * urand();
        for (uint32_t c = 0; c < ch; ++c) {
            clean[i * ch + c] = voice;
            noise[i * ch + c] = hum + hiss;
            mix[i * ch + c] = voice + hum + hiss;
        }
    }

    const size_t i0 = 4096;
    const size_t i1 = n - 4096;
    const double snr_in = measure_snr_db(clean.data(), mix.data(), n, ch, i0, i1);
    NLE_EXPECT(std::isfinite(snr_in));

    // --- Noise-print denoise SNR ---
    std::vector<float> noise_prof(fft / 2 + 1, 0.0f);
    NLE_EXPECT(nle_audio_capture_noise_print(noise.data(), n, ch, fft, noise_prof.data(), noise_prof.size()) == NLE_OK);
    std::vector<float> denoised(n * ch, 0.0f);
    NLE_EXPECT(nle_audio_spectral_denoise(
        mix.data(), denoised.data(), n, ch, fft, noise_prof.data(), noise_prof.size(), 1.0f
    ) == NLE_OK);
    const double snr_denoise = measure_snr_db(clean.data(), denoised.data(), n, ch, i0, i1);
    const double denoise_gain = snr_denoise - snr_in;
    std::cout << "[SNR] noise-print denoise: in=" << snr_in << " dB out=" << snr_denoise
              << " dB gain=" << denoise_gain << " dB\n";
    NLE_EXPECT(snr_denoise > snr_in);
    NLE_EXPECT(denoise_gain >= 10.0); // >= +10 dB SNR improvement required

    // --- Soft TF-region repair SNR (kill ~3 kHz hum band) ---
    std::vector<float> repaired(n * ch, 0.0f);
    NleSpectralRegion reg{0, n, 2500.0f, 3500.0f, -60.0f};
    NLE_EXPECT(nle_audio_spectral_attenuate_region(
        mix.data(), repaired.data(), n, sr, ch, fft, &reg
    ) == NLE_OK);
    const double snr_repair = measure_snr_db(clean.data(), repaired.data(), n, ch, i0, i1);
    const double repair_gain = snr_repair - snr_in;
    std::cout << "[SNR] TF-region repair: in=" << snr_in << " dB out=" << snr_repair
              << " dB gain=" << repair_gain << " dB\n";
    NLE_EXPECT(snr_repair > snr_in);
    NLE_EXPECT(repair_gain >= 6.0); // >= +6 dB SNR improvement required

    // Invalid TF region rejected
    NleSpectralRegion bad{0, n, 4000.0f, 1000.0f, -12.0f};
    NLE_EXPECT(nle_audio_spectral_attenuate_region(
        mix.data(), repaired.data(), n, sr, ch, fft, &bad
    ) == NLE_ERR_INVALID_ARG);
}

void test_phase6_spectral_lufs_and_sparse_raster() {
    // 1. AU Spectral Spectrogram + Noise Print Denoise + Region Attenuation + EBU R128 LUFS
    const uint32_t sr = 48000;
    const size_t n = 24000; // 0.5s stereo
    std::vector<float> noise_only(n * 2, 0.0f);
    std::vector<float> signal_plus_hum(n * 2, 0.0f);
    for (size_t i = 0; i < n; ++i) {
        const double t = static_cast<double>(i) / static_cast<double>(sr);
        const float hum = 0.25f * static_cast<float>(std::sin(2.0 * 3.14159265358979 * 3000.0 * t));
        const float voice = 0.35f * static_cast<float>(std::sin(2.0 * 3.14159265358979 * 440.0 * t));
        noise_only[i * 2 + 0] = hum;
        noise_only[i * 2 + 1] = hum;
        signal_plus_hum[i * 2 + 0] = voice + hum;
        signal_plus_hum[i * 2 + 1] = voice + hum;
    }

    std::vector<uint8_t> spec_rgba(128 * 64 * 4, 0);
    NLE_EXPECT(nle_audio_render_spectrogram_rgba8(
        signal_plus_hum.data(), n, 2, 512, 128, 128, 64, spec_rgba.data()
    ) == NLE_OK);
    NLE_EXPECT(spec_rgba[3] == 255);

    std::vector<float> noise_prof(257, 0.0f);
    NLE_EXPECT(nle_audio_capture_noise_print(noise_only.data(), n, 2, 512, noise_prof.data(), noise_prof.size()) == NLE_OK);

    std::vector<float> denoised(n * 2, 0.0f);
    NLE_EXPECT(nle_audio_spectral_denoise(
        noise_only.data(), denoised.data(), n, 2, 512, noise_prof.data(), noise_prof.size(), 1.0f
    ) == NLE_OK);
    double orig_e = 0.0, den_e = 0.0;
    for (size_t i = 2048; i < n - 2048; ++i) {
        orig_e += noise_only[i * 2] * noise_only[i * 2];
        den_e += denoised[i * 2] * denoised[i * 2];
    }
    NLE_EXPECT(den_e < orig_e * 0.15);

    // Region attenuation removing 2800..3200 Hz tone
    std::vector<float> repaired(n * 2, 0.0f);
    NleSpectralRegion reg{0, n, 2500.0f, 3500.0f, -48.0f};
    NLE_EXPECT(nle_audio_spectral_attenuate_region(
        noise_only.data(), repaired.data(), n, sr, 2, 512, &reg
    ) == NLE_OK);
    double rep_e = 0.0;
    for (size_t i = 2048; i < n - 2048; ++i) {
        rep_e += repaired[i * 2] * repaired[i * 2];
    }
    NLE_EXPECT(rep_e < orig_e * 0.05);

    // EBU R128 LUFS & True Peak sanity (calibrated targets covered in test_loudness_meter_ebu_r128)
    NleLoudnessMetrics lufs{};
    NLE_EXPECT(nle_audio_measure_loudness(signal_plus_hum.data(), n, sr, 2, &lufs) == NLE_OK);
    NLE_EXPECT(lufs.integrated_lufs > -30.0f && lufs.integrated_lufs < 0.0f);
    NLE_EXPECT(lufs.true_peak_dbtp > -12.0f && lufs.true_peak_dbtp < 0.5f);
    NLE_EXPECT(lufs.momentary_lufs > -40.0f && lufs.short_term_lufs > -40.0f);

    // 2. PS 256x256 CoW Sparse Tile Document: Brush, Mask, CoW Undo/Redo, PNG & PSD Round-Trip
    NleRasterDocHandle* doc = nullptr;
    NLE_EXPECT(nle_raster_create(640, 360, &doc) == NLE_OK && doc != nullptr);
    NLE_EXPECT(nle_raster_width(doc) == 640 && nle_raster_height(doc) == 360);
    NLE_EXPECT(nle_raster_layer_count(doc) == 2);
    const size_t tiles_before = nle_raster_allocated_tiles(doc);

    NleBrushStroke stroke{40.0f, 40.0f, 120.0f, 120.0f, 18.0f, 0.7f, 240, 80, 40, 255, 0, 0, 1.0f, 4.0f};
    NLE_EXPECT(nle_raster_paint_stroke(doc, 1, &stroke) == NLE_OK);
    NLE_EXPECT(nle_raster_allocated_tiles(doc) == tiles_before + 1); // sparse: only tile (0,0) allocated!
    NLE_EXPECT(nle_raster_composite(doc) == NLE_OK);
    const uint8_t* comp = nle_raster_composite_data(doc);
    NLE_EXPECT(comp != nullptr && nle_raster_composite_len(doc) == 640u * 360u * 4u);
    const size_t px_off = (80u * 640u + 80u) * 4u;
    NLE_EXPECT(comp[px_off + 0] > 200 && comp[px_off + 1] < 120);

    // CoW Undo restores untouched background
    NLE_EXPECT(nle_raster_undo(doc) == 1u);
    NLE_EXPECT(nle_raster_composite(doc) == NLE_OK);
    NLE_EXPECT(comp[px_off + 0] < 60);
    // Redo restores stroke
    NLE_EXPECT(nle_raster_redo(doc) == 1u);
    NLE_EXPECT(nle_raster_composite(doc) == NLE_OK);
    NLE_EXPECT(comp[px_off + 0] > 200);

    // Paint layer mask (erase center of stroke via mask)
    NleBrushStroke mask_stroke{80.0f, 80.0f, 80.0f, 80.0f, 12.0f, 1.0f, 0, 0, 0, 255, 1, 1, 1.0f, 1.0f};
    NLE_EXPECT(nle_raster_paint_stroke(doc, 1, &mask_stroke) == NLE_OK);
    NLE_EXPECT(nle_raster_composite(doc) == NLE_OK);
    NLE_EXPECT(comp[px_off + 0] < 60);

    // Export PNG & Export/Import PSD (8BPS)
    std::error_code ec;
    const auto png_path = std::filesystem::temp_directory_path() / "nle_phase6_photo.png";
    const auto psd_path = std::filesystem::temp_directory_path() / "nle_phase6_photo.psd";
    NLE_EXPECT(nle_raster_export_png(doc, png_path.string().c_str()) == NLE_OK);
    NLE_EXPECT(std::filesystem::exists(png_path) && std::filesystem::file_size(png_path) > 64);
    NLE_EXPECT(nle_raster_export_psd(doc, psd_path.string().c_str()) == NLE_OK);
    NLE_EXPECT(std::filesystem::exists(psd_path) && std::filesystem::file_size(psd_path) > 128);

    NleRasterDocHandle* imported_doc = nullptr;
    NLE_EXPECT(nle_raster_import_psd(psd_path.string().c_str(), &imported_doc) == NLE_OK && imported_doc != nullptr);
    NLE_EXPECT(nle_raster_width(imported_doc) == 640 && nle_raster_height(imported_doc) == 360);
    nle_raster_destroy(imported_doc);
    nle_raster_destroy(doc);
    std::filesystem::remove(png_path, ec);
    std::filesystem::remove(psd_path, ec);
}

void write_bytes(const std::filesystem::path& path, size_t nbytes, char fill) {
    std::ofstream out(path, std::ios::binary | std::ios::trunc);
    std::string payload(nbytes, fill);
    out.write(payload.data(), static_cast<std::streamsize>(payload.size()));
    out.close();
    NLE_EXPECT(out.good());
}

void test_encoder_watch_folder_size_stable_enqueue() {
    NLE_EXPECT(nle_encoder_watch_create(nullptr, nullptr) == NLE_ERR_INVALID_ARG);

    std::error_code ec;
    const auto watch_dir =
        std::filesystem::temp_directory_path() / "nle_watch_folder_test";
    std::filesystem::remove_all(watch_dir, ec);
    std::filesystem::create_directories(watch_dir, ec);
    NLE_EXPECT(std::filesystem::is_directory(watch_dir));

    const std::string watch_dir_utf8 = watch_dir.string();
    NleEncoderWatchConfig cfg{};
    cfg.watch_dir_utf8 = watch_dir_utf8.c_str();
    cfg.stable_polls = 2;
    cfg.min_bytes = 1;
    cfg.ignore_hidden = 1;

    NleEncoderWatchHandle* watch = nullptr;
    NLE_EXPECT(nle_encoder_watch_create(&cfg, &watch) == NLE_OK);
    NLE_EXPECT(watch != nullptr);
    NLE_EXPECT(nle_encoder_watch_pending_count(watch) == 0);
    NLE_EXPECT(nle_encoder_watch_try_pop(watch, nullptr, 0, nullptr) == NLE_ERR_INVALID_ARG);

    const auto growing = watch_dir / "clip_growing.mov";
    const auto ready = watch_dir / "clip_ready.mov";
    const auto partial = watch_dir / "clip_incomplete.mov.part";
    const auto hidden = watch_dir / ".hidden_clip.mov";

    write_bytes(growing, 64, 'a');
    write_bytes(ready, 128, 'b');
    write_bytes(partial, 256, 'c');
    write_bytes(hidden, 256, 'd');

    size_t newly = 99;
    NLE_EXPECT(nle_encoder_watch_poll(watch, &newly) == NLE_OK);
    // First sighting: stable_count=1 < 2 → nothing enqueued yet.
    NLE_EXPECT(newly == 0);
    NLE_EXPECT(nle_encoder_watch_pending_count(watch) == 0);

    // Grow the in-flight file between polls so its stability resets.
    write_bytes(growing, 96, 'a');
    newly = 99;
    NLE_EXPECT(nle_encoder_watch_poll(watch, &newly) == NLE_OK);
    // ready is size-stable across 2 polls → enqueue once; growing reset; temps ignored.
    NLE_EXPECT(newly == 1);
    NLE_EXPECT(nle_encoder_watch_pending_count(watch) == 1);

    char path_buf[4096];
    size_t path_len = 0;
    NLE_EXPECT(nle_encoder_watch_try_pop(watch, path_buf, sizeof(path_buf), &path_len) == NLE_OK);
    NLE_EXPECT(path_len > 0);
    NLE_EXPECT(std::filesystem::path(path_buf).filename() == "clip_ready.mov");
    NLE_EXPECT(nle_encoder_watch_pending_count(watch) == 0);

    // Growth-reset poll already counted as stable_count=1; next identical poll
    // reaches stable_polls=2 and enqueues the formerly growing file.
    newly = 99;
    NLE_EXPECT(nle_encoder_watch_poll(watch, &newly) == NLE_OK);
    NLE_EXPECT(newly == 1);
    NLE_EXPECT(nle_encoder_watch_pending_count(watch) == 1);
    path_len = 0;
    NLE_EXPECT(nle_encoder_watch_try_pop(watch, path_buf, sizeof(path_buf), &path_len) == NLE_OK);
    NLE_EXPECT(std::filesystem::path(path_buf).filename() == "clip_growing.mov");

    // Already-enqueued stable files must not re-enqueue on further polls.
    newly = 99;
    NLE_EXPECT(nle_encoder_watch_poll(watch, &newly) == NLE_OK);
    NLE_EXPECT(newly == 0);
    NLE_EXPECT(nle_encoder_watch_pending_count(watch) == 0);

    // forget() allows a future re-drop of the same path to enqueue again.
    NLE_EXPECT(nle_encoder_watch_forget(watch, path_buf) == NLE_OK);
    newly = 99;
    NLE_EXPECT(nle_encoder_watch_poll(watch, &newly) == NLE_OK); // count=1
    NLE_EXPECT(newly == 0);
    newly = 99;
    NLE_EXPECT(nle_encoder_watch_poll(watch, &newly) == NLE_OK); // count=2 → enqueue
    NLE_EXPECT(newly == 1);
    NLE_EXPECT(nle_encoder_watch_pending_count(watch) == 1);
    nle_encoder_watch_clear_pending(watch);
    NLE_EXPECT(nle_encoder_watch_pending_count(watch) == 0);

    // Missing directory / null guards
    NLE_EXPECT(nle_encoder_watch_poll(nullptr, &newly) == NLE_ERR_INVALID_ARG);
    NLE_EXPECT(nle_encoder_watch_forget(nullptr, "x") == NLE_ERR_INVALID_ARG);

    nle_encoder_watch_destroy(watch);
    nle_encoder_watch_destroy(nullptr);
    std::filesystem::remove_all(watch_dir, ec);
}

void test_encoder_synthetic_av_encode_and_cancel() {
    NLE_EXPECT(nle_encoder_create(nullptr, nullptr) == NLE_ERR_INVALID_ARG);

    NleEngineConfig cfg{};
    cfg.frame_cache_max_bytes = 64 * 1024;
    cfg.decode_threads = 1;
    cfg.prefer_hw_decode = 0;

    NleEngineHandle* engine = nullptr;
    NLE_EXPECT(nle_engine_create(&cfg, &engine) == NLE_OK && engine != nullptr);

    NleEncoderHandle* enc = nullptr;
    NLE_EXPECT(nle_encoder_create(engine, &enc) == NLE_OK && enc != nullptr);

    NleEncoderProgress idle{};
    NLE_EXPECT(nle_encoder_get_progress(enc, &idle) == NLE_OK);
    NLE_EXPECT(idle.state == NLE_ENCODER_IDLE);

    constexpr uint32_t kWidth = 64;
    constexpr uint32_t kHeight = 36;
    constexpr size_t kFrameCount = 24;
    constexpr size_t kAudioFrames = 4800; // 100ms @ 48kHz

    std::vector<std::vector<uint8_t>> frames(kFrameCount, std::vector<uint8_t>(kWidth * kHeight * 4, 0));
    std::vector<const uint8_t*> frame_ptrs(kFrameCount, nullptr);
    for (size_t i = 0; i < kFrameCount; ++i) {
        // Synthetic color bars: shifting solid fill per frame (deterministic AV source).
        const uint8_t v = static_cast<uint8_t>(40 + (i * 7) % 180);
        for (size_t p = 0; p < frames[i].size(); p += 4) {
            frames[i][p + 0] = v;
            frames[i][p + 1] = static_cast<uint8_t>(255 - v);
            frames[i][p + 2] = 128;
            frames[i][p + 3] = 255;
        }
        frame_ptrs[i] = frames[i].data();
    }

    std::vector<float> pcm(kAudioFrames * 2, 0.0f);
    for (size_t i = 0; i < kAudioFrames; ++i) {
        const float s = 0.2f * std::sin(2.0f * 3.14159265f * 440.0f * static_cast<float>(i) / 48000.0f);
        pcm[i * 2 + 0] = s;
        pcm[i * 2 + 1] = s;
    }

    NleMediaExportConfig xcfg{kWidth, kHeight, 30, 1, 800, 48000, 2, 128};
    const auto ok_path = std::filesystem::temp_directory_path() / "nle_test_encoder_ok.mkv";
    std::error_code ec;
    std::filesystem::remove(ok_path, ec);

    // 1) Full synthetic AV encode to completion
    NLE_EXPECT(nle_encoder_start(
        enc, ok_path.string().c_str(), &xcfg, frame_ptrs.data(), kFrameCount, pcm.data(), kAudioFrames
    ) == NLE_OK);
    NLE_EXPECT(nle_encoder_wait(enc, 0) == NLE_OK);

    NleEncoderProgress done{};
    NLE_EXPECT(nle_encoder_get_progress(enc, &done) == NLE_OK);
    NLE_EXPECT(done.state == NLE_ENCODER_COMPLETED);
    NLE_EXPECT(done.last_status == NLE_OK);
    NLE_EXPECT(done.frames_encoded == kFrameCount);
    NLE_EXPECT(done.frames_total == kFrameCount);
    NLE_EXPECT(done.progress_01 >= 0.999f);
    NLE_EXPECT(std::filesystem::exists(ok_path) && std::filesystem::file_size(ok_path) > 16);
    std::filesystem::remove(ok_path, ec);

    // 2) Deterministic cancel from progress callback after the first encoded frame
    const auto cancel_path = std::filesystem::temp_directory_path() / "nle_test_encoder_cancel.mkv";
    std::filesystem::remove(cancel_path, ec);

    struct CancelCtx {
        NleEncoderHandle* enc = nullptr;
        std::atomic<uint32_t> callbacks{0};
        std::atomic<uint32_t> cancel_at_frame{0};
    } cancel_ctx;
    cancel_ctx.enc = enc;

    auto on_progress = [](void* user, const NleEncoderProgress* progress) {
        auto* ctx = static_cast<CancelCtx*>(user);
        if (!ctx || !progress) {
            return;
        }
        ctx->callbacks.fetch_add(1, std::memory_order_relaxed);
        if (progress->state == NLE_ENCODER_RUNNING && progress->frames_encoded >= 1) {
            ctx->cancel_at_frame.store(progress->frames_encoded, std::memory_order_relaxed);
            nle_encoder_cancel(ctx->enc);
        }
    };
    NLE_EXPECT(nle_encoder_set_progress_callback(enc, on_progress, &cancel_ctx) == NLE_OK);

    NLE_EXPECT(nle_encoder_start(
        enc, cancel_path.string().c_str(), &xcfg, frame_ptrs.data(), kFrameCount, pcm.data(), kAudioFrames
    ) == NLE_OK);
    NLE_EXPECT(nle_encoder_wait(enc, 0) == NLE_OK);

    NleEncoderProgress cancelled{};
    NLE_EXPECT(nle_encoder_get_progress(enc, &cancelled) == NLE_OK);
    NLE_EXPECT(cancelled.state == NLE_ENCODER_CANCELLED);
    NLE_EXPECT(cancelled.last_status == NLE_ERR_CANCELLED);
    NLE_EXPECT(cancelled.frames_encoded >= 1);
    NLE_EXPECT(cancelled.frames_encoded < kFrameCount);
    NLE_EXPECT(cancel_ctx.callbacks.load() >= 1);
    NLE_EXPECT(cancel_ctx.cancel_at_frame.load() >= 1);
    NLE_EXPECT(!std::filesystem::exists(cancel_path));

    // Clear callback and verify null guards
    NLE_EXPECT(nle_encoder_set_progress_callback(enc, nullptr, nullptr) == NLE_OK);
    NLE_EXPECT(nle_encoder_cancel(nullptr) == NLE_ERR_INVALID_ARG);
    NLE_EXPECT(nle_encoder_wait(nullptr, 0) == NLE_ERR_INVALID_ARG);
    NLE_EXPECT(nle_encoder_get_progress(enc, nullptr) == NLE_ERR_INVALID_ARG);

    nle_encoder_destroy(enc);
    nle_encoder_destroy(nullptr);
    nle_engine_destroy(engine);
}

/**
 * Calibrated EBU R128 / BS.1770-4 loudness_meter check.
 * Stereo 997 Hz sine: at 48 kHz K-weighting |H|≈+0.691 dB cancels the −0.691 offset,
 * so integrated LUFS ≈ peak dBFS. Targets −23 / −14 LUFS must land within 0.5 LU.
 */
void test_loudness_meter_ebu_r128() {
    const uint32_t sr = 48000;
    const uint32_t channels = 2;
    const double freq_hz = 997.0;
    const size_t frames = static_cast<size_t>(sr) * 5; // 5 s ≥ Short-Term window + gating blocks
    const double two_pi_f_over_sr = 2.0 * 3.14159265358979323846 * freq_hz / static_cast<double>(sr);
    const float tol_lu = 0.5f;

    auto fill_stereo_sine = [&](std::vector<float>& pcm, double amplitude) {
        pcm.assign(frames * channels, 0.0f);
        for (size_t i = 0; i < frames; ++i) {
            const float s = static_cast<float>(amplitude * std::sin(two_pi_f_over_sr * static_cast<double>(i)));
            pcm[i * channels + 0] = s;
            pcm[i * channels + 1] = s;
        }
    };

    auto expect_near = [&](float got, float target, const char* label) {
        const float err = std::fabs(got - target);
        if (err >= tol_lu) {
            std::cerr << "[FAIL] loudness_meter " << label << " got " << got
                      << " target " << target << " err " << err << " LU (tol " << tol_lu << ")\n";
            ++g_failures;
        }
    };

    // Null / invalid guards
    NleLoudnessMetrics scratch{};
    const float dummy = 0.0f;
    NLE_EXPECT(nle_audio_measure_loudness(nullptr, frames, sr, channels, &scratch) == NLE_ERR_INVALID_ARG);
    NLE_EXPECT(nle_audio_measure_loudness(&dummy, 0, sr, channels, &scratch) == NLE_ERR_INVALID_ARG);
    NLE_EXPECT(nle_audio_measure_loudness(&dummy, frames, sr, channels, nullptr) == NLE_ERR_INVALID_ARG);

    std::vector<float> pcm;
    const float targets[] = {-23.0f, -14.0f};
    for (float target_lufs : targets) {
        const double amplitude = std::pow(10.0, static_cast<double>(target_lufs) / 20.0);
        fill_stereo_sine(pcm, amplitude);

        NleLoudnessMetrics m{};
        NLE_EXPECT(nle_audio_measure_loudness(pcm.data(), frames, sr, channels, &m) == NLE_OK);
        expect_near(m.integrated_lufs, target_lufs, "integrated");
        expect_near(m.momentary_lufs, target_lufs, "momentary");
        expect_near(m.short_term_lufs, target_lufs, "short_term");

        // True Peak should track sample peak for a clean mid-band sine (within ~0.5 dB)
        const float expected_tp = static_cast<float>(20.0 * std::log10(amplitude));
        NLE_EXPECT(std::fabs(m.true_peak_dbtp - expected_tp) < 0.5f);
        NLE_EXPECT(m.true_peak_dbtp < 0.0f);
    }
}


} // namespace

int main() {
    test_engine_lifecycle_and_null_guards();
    test_media_synthetic_decode_lru_cache_and_ppm_export();
    test_audio_lock_free_ring_clock_dsp_and_peaks();
    test_lut_3d_cube_and_color_processing();
    test_miniaudio_device_lifecycle();
    test_ffmpeg_real_media_probe_and_decode();
    test_phase3_hsl_bezier_tracker();
    test_phase3_audio_dsp_chain_meters_and_mixer();
    test_phase3_offline_vad_subtitles();
    test_phase4_proxy_smart_matting_and_vst3_host();
    test_phase5_eval_png_midi_synth_smf_bounce_and_export();
    test_tilestore_rasterlayer_cow_256();
    test_stft_hann_ola_heatmap();
    test_spectral_snr_noise_print_and_tf_region();
    test_phase6_spectral_lufs_and_sparse_raster();
    test_encoder_watch_folder_size_stable_enqueue();
    test_encoder_synthetic_av_encode_and_cancel();
    test_loudness_meter_ebu_r128();

    if (g_failures == 0) {
        std::cout << "[PASS] All C++20 nle-engine unit tests passed (FFmpeg enabled: "
                  << nle_engine_has_ffmpeg() << ", TSF enabled: "
                  << nle_midi_has_tsf() << ", PocketFFT enabled: "
                  << nle_audio_has_pocketfft() << ", stb_png enabled: "
                  << nle_proc_has_stb_image_write() << ", Whisper enabled: "
                  << nle_subtitle_has_whisper() << ", ONNX enabled: "
                  << nle_matting_has_onnxruntime() << ").\n";
        return 0;
    }
    std::cerr << "[FAIL] " << g_failures << " assertion(s) failed.\n";
    return 1;
}
