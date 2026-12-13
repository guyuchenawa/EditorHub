#include "nle_engine_c_api.h"

#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <string>
#include <thread>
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

    // Non-finite DOMAIN_MIN, DOMAIN_MAX, and RGB entries must return NLE_ERR_PARSE and leave out_lut == nullptr
    const std::string nan_min_cube =
        "LUT_3D_SIZE 2\n"
        "DOMAIN_MIN nan 0.0 0.0\n"
        "DOMAIN_MAX 1.0 1.0 1.0\n"
        "0.0 0.0 0.0\n"
        "1.0 0.0 0.0\n"
        "0.0 1.0 0.0\n"
        "1.0 1.0 0.0\n"
        "0.0 0.0 1.0\n"
        "1.0 0.0 1.0\n"
        "0.0 1.0 1.0\n"
        "1.0 1.0 1.0\n";
    NleLutHandle* non_finite_lut = nullptr;
    NLE_EXPECT(nle_lut_load_cube_memory(nan_min_cube.data(), nan_min_cube.size(), &non_finite_lut) == NLE_ERR_PARSE);
    NLE_EXPECT(non_finite_lut == nullptr);

    const std::string inf_max_cube =
        "LUT_3D_SIZE 2\n"
        "DOMAIN_MIN 0.0 0.0 0.0\n"
        "DOMAIN_MAX 1.0 inf 1.0\n"
        "0.0 0.0 0.0\n"
        "1.0 0.0 0.0\n"
        "0.0 1.0 0.0\n"
        "1.0 1.0 0.0\n"
        "0.0 0.0 1.0\n"
        "1.0 0.0 1.0\n"
        "0.0 1.0 1.0\n"
        "1.0 1.0 1.0\n";
    NLE_EXPECT(nle_lut_load_cube_memory(inf_max_cube.data(), inf_max_cube.size(), &non_finite_lut) == NLE_ERR_PARSE);
    NLE_EXPECT(non_finite_lut == nullptr);

    const std::string ninf_rgb_cube =
        "LUT_3D_SIZE 2\n"
        "DOMAIN_MIN 0.0 0.0 0.0\n"
        "DOMAIN_MAX 1.0 1.0 1.0\n"
        "0.0 -inf 0.0\n"
        "1.0 0.0 0.0\n"
        "0.0 1.0 0.0\n"
        "1.0 1.0 0.0\n"
        "0.0 0.0 1.0\n"
        "1.0 0.0 1.0\n"
        "0.0 1.0 1.0\n"
        "1.0 1.0 1.0\n";
    NLE_EXPECT(nle_lut_load_cube_memory(ninf_rgb_cube.data(), ninf_rgb_cube.size(), &non_finite_lut) == NLE_ERR_PARSE);
    NLE_EXPECT(non_finite_lut == nullptr);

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

    // EBU R128 LUFS & True Peak check
    NleLoudnessMetrics lufs{};
    NLE_EXPECT(nle_audio_measure_loudness(signal_plus_hum.data(), n, sr, 2, &lufs) == NLE_OK);
    NLE_EXPECT(lufs.integrated_lufs > -30.0f && lufs.integrated_lufs < 0.0f);
    NLE_EXPECT(lufs.true_peak_dbtp > -12.0f && lufs.true_peak_dbtp < 0.5f);

    // 2. PS 256x256 CoW Sparse Tile Document: Brush, Mask, CoW Undo/Redo, PNG & PSD Round-Trip
    NleRasterDocHandle* doc = nullptr;
    NLE_EXPECT(nle_raster_create(640, 360, &doc) == NLE_OK && doc != nullptr);
    NLE_EXPECT(nle_raster_width(doc) == 640 && nle_raster_height(doc) == 360);
    NLE_EXPECT(nle_raster_layer_count(doc) == 2);
    const size_t tiles_before = nle_raster_allocated_tiles(doc);

    NleBrushStroke stroke{40.0f, 40.0f, 120.0f, 120.0f, 18.0f, 0.7f, 240, 80, 40, 255, 0, 0};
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
    NleBrushStroke mask_stroke{80.0f, 80.0f, 80.0f, 80.0f, 12.0f, 1.0f, 0, 0, 0, 255, 1, 1};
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

