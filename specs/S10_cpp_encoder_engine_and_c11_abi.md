# Spec S10: C++20 Media Encoder Batch Transcoding Engine & Pure C11 ABI

## 1. Goal & Context
Build an Adobe Media Encoder-class C++20 background batch transcoding & render queue engine under `cpp/nle-engine/src/encoder/` strictly compatible with MinGW-w64 GCC 15, LGPL FFmpeg `n7.1.5` (no GPL `libx264`/`libx265`), and pure C11 ABI (`gcc -std=c11 -Wall -Wextra -Wpedantic -Werror`).

Key files created/modified:
- `cpp/nle-engine/src/encoder/encoder_engine.hpp` (new)
- `cpp/nle-engine/src/encoder/encoder_engine.cpp` (new)
- `cpp/nle-engine/CMakeLists.txt`
- `cpp/nle-engine/include/nle_engine_c_api.h`
- `cpp/nle-engine/src/c_api.cpp`
- `cpp/nle-engine/tests/test_engine.cpp`

## 2. Owner & Scope
- **Owner**: `antigravity-lead` (`d:\editor`, branch `main`)
- **Exclusive Write Whitelist**: Only the 6 files listed above (zero overlap with `S11` `cursor-partner` whitelist).

## 3. Contract (`include/nle_engine_c_api.h`)
Pure C11 structs & opaque handle `NleEncoderQueueHandle`:
- Enums:
  - `NleEncoderVideoCodec`: `AUTO_H264=0, HEVC=1, PRORES_422_PROXY=2, DNXHD=3, VP9=4, AV1=5, GIF=6, PNG_SEQUENCE=7, VIDEO_NONE=8`
  - `NleEncoderAudioCodec`: `AUDIO_AAC=0, AUDIO_FLAC=1, AUDIO_PCM_S24LE=2, AUDIO_OPUS=3, AUDIO_MP2=4, AUDIO_MP3=5, AUDIO_NONE=6`
  - `NleEncoderRateControl`: `VBR=0, CBR=1, CRF=2`
  - `NleEncoderScaleMode`: `FIT_LETTERBOX=0, FILL_CROP=1, STRETCH=2`
  - `NleEncoderJobState`: `QUEUED=0, RUNNING=1, PAUSED=2, COMPLETED=3, FAILED=4, CANCELLED=5`
- Structs:
  - `NleEncoderCodecCap` (`codec_name[32]`, `family[16]`, `is_hardware`, `available`)
  - `NleEncoderCapabilities` (`ffmpeg_enabled`, `count`, `codecs[24]`)
  - `NleEncoderJobConfig` (`input_path_utf8`, `output_path_utf8`, `container_format`, `video_codec`, `audio_codec`, `width`, `height`, `fps_num`, `fps_den`, `scale_mode`, `rate_control`, `video_bitrate_kbps`, `crf`, `audio_sample_rate`, `audio_channels`, `audio_bitrate_kbps`, `lut_cube_path_utf8`, `watermark_text_utf8`, `burn_timecode`, `synthetic_frame_count` — when `input_path_utf8` is synthetic/empty & `synthetic_frame_count > 0`, generates synthetic test bars + 440Hz tone for direct sequence/CTest transcode)
  - `NleEncoderJobTelemetry` (`job_id`, `state`, `progress_pct`, `fps`, `speed_x`, `elapsed_sec`, `eta_sec`, `output_bytes`, `is_hardware`, `selected_encoder[32]`, `error_message[192]`)
