# Spec CURSOR_01: C++20 Native Watch Folder Poller, Multi-Output Fan-Out & 8 Broadcast/Proxy Presets

- **Task ID**: `CURSOR-01-ENCODER`
- **Owner**: `cursor-partner`
- **Worktree / Branch**: `d:\editorhub-cursor` (`feat/cursor-collab`)
- **Depends On**: `main` (`818c0b9` — `S10`–`S13` already merged with `src/encoder/encoder_engine.{hpp,cpp}` and 10 base presets)
- **Zero-Conflict Exclusive File Whitelist** (Cursor may ONLY create/edit these files):
  - `cpp/nle-engine/src/encoder/watch_folder_poller.hpp` (NEW)
  - `cpp/nle-engine/src/encoder/watch_folder_poller.cpp` (NEW)
  - `cpp/nle-engine/src/encoder/fanout_batch.hpp` (NEW)
  - `cpp/nle-engine/src/encoder/fanout_batch.cpp` (NEW)
  - `cpp/nle-engine/tests/test_encoder_batch.cpp` (NEW)
  - `cpp/nle-engine/CMakeLists.txt` (register the 2 new `.cpp` sources in `nle_engine` and add `nle_encoder_batch_tests` CTest target)
  - `presets/encoder/h264_720p_draft.json` (NEW)
  - `presets/encoder/hevc_1080p_web.json` (NEW)
  - `presets/encoder/hevc_4k_master.json` (NEW)
  - `presets/encoder/dnxhd_1080p_proxy.json` (NEW)
  - `presets/encoder/square_1x1_social.json` (NEW)
  - `presets/encoder/opus_128k_podcast.json` (NEW)
  - `presets/encoder/mp2_broadcast_audio.json` (NEW)
  - `presets/encoder/h264_1080p_60fps.json` (NEW)
  - `crates/nle-core/tests/encoder_presets_schema.rs` (update `expected` set to include all 18 presets while keeping `< 100 KB` budget)
- **Forbidden Files**: Do NOT touch `PROGRESS.md`, `HANDOFF_STATE.json`, `crates/nle-ui/`, `crates/nle-app/`, or `include/nle_engine_c_api.h` (pure C++ internal engine modules + standalone CTest; `antigravity-lead` will expose any needed C ABI wrappers in a follow-up wave).

---

## 1. Engineering Objectives

Building on the existing `nle::encoder::EncoderQueue` (`cpp/nle-engine/src/encoder/encoder_engine.{hpp,cpp}`), sink the **Multi-Output Fan-Out Batch Coordinator** and **Watch Folder File-Stability Poller** into C++20, expand the preset library with 8 additional production/broadcast presets, and deliver a rigorous standalone CTest executable (`nle_encoder_batch_tests`).

### 1.1 C++20 Multi-Output Fan-Out (`src/encoder/fanout_batch.{hpp,cpp}`)
Namespace: `nle::encoder`
- Define:
  ```cpp
  struct FanOutSpec {
      std::string source_path; // empty when submitting in-memory RGBA8/PCM frames
      std::vector<NleEncoderJobConfig> outputs; // owns backing strings via FanOutOutputSpec helper
  };
  struct FanOutOutputSpec {
      std::string output_path;
      std::string container_format;
      NleEncoderVideoCodec video_codec = NLE_ENC_VCODEC_H264;
      NleEncoderAudioCodec audio_codec = NLE_ENC_ACODEC_AAC;
      uint32_t width = 0;
      uint32_t height = 0;
      uint32_t fps_num = 30;
      uint32_t fps_den = 1;
      NleEncoderScaleMode scale_mode = NLE_ENC_SCALE_FIT_LETTERBOX;
      NleEncoderRateControl rate_control = NLE_ENC_RC_VBR;
      uint32_t video_bitrate_kbps = 8000;
      uint32_t crf = 20;
      uint32_t audio_sample_rate = 48000;
      uint32_t audio_channels = 2;
      uint32_t audio_bitrate_kbps = 192;
      std::string lut_cube_path;
      std::string watermark_text;
      bool burn_timecode = false;
      uint32_t synthetic_frame_count = 0;
  };
  struct FanOutBatchResult {
      std::vector<uint64_t> job_ids;
      NleStatus status = NLE_OK;
  };
  ```
- Implement `FanOutBatchResult submit_fanout_file(EncoderQueue& queue, const std::string& source_path, const std::vector<FanOutOutputSpec>& outputs) noexcept` and `FanOutBatchResult submit_fanout_frames(...) noexcept`:
  - Validates non-empty `outputs`, unique non-empty `output_path`s (reject duplicate output paths with `NLE_ERR_INVALID_ARG`).
  - Submits all targets cleanly into `EncoderQueue`; if any target fails validation prior to submission, submits zero partial jobs.
  - Strictly `noexcept` with internal `try/catch (...)` returning `NLE_ERR_INTERNAL`.