void test_color_grade_and_overlay_composite() {
    // 1. Primary Lift/Gamma/Gain + Saturation + Temperature + Opacity
    uint8_t px[4 * 4] = {
        100, 100, 100, 255,
        200,  50,  50, 255,
         40, 180,  40, 255,
         40,  40, 200, 200,
    };
    NleColorGradeParams grade{};
    grade.lift[0] = 0.05f; grade.lift[1] = 0.0f; grade.lift[2] = -0.05f;
    grade.gamma[0] = 1.0f; grade.gamma[1] = 1.0f; grade.gamma[2] = 1.0f;
    grade.gain[0] = 1.2f;  grade.gain[1] = 1.0f; grade.gain[2] = 0.9f;
    grade.saturation = 1.2f;
    grade.temperature = 0.3f;
    grade.opacity = 0.5f;
    NLE_EXPECT(nle_apply_color_grade_rgba8(&grade, px, 2, 2) == NLE_OK);
    NLE_EXPECT(px[0] > 120);   // warm red boosted
    NLE_EXPECT(px[3] <= 128);  // 50% opacity applied
    NLE_EXPECT(nle_apply_color_grade_rgba8(nullptr, px, 2, 2) == NLE_ERR_INVALID_ARG);

    // 2. Scaled RGBA8 alpha-over composite (2x2 red overlay onto 4x4 dark canvas)
    std::vector<uint8_t> dst(4 * 4 * 4, 0);
    for (size_t i = 0; i < 16; ++i) dst[i * 4 + 3] = 255;
    std::vector<uint8_t> src(2 * 2 * 4, 0);
    for (size_t i = 0; i < 4; ++i) {
        src[i * 4 + 0] = 240;
        src[i * 4 + 3] = 255;
    }
    NLE_EXPECT(nle_composite_overlay_rgba8(dst.data(), 4, 4, src.data(), 2, 2, 0.85f) == NLE_OK);
    NLE_EXPECT(dst[0] >= 200 && dst[1] == 0 && dst[2] == 0);
    NLE_EXPECT(nle_composite_overlay_rgba8(nullptr, 4, 4, src.data(), 2, 2, 1.0f) == NLE_ERR_INVALID_ARG);
}