- Functions:
  - `nle_encoder_probe_capabilities(NleEncoderCapabilities* out_caps)`
  - `nle_encoder_queue_create(uint32_t max_concurrency, NleEncoderQueueHandle** out_handle)`
  - `nle_encoder_queue_destroy(NleEncoderQueueHandle* handle)`
  - `nle_encoder_queue_set_concurrency(NleEncoderQueueHandle* handle, uint32_t max_concurrency)`
  - `nle_encoder_queue_submit(NleEncoderQueueHandle* handle, const NleEncoderJobConfig* config, uint64_t* out_job_id)`
  - `nle_encoder_queue_submit_frames(NleEncoderQueueHandle* handle, const NleEncoderJobConfig* config, const uint8_t* const* rgba_frames, uint32_t frame_count, uint32_t src_width, uint32_t src_height, const float* interleaved_stereo_pcm, size_t audio_frames, uint64_t* out_job_id)`
  - `nle_encoder_queue_start(NleEncoderQueueHandle* handle)`
  - `nle_encoder_queue_pause_all(NleEncoderQueueHandle* handle)`
  - `nle_encoder_queue_resume_all(NleEncoderQueueHandle* handle)`
  - `nle_encoder_queue_pause_job(NleEncoderQueueHandle* handle, uint64_t job_id)`
  - `nle_encoder_queue_resume_job(NleEncoderQueueHandle* handle, uint64_t job_id)`
  - `nle_encoder_queue_cancel_job(NleEncoderQueueHandle* handle, uint64_t job_id)`
  - `nle_encoder_queue_retry_job(NleEncoderQueueHandle* handle, uint64_t job_id)`
  - `nle_encoder_queue_move_job(NleEncoderQueueHandle* handle, uint64_t job_id, uint32_t target_index)`
  - `nle_encoder_queue_clear_finished(NleEncoderQueueHandle* handle)`
  - `nle_encoder_queue_get_job_telemetry(const NleEncoderQueueHandle* handle, uint64_t job_id, NleEncoderJobTelemetry* out_tel)`
  - `nle_encoder_queue_snapshot(const NleEncoderQueueHandle* handle, NleEncoderJobTelemetry* out_items, size_t max_items, size_t* out_count)`

## 4. Implementation Steps
1. Implement `nle::encoder::probe_capabilities()` scanning LGPL-safe HW-first chains (`h264_nvenc -> h264_qsv -> h264_amf -> h264_mf -> libopenh264 -> mpeg4`; `hevc_nvenc -> hevc_qsv -> hevc_amf -> hevc_mf`; `prores_ks`, `dnxhd`, `libvpx-vp9`, `libaom-av1`, `gif`, `png`; `aac`, `flac`, `pcm_s24le`, `libopus`, `mp2`, `libmp3lame`).
2. Implement `EncoderQueue` with `std::jthread` worker pool (`1..4`), non-blocking atomic telemetry (`progress_pct`, `fps`, `speed_x`, `elapsed_sec`, `eta_sec`, `output_bytes`, `is_hardware`), per-job & global pause/resume/cancel/retry/reorder, and continue-on-error semantics.
3. Implement preprocessing inside transcode pipeline: aspect-aware scaling (`FIT_LETTERBOX` / `FILL_CROP` / `STRETCH`), optional 3D `.cube` LUT via `nle::processing::Lut3D`, and crisp 5x7 bitmap watermark / `HH:MM:SS:FF` timecode burn-in on RGBA8 frames.
4. Implement real FFmpeg muxing/transcoding for MP4/MOV/MKV/WebM/GIF/PNG-sequence/WAV-24bit/AAC/FLAC/Opus with automatic HW->SW `avcodec_open2` runtime fallback, plus clean `NLE_ENABLE_FFMPEG=OFF` fallback for WAV/PNG sequence.
5. Add CTest E2E test in `tests/test_engine.cpp`:
   - Probe capabilities (`>= 1` available encoder).
   - Submit synthetic frames -> real MP4/MOV + WAV 24-bit transcode via `nle_encoder_queue_submit_frames` & `nle_encoder_queue_submit` -> poll until completed -> read back with `nle_media_probe` confirming file exists, `width`/`height` match, and `duration_us > 0`.
   - Verify job cancellation and invalid-argument rejection.

## 5. Verification Gate
- `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -fsyntax-only cpp/nle-engine/include/nle_engine_c_api.h`
- Native CTest (`FFmpeg=1`) **1/1 passed**, 0 warnings.
- Isolated fallback CTest (`ALL OFF`) **1/1 passed**, 0 warnings.