### 1.2 C++20 Watch Folder Poller (`src/encoder/watch_folder_poller.{hpp,cpp}`)
Namespace: `nle::encoder`
- Implement `class WatchFolderPoller` using `std::jthread` + `std::mutex` + `std::condition_variable_any` (clean cooperative stop via `std::stop_token` in destructor, zero busy-spinning):
  - `struct WatchRule`: `id`, `watch_dir`, `output_dir`, `std::vector<FanOutOutputSpec> outputs`, `bool move_source_to_subdir = true`, `uint32_t stability_ticks = 2`, `uint32_t poll_interval_ms = 2000`.
  - Supported media extensions (case-insensitive): `.mp4`, `.mov`, `.mkv`, `.webm`, `.avi`, `.m4v`, `.wav`, `.mp3`, `.flac`, `.aac`, `.m4a`, `.ogg`, `.png`, `.jpg`, `.jpeg`, `.bmp`.
  - **2-Tick File Size Stability Algorithm**:
    - Track `path -> {last_size, stable_count}`.
    - Ignore zero-byte files, subdirectories (specifically skip `Source/` and `Output/`), and already-dispatched paths.
    - Only enqueue once `file_size` is identical across `stability_ticks` (`>= 2`) consecutive scans.
  - Expose both background polling (`start()`, `stop()`) AND deterministic single-step `size_t poll_once(EncoderQueue& queue) noexcept` + `size_t archive_completed_sources(EncoderQueue& queue) noexcept` so unit tests run deterministically in `< 1s` without `sleep()` flakiness!
  - When ALL fan-out `job_ids` for a watched source file reach `NLE_ENC_STATE_COMPLETED`, `archive_completed_sources()` creates `<watch_dir>/Source/` and atomically moves the source file there (rename with copy+remove fallback).

### 1.3 8 Additional Production/Broadcast Presets (`presets/encoder/*.json`)
Match the exact 21-field schema verified by `crates/nle-core/tests/encoder_presets_schema.rs` (zero secrets, `id` == filename stem):
1. `h264_720p_draft.json` (`Video`, `mp4`, `h264` + `aac`, `1280x720`, `30fps`, `4000 kbps`)
2. `hevc_1080p_web.json` (`Video`, `mp4`, `hevc` + `aac`, `1920x1080`, `30fps`, `8000 kbps`)
3. `hevc_4k_master.json` (`Video`, `mov`, `hevc` + `pcm_s24le`, `3840x2160`, `30fps`, `35000 kbps`)
4. `dnxhd_1080p_proxy.json` (`Proxy`, `mov`, `dnxhd` + `pcm_s24le`, `1920x1080`, `30fps`, `36000 kbps`)
5. `square_1x1_social.json` (`Video`, `mp4`, `h264` + `aac`, `1080x1080`, `30fps`, `fill_crop`, `8000 kbps`)
6. `opus_128k_podcast.json` (`Audio`, `webm`, `none` + `opus`, `48000 Hz`, `2 ch`, `128 kbps`)
7. `mp2_broadcast_audio.json` (`Audio`, `mkv`, `none` + `mp2`, `48000 Hz`, `2 ch`, `256 kbps`)
8. `h264_1080p_60fps.json` (`Video`, `mp4`, `h264` + `aac`, `1920x1080`, `60fps`, `18000 kbps`)

### 1.4 Standalone CTest Suite (`cpp/nle-engine/tests/test_encoder_batch.cpp`)
Register `add_executable(nle_encoder_batch_tests tests/test_encoder_batch.cpp)` + `add_test(NAME nle_encoder_batch_tests COMMAND nle_encoder_batch_tests)` in `CMakeLists.txt`. Must verify:
1. **LGPL-Safe Hardware Capability Probe**: Calls `nle_encoder_probe_capabilities()`, verifies no GPL `libx264`/`libx265` assumptions, and checks priority ordering (`h264_nvenc -> h264_qsv -> h264_amf -> h264_mf -> libopenh264 -> mpeg4`).
2. **Multi-Output Fan-Out Real Encode + `nle_media_probe` Verification**: Submits synthetic 10-frame RGBA8 + 48kHz stereo PCM fan-out (1x MP4 H.264 `320x180` + 1x 24-bit WAV), waits for completion, verifies both files exist and (when `NLE_HAS_FFMPEG`) calls `nle_media_probe()` on the encoded MP4 confirming `width == 320`, `height == 180`, `duration_ticks > 0`.
3. **Duplicate Output Path Rejection**: Verifies `submit_fanout_frames` rejects colliding `output_path`s with `NLE_ERR_INVALID_ARG` and submits 0 jobs.
4. **WatchFolderPoller 2-Tick Stability + Archival**: Writes a valid WAV file into a temp watch dir, verifies `poll_once()` returns `0` on tick 1, returns `1` on tick 2, waits for queue completion, calls `archive_completed_sources()`, and asserts `<watch_dir>/Source/<file>` exists and original path is moved.
5. **Dual-Mode Compilation**: Compiles with **0 warnings** on MinGW-w64 GCC 15 (`-Wall -Wextra`) in BOTH native (`FFmpeg=1`) and fallback (`NLE_ENABLE_FFMPEG=OFF`) configurations!

---

## 2. Verification Commands (Mandatory Evidence)

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\ProgramData\mingw64\mingw64\bin;$env:LOCALAPPDATA\Microsoft\WinGet\Links;$env:PATH"
gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -fsyntax-only cpp/nle-engine/include/nle_engine_c_api.h
cmake -S cpp/nle-engine -B cpp/nle-engine/build -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build cpp/nle-engine/build --parallel
ctest --test-dir cpp/nle-engine/build --output-on-failure
cargo test -p nle-core --test encoder_presets_schema
```