void test_s01_raster_image_color_adjust_and_wav_decode() {
    // 1. Export PNG via RasterDocument, re-import via nle_raster_import_image, and test CoW adjust_layer_color + undo
    NleRasterDocHandle* doc = nullptr;
    NLE_EXPECT(nle_raster_create(64, 64, &doc) == NLE_OK && doc != nullptr);
    NLE_EXPECT(nle_raster_fill_layer_solid(doc, 0, 100, 120, 140, 255) == NLE_OK);
    NLE_EXPECT(nle_raster_composite(doc) == NLE_OK);

    const auto tmp = std::filesystem::temp_directory_path();
    const auto png_path = tmp / "nle_s01_test.png";
    const auto wav_path = tmp / "nle_s01_test.wav";
    std::error_code ec;

    NLE_EXPECT(nle_raster_export_png(doc, png_path.string().c_str()) == NLE_OK);
    if (nle_raster_has_stb_image()) {
        NleRasterDocHandle* imported = nullptr;
        NLE_EXPECT(nle_raster_import_image(png_path.string().c_str(), &imported) == NLE_OK && imported != nullptr);
        NLE_EXPECT(nle_raster_width(imported) == 64 && nle_raster_height(imported) == 64);
        const uint8_t* before = nle_raster_composite_data(imported);
        NLE_EXPECT(before != nullptr && before[0] == 100 && before[1] == 120 && before[2] == 140);

        // Apply +0.25 brightness, +0.2 contrast, 1.2 saturation -> verify pixel brightens & CoW undo restores it
        NLE_EXPECT(nle_raster_adjust_layer_color(imported, 0, 0.25f, 0.20f, 1.2f) == NLE_OK);
        NLE_EXPECT(nle_raster_composite(imported) == NLE_OK);
        const uint8_t* after = nle_raster_composite_data(imported);
        NLE_EXPECT(after[0] > 140);
        NLE_EXPECT(nle_raster_undo(imported) == 1);
        NLE_EXPECT(nle_raster_composite(imported) == NLE_OK);
        const uint8_t* undone = nle_raster_composite_data(imported);
        NLE_EXPECT(undone[0] == 100 && undone[1] == 120);
        nle_raster_destroy(imported);
    }
    nle_raster_destroy(doc);
    std::filesystem::remove(png_path, ec);

    // 2. Write minimal stereo 16-bit PCM WAV (48000Hz, 128 frames) and decode via nle_audio_decode_wav_file
    {
        const uint32_t sr = 48000;
        const uint16_t ch = 2;
        const uint16_t bps = 16;
        const uint32_t frames = 128;
        const uint32_t data_bytes = frames * ch * (bps / 8);
        const uint32_t riff_sz = 36 + data_bytes;
        std::ofstream wf(wav_path, std::ios::binary | std::ios::trunc);
        wf.write("RIFF", 4); wf.write(reinterpret_cast<const char*>(&riff_sz), 4);
        wf.write("WAVEfmt ", 8);
        const uint32_t fmt_sz = 16; const uint16_t pcm_tag = 1;
        const uint32_t byte_rate = sr * ch * (bps / 8); const uint16_t align = ch * (bps / 8);
        wf.write(reinterpret_cast<const char*>(&fmt_sz), 4);
        wf.write(reinterpret_cast<const char*>(&pcm_tag), 2);
        wf.write(reinterpret_cast<const char*>(&ch), 2);
        wf.write(reinterpret_cast<const char*>(&sr), 4);
        wf.write(reinterpret_cast<const char*>(&byte_rate), 4);
        wf.write(reinterpret_cast<const char*>(&align), 2);
        wf.write(reinterpret_cast<const char*>(&bps), 2);
        wf.write("data", 4); wf.write(reinterpret_cast<const char*>(&data_bytes), 4);
        for (uint32_t i = 0; i < frames; ++i) {
            const int16_t l = static_cast<int16_t>(16384);
            const int16_t r = static_cast<int16_t>(-16384);
            wf.write(reinterpret_cast<const char*>(&l), 2);
            wf.write(reinterpret_cast<const char*>(&r), 2);
        }
    }
    std::vector<float> decoded(256 * 2, 0.0f);
    size_t got_frames = 0;
    uint32_t got_sr = 0;
    NLE_EXPECT(nle_audio_decode_wav_file(wav_path.string().c_str(), decoded.data(), 256, &got_frames, &got_sr) == NLE_OK);
    NLE_EXPECT(got_frames == 128 && got_sr == 48000);
    NLE_EXPECT(decoded[0] > 0.45f && decoded[1] < -0.45f);
    std::filesystem::remove(wav_path, ec);

    // 3. S05: Export stereo float32 PCM via nle_audio_export_wav_file and round-trip decode
    const auto exp_wav_path = std::filesystem::temp_directory_path() / "nle_s05_export_test.wav";
    std::vector<float> src_pcm(192 * 2, 0.0f);
    for (size_t i = 0; i < 192; ++i) {
        src_pcm[i * 2 + 0] = 0.6f;
        src_pcm[i * 2 + 1] = -0.35f;
    }
    NLE_EXPECT(nle_audio_export_wav_file(exp_wav_path.string().c_str(), src_pcm.data(), 192, 48000, 2) == NLE_OK);
    NLE_EXPECT(nle_audio_export_wav_file(nullptr, src_pcm.data(), 192, 48000, 2) == NLE_ERR_INVALID_ARG);
    std::vector<float> rt_pcm(256 * 2, 0.0f);
    size_t rt_frames = 0;
    uint32_t rt_sr = 0;
    NLE_EXPECT(nle_audio_decode_wav_file(exp_wav_path.string().c_str(), rt_pcm.data(), 256, &rt_frames, &rt_sr) == NLE_OK);
    NLE_EXPECT(rt_frames == 192 && rt_sr == 48000);
    NLE_EXPECT(std::fabs(rt_pcm[0] - 0.6f) < 0.01f && std::fabs(rt_pcm[1] + 0.35f) < 0.01f);
    std::filesystem::remove(exp_wav_path, ec);

    // 4. S06: CoW sparse fill_rect, clear_rect (a==0), duplicate_layer, and move_layer + undo
    NleRasterDocHandle* rdoc = nullptr;
    NLE_EXPECT(nle_raster_create(512, 512, &rdoc) == NLE_OK && rdoc != nullptr);
    const size_t base_tiles = nle_raster_allocated_tiles(rdoc);
    // Clearing an untouched tile region must NOT allocate any new tile
    NLE_EXPECT(nle_raster_fill_rect(rdoc, 1, 300, 300, 64, 64, 0, 0, 0, 0) == NLE_OK);
    NLE_EXPECT(nle_raster_allocated_tiles(rdoc) == base_tiles);
    // Filling a rect inside tile (0,0) allocates exactly 1 tile
    NLE_EXPECT(nle_raster_fill_rect(rdoc, 1, 16, 16, 40, 40, 220, 40, 60, 255) == NLE_OK);
    NLE_EXPECT(nle_raster_allocated_tiles(rdoc) == base_tiles + 1);
    NLE_EXPECT(nle_raster_composite(rdoc) == NLE_OK);
    const uint8_t* rc = nle_raster_composite_data(rdoc);
    const size_t p_off = (24u * 512u + 24u) * 4u;
    NLE_EXPECT(rc[p_off + 0] == 220 && rc[p_off + 1] == 40 && rc[p_off + 2] == 60);

    // Duplicate layer 1 -> index 2, then clear rect on layer 2 while layer 1 keeps CoW pixels
    uint32_t dup_idx = 0;
    NLE_EXPECT(nle_raster_duplicate_layer(rdoc, 1, &dup_idx) == NLE_OK && dup_idx == 2);
    NLE_EXPECT(nle_raster_layer_count(rdoc) == 3);
    // Move layer 2 down to 1 and undo
    NLE_EXPECT(nle_raster_move_layer(rdoc, 2, 1) == NLE_OK);
    NleRasterLayerInfo info1{};
    NLE_EXPECT(nle_raster_get_layer_info(rdoc, 1, &info1) == NLE_OK);
    NLE_EXPECT(std::string(info1.name).find("Copy") != std::string::npos);
    NLE_EXPECT(nle_raster_undo(rdoc) == 1);
    NLE_EXPECT(nle_raster_get_layer_info(rdoc, 2, &info1) == NLE_OK);
    NLE_EXPECT(std::string(info1.name).find("Copy") != std::string::npos);
    // Clear selection on layer 1 restores background when layer 2 is hidden
    NLE_EXPECT(nle_raster_set_layer_props(rdoc, 2, 0, 1.0f, NLE_RASTER_BLEND_NORMAL) == NLE_OK);
    NLE_EXPECT(nle_raster_fill_rect(rdoc, 1, 16, 16, 40, 40, 0, 0, 0, 0) == NLE_OK);
    NLE_EXPECT(nle_raster_composite(rdoc) == NLE_OK);
    NLE_EXPECT(nle_raster_composite_data(rdoc)[p_off + 0] < 60);
    nle_raster_destroy(rdoc);
}

void test_s10_media_encoder_queue_and_probe_roundtrip() {
    // 1. Runtime capability probing
    NleEncoderCapabilities caps{};
    NLE_EXPECT(nle_encoder_probe_capabilities(nullptr) == NLE_ERR_INVALID_ARG);
    NLE_EXPECT(nle_encoder_probe_capabilities(&caps) == NLE_OK);
    NLE_EXPECT(caps.count >= 16);
    uint32_t available_count = 0;
    for (uint32_t i = 0; i < caps.count; ++i) {
        if (caps.codecs[i].available) ++available_count;
    }
    NLE_EXPECT(available_count >= 2);

    // 2. Create background worker queue & validate invalid args
    NleEncoderQueueHandle* q = nullptr;
    NLE_EXPECT(nle_encoder_queue_create(2, &q) == NLE_OK && q != nullptr);

    NleEncoderJobConfig bad_cfg{};
    uint64_t bad_id = 0;
    NLE_EXPECT(nle_encoder_queue_submit(q, &bad_cfg, &bad_id) == NLE_ERR_INVALID_ARG);

    // 3. Submit direct synthetic video+audio frames -> real MP4 + 24-bit WAV + cancelled job
    const auto tmp = std::filesystem::temp_directory_path();
    const auto mp4_path = tmp / "nle_s10_enc_test.mp4";
    const auto wav_path = tmp / "nle_s10_enc_test.wav";
    const auto cancel_path = tmp / "nle_s10_enc_cancel.mp4";
    const std::string mp4_str = mp4_path.string();
    const std::string wav_str = wav_path.string();
    const std::string cancel_str = cancel_path.string();
    std::error_code ec;
    std::filesystem::remove(mp4_path, ec);
    std::filesystem::remove(wav_path, ec);
    std::filesystem::remove(cancel_path, ec);

    const uint32_t src_w = 160, src_h = 90, num_frames = 15;
    std::vector<std::vector<uint8_t>> frames(num_frames, std::vector<uint8_t>(src_w * src_h * 4, 255));
    std::vector<const uint8_t*> frame_ptrs(num_frames, nullptr);
    for (uint32_t f = 0; f < num_frames; ++f) {
        for (size_t p = 0; p < src_w * src_h; ++p) {
            frames[f][p * 4 + 0] = static_cast<uint8_t>((f * 16 + p) & 0xFF);
            frames[f][p * 4 + 1] = 110;
            frames[f][p * 4 + 2] = 190;
            frames[f][p * 4 + 3] = 255;
        }
        frame_ptrs[f] = frames[f].data();
    }
    std::vector<float> audio_pcm(24000 * 2, 0.0f);
    for (size_t i = 0; i < 24000; ++i) {
        const float s = 0.2f * static_cast<float>(std::sin(2.0 * 3.14159265358979 * 440.0 * static_cast<double>(i) / 48000.0));
        audio_pcm[i * 2 + 0] = s;
        audio_pcm[i * 2 + 1] = s;
    }

    NleEncoderJobConfig mp4_cfg{};
    mp4_cfg.output_path_utf8 = mp4_str.c_str();
    mp4_cfg.container_format = "mp4";
    mp4_cfg.video_codec = NLE_ENC_VIDEO_H264;
    mp4_cfg.audio_codec = NLE_ENC_AUDIO_AAC;
    mp4_cfg.width = 320;
    mp4_cfg.height = 180;
    mp4_cfg.fps_num = 30;
    mp4_cfg.fps_den = 1;
    mp4_cfg.scale_mode = NLE_ENC_SCALE_FIT_LETTERBOX;
    mp4_cfg.rate_control = NLE_ENC_RC_VBR;
    mp4_cfg.video_bitrate_kbps = 2000;
    mp4_cfg.audio_sample_rate = 48000;
    mp4_cfg.audio_channels = 2;
    mp4_cfg.audio_bitrate_kbps = 128;
    mp4_cfg.watermark_text_utf8 = "EDITORHUB";
    mp4_cfg.burn_timecode = 1;

    uint64_t mp4_job_id = 0;
    NLE_EXPECT(nle_encoder_queue_submit_frames(
        q, &mp4_cfg, frame_ptrs.data(), num_frames, src_w, src_h, audio_pcm.data(), 24000, &mp4_job_id
    ) == NLE_OK && mp4_job_id > 0);

    NleEncoderJobConfig wav_cfg{};
    wav_cfg.output_path_utf8 = wav_str.c_str();
    wav_cfg.container_format = "wav";
    wav_cfg.video_codec = NLE_ENC_VIDEO_NONE;
    wav_cfg.audio_codec = NLE_ENC_AUDIO_PCM_S24LE;
    wav_cfg.audio_sample_rate = 48000;
    wav_cfg.audio_channels = 2;
    uint64_t wav_job_id = 0;
    NLE_EXPECT(nle_encoder_queue_submit_frames(
        q, &wav_cfg, nullptr, 0, 0, 0, audio_pcm.data(), 24000, &wav_job_id
    ) == NLE_OK && wav_job_id > mp4_job_id);

    // Submit a 3rd job and immediately cancel it before start
    NleEncoderJobConfig cancel_cfg = mp4_cfg;
    cancel_cfg.output_path_utf8 = cancel_str.c_str();
    cancel_cfg.synthetic_frame_count = 30;
    uint64_t cancel_job_id = 0;
    NLE_EXPECT(nle_encoder_queue_submit(q, &cancel_cfg, &cancel_job_id) == NLE_OK);
    NLE_EXPECT(nle_encoder_queue_cancel_job(q, cancel_job_id) == NLE_OK);

    // Start queue and poll non-blocking telemetry until both jobs complete
    NLE_EXPECT(nle_encoder_queue_start(q) == NLE_OK);
    NleEncoderJobTelemetry mp4_tel{}, wav_tel{}, cancel_tel{};
    for (int wait_i = 0; wait_i < 200; ++wait_i) {
        NLE_EXPECT(nle_encoder_queue_get_job_telemetry(q, mp4_job_id, &mp4_tel) == NLE_OK);
        NLE_EXPECT(nle_encoder_queue_get_job_telemetry(q, wav_job_id, &wav_tel) == NLE_OK);
        if ((mp4_tel.state == NLE_ENC_JOB_COMPLETED || mp4_tel.state == NLE_ENC_JOB_FAILED) &&
            (wav_tel.state == NLE_ENC_JOB_COMPLETED || wav_tel.state == NLE_ENC_JOB_FAILED)) {
            break;
        }
        std::this_thread::sleep_for(std::chrono::milliseconds(25));
    }
    NLE_EXPECT(nle_encoder_queue_get_job_telemetry(q, cancel_job_id, &cancel_tel) == NLE_OK);
    NLE_EXPECT(cancel_tel.state == NLE_ENC_JOB_CANCELLED);
    NLE_EXPECT(mp4_tel.state == NLE_ENC_JOB_COMPLETED);
    NLE_EXPECT(wav_tel.state == NLE_ENC_JOB_COMPLETED);
    NLE_EXPECT(mp4_tel.progress_pct >= 99.9f && mp4_tel.output_bytes > 16);
    NLE_EXPECT(std::strlen(mp4_tel.selected_encoder) > 0);
    NLE_EXPECT(std::filesystem::exists(mp4_path) && std::filesystem::file_size(mp4_path) > 16);
    NLE_EXPECT(std::filesystem::exists(wav_path) && std::filesystem::file_size(wav_path) > 1000);

    // Verify encoded MP4 via nle_media_probe when FFmpeg is enabled
    if (nle_engine_has_ffmpeg()) {
        NleEngineConfig ecfg{1, 16, 0};
        NleEngineHandle* eng = nullptr;
        NLE_EXPECT(nle_engine_create(&ecfg, &eng) == NLE_OK && eng != nullptr);
        NleMediaInfo info{};
        NLE_EXPECT(nle_media_probe(eng, mp4_path.string().c_str(), &info) == NLE_OK);
        NLE_EXPECT(info.width == 320 && info.height == 180);
        NLE_EXPECT(info.duration_ticks > 0);
        nle_engine_destroy(eng);
    }

    NLE_EXPECT(nle_encoder_queue_clear_finished(q) == NLE_OK);
    NleEncoderJobTelemetry snap[4]{};
    size_t snap_n = 99;
    NLE_EXPECT(nle_encoder_queue_snapshot(q, snap, 4, &snap_n) == NLE_OK && snap_n == 0);

    nle_encoder_queue_destroy(q);
    std::filesystem::remove(mp4_path, ec);
    std::filesystem::remove(wav_path, ec);
    std::filesystem::remove(cancel_path, ec);
}

} // namespace

void test_s_video_and_audio_pro_enrich() {
    // 1. Video Scopes + Motion Stabilization + Auto-Reframe + Title Overlay
    std::vector<uint8_t> frame0(64 * 64 * 4, 0);
    std::vector<uint8_t> frame1(64 * 64 * 4, 0);
    for (int y = 0; y < 64; ++y) {
        for (int x = 0; x < 64; ++x) {
            const size_t i = (static_cast<size_t>(y) * 64 + static_cast<size_t>(x)) * 4u;
            const bool in_box0 = (x >= 20 && x < 44 && y >= 20 && y < 44);
            const bool in_box1 = (x >= 22 && x < 46 && y >= 20 && y < 44);
            frame0[i + 0] = in_box0 ? 220 : 30;
            frame0[i + 1] = in_box0 ? 180 : 30;
            frame0[i + 2] = in_box0 ? 140 : 30;
            frame0[i + 3] = 255;
            frame1[i + 0] = in_box1 ? 220 : 30;
            frame1[i + 1] = in_box1 ? 180 : 30;
            frame1[i + 2] = in_box1 ? 140 : 30;
            frame1[i + 3] = 255;
        }
    }
    NleVideoScopesData scopes{};
    NLE_EXPECT(nle_proc_compute_scopes_rgba8(frame0.data(), 64, 64, &scopes) == NLE_OK);
    uint32_t hist_sum = 0;
    for (int b = 0; b < 256; ++b) hist_sum += scopes.histogram[3 * 256 + b];
    NLE_EXPECT(hist_sum > 0);

    NleMotionVector mv{};
    NLE_EXPECT(nle_proc_estimate_motion_rgba8(frame0.data(), frame1.data(), 64, 64, &mv) == NLE_OK);
    NleMotionVector raw[3] = {{0, 0, 0, 1}, mv, {0, 0, 0, 1}};
    NleMotionVector corr[3]{};
    float rec_scale = 1.0f;
    NLE_EXPECT(nle_proc_stabilize_trajectory(raw, 3, 0.5f, 15.0f, corr, &rec_scale) == NLE_OK);
    NLE_EXPECT(rec_scale >= 1.0f);

    NleAutoReframeResult reframe{};
    NLE_EXPECT(nle_proc_auto_reframe_rgba8(frame0.data(), 64, 64, 9.0f / 16.0f, &reframe) == NLE_OK);
    NLE_EXPECT(reframe.crop_w > 0 && reframe.crop_w <= 64);

    NleTitleStyleParams title{0, 1, 1.0f, 0.8f, 20, 20, 24, 220, 220, 228, {0, 0}};
    NLE_EXPECT(nle_proc_render_title_overlay_rgba8(frame0.data(), 64, 64, &title) == NLE_OK);

    // 2. Audio Pro Rack (8-band EQ, Limiter ceiling, De-Esser, Reverb, Delay) + WSOLA + Vocal Polish
    NleAudioProRackHandle* rack = nullptr;
    NLE_EXPECT(nle_audio_pro_rack_create(48000, 2, &rack) == NLE_OK);
    NLE_EXPECT(rack != nullptr);

    NleAudioProRackParams rp{};
    rp.eq_bands[0] = NleParamEqBand{1, NLE_EQ_PEAK, 1000.0f, 6.0f, 1.0f};
    rp.comp_enabled = 1;
    rp.comp_threshold_db = -12.0f;
    rp.comp_ratio = 4.0f;
    rp.comp_attack_ms = 5.0f;
    rp.comp_release_ms = 50.0f;
    rp.limiter_enabled = 1;
    rp.limiter_ceiling_db = -3.0f;
    rp.deesser_enabled = 1;
    rp.deesser_freq_hz = 6500.0f;
    rp.deesser_threshold_db = -18.0f;
    rp.deesser_amount = 0.5f;
    rp.reverb_enabled = 1;
    rp.reverb_room_size = 0.4f;
    rp.reverb_damping = 0.5f;
    rp.reverb_mix = 0.15f;
    rp.delay_enabled = 1;
    rp.delay_time_ms = 120.0f;
    rp.delay_feedback = 0.25f;
    rp.delay_mix = 0.1f;
    NLE_EXPECT(nle_audio_pro_rack_set_params(rack, &rp) == NLE_OK);

    const float freqs[2] = {100.0f, 1000.0f};
    float mags[2] = {0.0f, 0.0f};
    NLE_EXPECT(nle_audio_eq_frequency_response(rp.eq_bands, 8, 48000, freqs, mags, 2) == NLE_OK);
    NLE_EXPECT(mags[1] > 4.0f);

    std::vector<float> pcm(4800 * 2, 0.0f);
    for (size_t i = 0; i < 4800; ++i) {
        const float s = 0.9f * std::sin(2.0f * 3.14159265f * 440.0f * static_cast<float>(i) / 48000.0f);
        pcm[i * 2 + 0] = s;
        pcm[i * 2 + 1] = s;
    }
    NLE_EXPECT(nle_audio_pro_rack_process(rack, pcm.data(), 4800) == NLE_OK);
    const float ceil_lin = std::pow(10.0f, -3.0f / 20.0f) + 1e-4f;
    for (float v : pcm) {
        NLE_EXPECT(std::abs(v) <= ceil_lin);
    }
    nle_audio_pro_rack_destroy(rack);

    float measured_lufs = 0.0f;
    NLE_EXPECT(nle_audio_vocal_polish_and_normalize(pcm.data(), 4800, 2, 48000, -14.0f, &measured_lufs) == NLE_OK);
    NLE_EXPECT(std::isfinite(measured_lufs));

    std::vector<float> stretched(9600 * 2, 0.0f);
    size_t out_frames = 0;
    NLE_EXPECT(nle_audio_time_stretch_wsola(pcm.data(), 4800, 2, 48000, 0.5f, stretched.data(), 9600, &out_frames) == NLE_OK);
    NLE_EXPECT(out_frames >= 9000);
}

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
    test_phase6_spectral_lufs_and_sparse_raster();
    test_color_grade_and_overlay_composite();
    test_s01_raster_image_color_adjust_and_wav_decode();
    test_s10_media_encoder_queue_and_probe_roundtrip();
    test_s_video_and_audio_pro_enrich();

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
