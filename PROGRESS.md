# Development Progress (C++20 Core Engine + Rust App & AI Plugin Foundation)

> Reference: [ARCHITECTURE.md](./ARCHITECTURE.md) | Guardrails: [.agent/rules/nle-guardrails.md](./.agent/rules/nle-guardrails.md)

## Phase 1 Atomic Tasks

- [x] **P1.0**: Architecture docs (`.agent/rules/nle-guardrails.md`, `RULES.md`, `ARCHITECTURE.md`), example plugin manifest (`plugins/openai_compat_video.json`), and initial Cargo Workspace structure.
- [x] **P1.1 (`cpp/nle-engine`)**: Initialized C++20 CMake project (`CMakeLists.txt`), pure C11 ABI header (`include/nle_engine_c_api.h`), modular core engine (`src/media/`, `src/audio/`, `src/processing/`, `src/c_api.cpp`), and unit test suite (`tests/test_engine.cpp`).
  - *Verified*: `ctest --test-dir cpp/nle-engine/build --output-on-failure` passed **1/1** (`nle_engine_unit_tests`, `0.36s`, `FFmpeg enabled: 1`).
- [x] **P1.2 (`crates/nle-engine-ffi`)**: Updated Cargo Workspace (removed legacy `nle-media`/`nle-audio`, added `nle-engine-ffi`), implemented `build.rs` CMake + Ninja bridge, raw C ABI bindings (`src/sys.rs`), Safe RAII Rust wrappers (`NleEngine`, `VideoFrame`, `AudioEngine`, `Lut3D`), and Rust -> C++ FFI integration tests.
  - *Verified*: `cargo test -p nle-engine-ffi` passed **4/4** unit tests (`ffi_engine_decode_cache_and_zero_copy_slice`, `ffi_audio_clock_dsp_and_peaks`, `ffi_lut3d_and_nv12_and_mask`, `ffi_audio_device_lifecycle_and_spsc_guard`).
- [x] **P1.3 (`crates/nle-core`)**: Implemented core timeline data model (`Project`, `Sequence`, `Track`, `Clip`, `ClipKind::{Media, PendingPlaceholder, FailedPlaceholder, Title, Adjustment}`, `AiGenerationMetadata`, `Keyframe`, `TimeTicks`), JSON serialization, `EditCommand` trait, `UndoStack`, and core timeline operations (`AddClip`, `MoveClip`, `SplitClip`, `DeleteClip`, `InsertPlaceholderClip`, `UpdatePlaceholderProgress`, `SwapPlaceholderToMediaCommand`, `MarkPlaceholderFailedCommand`).
  - *Verified*: `cargo test -p nle-core` passed **8/8** unit tests (Phase 1 + Phase 2); `cargo tree -p nle-core` confirms zero GPU/UI/FFI/network dependencies.
- [x] **P1.4 (`crates/nle-plugin`)**: Implemented declarative `PluginManifest` JSON parser, parameter schema validation, template interpolation (`{{api_key}}`, `{{base_url}}`, `{{param.*}}`, `{{job_id}}`), JSONPath response extractor, `CredentialStore` (`OsKeyringStore` + `InMemoryCredentialStore`), `SecretKey` redacting HTTP header builder, and async `AiJobRunner` (`tokio` + `reqwest` with `rustls-tls`, zero OpenSSL).
  - *Verified*: `cargo test -p nle-plugin` passed **7/7** unit tests (including end-to-end Mock provider + Phase 2 PNG/Base64 encoder).
- [x] **P1.5 (`crates/nle-render` + `crates/nle-ui` + `crates/nle-app`)**: Built `eframe` / `egui` (`wgpu` backend) Windows 11 Fluent Dark workspace (`nle-ui`) with multi-track interactive timeline, GPU DAG render planner + WGSL shaders (`nle-render`), Program Monitor uploading C++20 decoded/processed frames to `wgpu` textures, AI Plugin panel (API Key config via `keyring`, dynamic form, live placeholder progress & hot-swap), and `AppController` (`nle-app`).
  - *Verified*: `cargo test -p nle-render` (**5/5**), `cargo test -p nle-ui` (**4/4**), `cargo test -p nle-app` (**4/4**), and `nle-app.exe --headless-smoke` passed (`[PASS] nle-app headless smoke OK (C++20 v0.1.0, plugins=1, preview=640x360)`).
- [x] **P1.6 (Verification & Size Audit)**: Verified full C++/Rust dual-language test suites (`ctest` **1/1**, `cargo check --workspace` exit `0`, `cargo test --workspace` **32/32** across all 6 crates, `cargo tree -i openssl-sys` absent) and audited the Release distributable footprint strictly within `< 400 MB` (`1 MB = 1,048,576 bytes`):

| Component | Artifact Path | Exact Size (Bytes) | Size (MB) | Budget / Status |
| :--- | :--- | ---: | ---: | :--- |
| **Main Binary** (includes statically linked `libnle_engine.a`) | `target/release/nle-app.exe` | 12,421,632 | 11.85 MB | `< 60 MB` (PASS) |
| *— Static C++20 Engine Lib (archived inside `nle-app.exe`)* | *`cpp/nle-engine/build/libnle_engine.a`* | *581,080* | *0.55 MB* | *Linked into `nle-app.exe`* |
| **FFmpeg Runtime DLLs** (`avcodec-61.dll`) | `target/release/avcodec-61.dll` | 66,260,480 | 63.19 MB | — |
| **FFmpeg Runtime DLLs** (`avformat-61.dll`) | `target/release/avformat-61.dll` | 21,862,912 | 20.85 MB | — |
| **FFmpeg Runtime DLLs** (`avutil-59.dll`) | `target/release/avutil-59.dll` | 2,838,528 | 2.71 MB | — |
| **FFmpeg Runtime DLLs** (`swscale-8.dll`) | `target/release/swscale-8.dll` | 705,024 | 0.67 MB | — |
| **FFmpeg Runtime DLLs** (`swresample-5.dll`) | `target/release/swresample-5.dll` | 671,232 | 0.64 MB | — |
| **FFmpeg Runtime Subtotal** (5 required DLLs) | `target/release/*.dll` (matches `.ffmpeg/bin/`) | 92,338,176 | 88.06 MB | `<= 110 MB` (PASS) |
| **Built-in Assets** (`openai_compat_video.json`) | `plugins/*.json` | 2,637 | 0.0025 MB | `< 50 MB` (PASS) |
| **Total Distributable Footprint** | `nle-app.exe` + 5 DLLs + `plugins/*.json` | **104,762,445** | **99.91 MB** | **`< 400 MB` (PASS; 300.09 MB headroom)** |

---

## Phase 2 & Native Media/Audio Integration

- [x] **Native Media & Live Audio Dependencies (`scripts/setup_native_deps.ps1` + `cpp/nle-engine` + `nle-engine-ffi`)**:
  - Reproducible provisioning script (`scripts/setup_native_deps.ps1`) installs optional gitignored FFmpeg `n7.1.5` (`n7.1.5-12-g1fdbca85aa-20260731`) `win64-lgpl-shared` into `.ffmpeg/` and single-header `miniaudio.h` (`v0.11.21`) into `cpp/nle-engine/third_party/miniaudio/`.
  - **FFmpeg (`NLE_HAS_FFMPEG=1`)**: CMake and `crates/nle-engine-ffi/build.rs` auto-detect `.ffmpeg` (honoring `NLE_ENABLE_FFMPEG=OFF` fallback); `MediaEngine::decode_via_ffmpeg` supports D3D11VA hardware decode with clean fallback to software `AVCodecContext` decode and EOF flush draining. Unbundled `avdevice-61.dll` / `avfilter-10.dll` are excluded from `target/release/`.
  - **Live Audio (`NLE_HAS_MINIAUDIO=1`)**: Isolated `miniaudio` TU (`src/audio/audio_device_miniaudio.cpp`) with zero compiler warnings on GCC 15.2.0, lock-free zero-alloc SPSC `data_callback` advancing the atomic Master Audio Clock (`nle_audio_has_miniaudio`, `nle_audio_device_start`, `nle_audio_device_stop`, `nle_audio_device_is_running`), SPSC single-consumer guard, RAII teardown before ring buffer destruction, and `NLE_ERR_UNSUPPORTED` / `NLE_ERR_IO` headless fallback.
- [x] **`nle-core` Phase 2 (Precision Trim, Nested Sequences, Color/Blend & Cubic Bezier)**:
  - Implemented `RippleTrimCommand` (`TrimEdge::{In, Out}`, single/all unlocked tracks), `RollEditCommand`, `SlipEditCommand`, and `SlideEditCommand` with placeholder clip guards, undo/redo, and error handling (`crates/nle-core/src/trim.rs`).
  - Added `NestedSequenceData` / `ClipKind::NestedSequence`, `BlendMode`, `ColorGradeParams`, animated `Transform2D` keyframe tracks (`#[serde(default)]` backwards-compatible with v1 `.proj`), and cubic Bezier `X(u) = t` solver (Newton-Raphson + bisection fallback) in `KeyframeTrack::evaluate`.
- [x] **`nle-render` Phase 2 (WGSL Shaders & Nested/Adjustment DAG)**:
  - Added `BLEND_MODES_WGSL` (`Normal`, `Multiply`, `Screen`, `Overlay`, `Add`), `TRANSITIONS_WGSL` (`CrossDissolve`, `WipeLeft`, `WipeRight`, `SlideLeft`), and `COLOR_WHEELS_WGSL` (Lift/Gamma/Gain, saturation, temperature) in `crates/nle-render/src/shaders.rs`.
  - Added `EvaluatedTransform`, `RenderLayerSource::AdjustmentLayer`, `RenderLayerSource::NestedFrame`, and `build_render_plan_with_project` with nested sequence cycle detection (`RenderError::CycleDetected`).
- [x] **`nle-plugin` Phase 2 (Pure-Rust I2V Frame Capture Encoder)**:
  - Implemented `crates/nle-plugin/src/frame_capture.rs` (`encode_rgba8_to_png_bytes`, `encode_base64`, `encode_rgba8_to_base64_png`, `FrameEncodeError`) with zero new external crates, checked dimension math, RFC 1951 multi-block stored-DEFLATE chunking (`<= 65,535` bytes/block), Adler32, and IEEE CRC32 chunks.
- [x] **`nle-ui` & `nle-app` Phase 2 Wiring**:
  - `nle-ui`: Added `TimelineTool::{RippleTrim, RollEdit, Slip, Slide}`, `AiFrameSlot::{First, Last}`, Clip Inspector (Blend Mode + Lift/Gamma/Gain/Saturation), and I2V First/Last frame capture controls + status badges (`UiSnapshot::{i2v_first_frame_ready, i2v_last_frame_ready}`).
  - `nle-app`: Wired `miniaudio` live device startup with non-fatal headless fallback and `audio.clock_seconds()` sync, Phase 2 trim/inspector `UiCommand` undoable dispatch, `AdjustmentLayer`/`NestedFrame` preview evaluation, and I2V First/Last frame capture & auto-clear lifecycle.

---

## Phase 3: Advanced Grading, Bezier Masks/Tracking, Audio Mixer/DSP & Subtitles

- [x] **P3.1 (`cpp/nle-engine` C++20 Processing, Lock-Free DSP & Subtitle Engine)**:
  - **HSL Secondary & Bezier Masks + Tracker** (`src/processing/color_processing.{hpp,cpp}`): Implemented RGB<->HSL secondary qualification/grading + matte preview (`nle_proc_apply_hsl_secondary_rgba8`), adaptive cubic Bezier mask flattening + separable box-blur feathering + invert (`nle_proc_rasterize_bezier_mask`, `nle_proc_apply_mask_rgba8`), and SAD luminance block-matching planar tracker (`nle_proc_track_patch_rgba8`).
  - **Lock-Free Audio DSP Chain, VU Meters & Multi-Track Mixer** (`src/audio/audio_engine.{hpp,cpp}`): Added lock-free double-buffered 3-band biquad EQ (120Hz Low Shelf, 1kHz Peak, 8kHz High Shelf), dynamic range compressor, noise-gate/expander denoiser, atomic stereo Peak/RMS VU meters (`nle_audio_get_meter_levels`), and constant-power stereo multi-track mixer with Mute/Solo (`nle_audio_mix_tracks`) — zero heap allocations or mutexes in `render_mix`.
  - **Offline Speech-to-Subtitle (`src/processing/subtitle_engine.{hpp,cpp}`)**: Added native `whisper.cpp` C API integration hook (`NLE_HAS_WHISPER`) plus deterministic offline VAD energy speech-segmenter fallback (`nle_subtitle_transcribe_pcm`).
  - *Verified*: C11 header check (`gcc -std=c11 -Wall -Wextra -Wpedantic -Werror`), CTest native build (`FFmpeg=1`, `miniaudio=1`) **1/1 passed**, and isolated fallback build (`FFmpeg=OFF`, `miniaudio=OFF`) **1/1 passed** with 0 warnings.
- [x] **P3.2 (`crates/nle-core` Phase 3 Domain Model & Subtitles)**:
  - Added `HslSecondaryParams`, `BezierMaskVertex`, `BezierMaskData` (with keyframed tracking offset evaluation), `AudioTrackMixerState`, `SubtitleCue`/`SubtitleTrack` (`crates/nle-core/src/subtitles.rs` with full pure-Rust `.srt` parse/export & `.ass` export), and undoable commands (`SetHslSecondaryCommand`, `SetBezierMaskCommand`, `SetTrackAudioMixerCommand`, `ReplaceSubtitlesCommand`).
  - *Verified*: `cargo test -p nle-core` **9/9 passed** (pure Rust, zero new deps).
- [x] **P3.3 (`crates/nle-engine-ffi` & `crates/nle-render` Phase 3 Bindings & Shaders)**:
  - Bound all Phase 3 C ABI endpoints into safe Rust wrappers (`nle-engine-ffi`) and added `HSL_SECONDARY_WGSL`, `BEZIER_MASK_COMPOSITE_WGSL`, and `RenderGraphPlan::active_subtitle` (`nle-render`).
  - *Verified*: `cargo test -p nle-engine-ffi` **5/5 passed**; `cargo test -p nle-render` **6/6 passed**.
- [x] **P3.4 (`crates/nle-ui` & `crates/nle-app` Windows 11 Fluent Phase 3 Panels & Live Wiring)**:
  - Added HSL Secondary & Bezier Mask + `"Track +1 Frame (SAD)"` controls in Clip Inspector, segmented right-panel tabs (`AI Plugins` | `Audio Mixer` with live L/R VU meters & per-track 3-Band EQ/Comp/Denoise | `Subtitles` with Auto Transcribe + `.SRT`/`.ASS` export), Program Monitor vector caption overlay, and timeline audio `.peak` waveform rendering.
  - Wired end-to-end live C++20 HSL/mask preview, SAD tracking keyframes, lock-free DSP chain sync, and offline VAD transcription + `.srt`/`.ass` export in `nle-app`.
  - *Verified*: `cargo test -p nle-ui` **5/5 passed**; `cargo test -p nle-app` **5/5 passed**.
- [x] **P3.5 (Phase 3 Full Verification & `< 400 MB` Size Audit)**:
  - `cargo check --workspace` (0 warnings, exit 0), `cargo test --workspace` (**37/37 passed** across all 6 crates), `target/release/nle-app.exe --headless-smoke` passed.
  - **Updated Release Footprint**: `nle-app.exe` **11.95 MiB** (`12,533,760 B`, +112 KB vs Phase 2) + 5 FFmpeg DLLs **88.06 MiB** (`92,338,176 B`) + built-in assets `2,637 B` = **100.02 MiB (`104,874,573 B`)** — strictly under `< 400 MB` (**~300 MiB headroom**).

---

## Phase 4: Performance Scaling & Plugin Ecosystem (Complete)

- [x] **P4.1 (`cpp/nle-engine` C++20 Proxy Workflow, ONNX Smart Matting & VST3 Audio Host)**:
  - **Proxy Generation (`src/media/media_engine.{hpp,cpp}`)**: Implemented `nle_media_generate_proxy` supporting low-res 1/4-scale proxy generation for smooth 4K/8K timeline scrubbing.
  - **ONNX Smart Matting (`src/processing/matting_engine.{hpp,cpp}`)**: Implemented `nle_matting_has_onnxruntime` + `nle_proc_smart_matte_rgba8` with `NLE_HAS_ONNXRUNTIME` C++ hook and fast perceptual YCbCr+RGB chroma/foreground smart matte fallback.
  - **VST3 Audio Host (`src/audio/vst3_host.{hpp,cpp}`)**: Implemented cross-platform `.vst3` directory scanner (`nle_vst3_scan_directory`), native `LoadLibrary`/`dlopen` `GetPluginFactory` probe, lock-free parameter automation (`nle_vst3_set_param` / `nle_vst3_get_param`), real-time zero-alloc stereo processing (`nle_vst3_process_stereo`), and built-in reference host plugins (`builtin://stereo-widener`, `builtin://warm-tape`).
  - *Verified*: Pure C11 header check (`-Werror`), CTest native (`FFmpeg=1`, `miniaudio=1`) **1/1 passed**, and isolated fallback (`FFmpeg=OFF`, `miniaudio=OFF`) **1/1 passed** with 0 warnings.
- [x] **P4.2 (`crates/nle-core` & `crates/nle-render` 4K/8K VRAM Texture Pool)**:
  - `nle-core`: Added `ProxyResolution`, `ProxyMediaState`, `SmartMatteParams`, `Vst3PluginSlot`, `Project::proxy_playback_enabled`, and undoable commands (`SetProxyMediaCommand`, `SetSmartMatteCommand`, `AddVst3SlotCommand`). Verified **10/10 tests passed** (still 4 pure-Rust deps).
  - `nle-render`: Implemented `crates/nle-render/src/texture_pool.rs` (`GpuTexturePool`, bucketed free-list reuse, VRAM budget cap, LRU eviction under 4K/8K pressure). Verified **7/7 tests passed**.
- [x] **P4.3 (`crates/nle-plugin` On-Demand Model Manager + Sandboxed Script Host & `crates/nle-engine-ffi`)**:
  - `nle-plugin`: Implemented `ModelManager` (`crates/nle-plugin/src/model_manager.rs`, OS user cache dir `%LOCALAPPDATA%\nle-editor\models`, async `reqwest(rustls-tls)` streaming download into `.part` + atomic rename) and gas-metered `ScriptEffectManifest` sandboxed VM (`crates/nle-plugin/src/script_host.rs` + `plugins/effects/vintage_cinema.json`). Verified **8/8 tests passed**.
  - `nle-engine-ffi`: Wrapped all Phase 4 C ABI endpoints (`generate_proxy`, `has_onnxruntime`, `smart_matte_rgba8`, `vst3_scan_directory`, RAII `Vst3Plugin`). Verified **6/6 tests passed**.
- [x] **P4.4 (`crates/nle-ui` & `crates/nle-app` Windows 11 Fluent Phase 4 Controls & Integration)**:
  - Added top toolbar `Proxy 1/4` toggle & live `VRAM Pool` reuse indicator, Clip Inspector `Smart Matte (ONNX/Key)` & `Generate 1/4 Proxy` controls, and 4th right-panel tab `Ecosystem` (On-Demand AI Models, VST3 Audio Host, Sandboxed Script Effects).
  - Wired transparent Proxy resolution switching, per-frame `GpuTexturePool` reuse, C++20 Smart Matting + Script Effect preview evaluation, and async Model Manager polling in `nle-app`. Verified `nle-ui` **5/5** and `nle-app` **6/6**.
- [x] **P4.5 (Final Verification, Guardrail Check & `< 400 MB` Release Size Audit)**:
  - `cargo check --workspace` (0 warnings), `cargo test --workspace` (**42/42 passed** across all 6 crates), `target/release/nle-app.exe --headless-smoke` passed, `nle-core` pure (4 deps), `openssl-sys` absent.
  - **Final Release Footprint**: `nle-app.exe` **12.28 MiB** (`12,873,728 B`, `< 60 MB`) + 5 FFmpeg DLLs **88.06 MiB** (`92,338,176 B`, `<= 110 MB`) + built-in assets `2,979 B` = **100.34 MiB (`105,214,883 B`)** — strictly under `< 400 MB` (**~300 MiB headroom**).

---

## Phase 5: C++20 Core Expansion & Pro MIDI Engine

- [x] **P5.0 (Docs, Guardrails, Native Deps & Classic Apple HIG Dark Theme)**:
  - Align `ARCHITECTURE.md`, `.agent/rules/nle-guardrails.md`, `RULES.md`, and `PROGRESS.md` with Phase 5–6.
  - Refactor `crates/nle-ui/src/theme.rs` to Classic Apple HIG Solid Dark specification (opaque layered dark surfaces, 1px hairline borders, Apple system accent/semantic palette, pro control density; strictly no Liquid Glass / blur).
  - Extend `scripts/setup_native_deps.ps1` to provision MinGW-w64-compatible single-header libraries (`tsf.h`, `stb_image_write.h`, `pocketfft_hdronly.h`) into `cpp/nle-engine/third_party/`.
- [x] **P5.1 (`cpp/nle-engine` Core Eval, FFmpeg Export, PNG/Base64 & Full MIDI Engine)**:
  - Add `src/eval/` (Tempo Map, 960 PPQ Tick <-> 48kHz sample exact conversion, cubic Bezier solver).
  - Extend `src/media/` & `src/processing/` with C++20 `stb_image_write` PNG/Base64 encoding and multi-track video+audio+MIDI FFmpeg muxing export.
  - Implement `src/midi/` (960 PPQ sequencer, SMF `.mid` Format 0/1 parser & writer, note quantizer, built-in metronome, 64-voice PolySynth, optional `TinySoundFont` `.sf2` synthesis, MIDI bounce to PCM/WAV, and zero-bloat `winmm` hardware MIDI I/O via lock-free SPSC queue).
  - Extend `src/audio/vst3_host.{hpp,cpp}` with sample-accurate MIDI Note On/Off & CC event dispatch for VSTi instruments.
  - Expose pure C11 `nle_eval_*`, `nle_midi_*`, `nle_vst3_process_midi_*`, and `nle_media_export_*` APIs in `include/nle_engine_c_api.h`, verify with `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` and CTest.
- [x] **P5.2 (`nle-core`, `nle-engine-ffi`, `nle-ui` Piano Roll & `nle-app` Live MIDI Wiring)**:
  - `nle-core`: Add `MidiNote`, `MidiCcEvent`, `MidiClipData`, `TrackKind::Midi`, `TempoMap`, and undoable commands (`AddMidiNoteCommand`, `MoveResizeMidiNoteCommand`, `DeleteMidiNoteCommand`, `QuantizeMidiClipCommand`, `ImportMidiFileCommand`) with `#[serde(default)]` backwards compatibility.
  - `nle-engine-ffi`: Bind all Phase 5 C++20 eval/MIDI/export APIs with safe RAII wrappers and integration tests.
  - `nle-ui` & `nle-app`: Add monospaced BPM / time-signature / metronome toolbar controls, MIDI track timeline controls (`.mid` import, MIDI input device selector, PolySynth / `.sf2` / VSTi source switcher, Bounce to Audio), interactive Piano Roll (clickable audition keyboard, quantize/snap dropdown, draw/select/move/resize/delete notes, velocity lane), and live C++20 audio engine wiring.

---

## Phase 6: AU Spectral Repair & PS Sparse Tile Engine (3-in-1 Suite — Complete)

- [x] **P6.1 (AU Spectral View, Noise Print Repair & EBU R128 LUFS — C++20 `src/audio/` + `nle-ui` Audio Workspace)**:
  - Implemented `cpp/nle-engine/src/audio/spectral_engine.{hpp,cpp}` using single-header `PocketFFT` (`pocketfft_hdronly.h`, with radix-2 FFT fallback) for STFT spectrogram heatmap RGBA8 rendering (`nle_audio_render_spectrogram_rgba8`), Noise Print capture (`nle_audio_capture_noise_print`), overlap-add spectral subtraction/Wiener denoising (`nle_audio_spectral_denoise`), rectangular time-frequency region attenuation (`nle_audio_spectral_attenuate_region`), and ITU-R BS.1770-4 / EBU R128 Momentary/Short-Term/Integrated LUFS + 4x oversampled True Peak (`nle_audio_measure_loudness`).
  - Wired safe Rust FFI bindings in `nle-engine-ffi` and dedicated `Audio` workspace in `crates/nle-ui/src/studio_views.rs` & `crates/nle-app/src/main.rs`.
- [x] **P6.2 (PS `256x256` CoW Sparse Tile Raster Engine — C++20 `src/raster/` + `[ Photo | Video | Audio ]` Workspaces)**:
  - Implemented `cpp/nle-engine/src/raster/raster_engine.{hpp,cpp}` with `256x256` Copy-on-Write (`std::shared_ptr`) sparse tile layers & sparse 8-bit layer masks, O(tiles) CoW undo/redo snapshots, soft/hard dab-interpolated brush & mask painting, Normal/Multiply/Screen/Overlay/Add blend modes, zero-copy contiguous RGBA8 composite readout, PNG export (`stb_image_write`), and Adobe PSD (`8BPS` v1) read/write.
  - Added Classic Apple HIG Solid Dark top segmented workspace switcher `[ Photo | Video | Audio ]`, interactive `Photo` painting & sparse layer workspace, and zero-copy live composite link from Photo canvas straight into the Video timeline Program Monitor.
- [x] **P6.3 (Phase 5–6 Full Dual-Language Verification, Repackaging & `< 400 MB` Size Audit)**:
  - *Verified*: `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` passed; CTest native (`FFmpeg=1, miniaudio=1, TSF=1, stb=1, PocketFFT=1`) **1/1 passed** with 0 warnings; CTest isolated fallback (`ALL OFF`) **1/1 passed** with 0 warnings; `cargo check --workspace` (0 warnings); `cargo test --workspace` **49/49 passed** (`nle-core` 11/11 pure 4 deps, `nle-engine-ffi` 8/8, `nle-plugin` 8/8, `nle-render` 7/7, `nle-ui` 7/7, `nle-app` 8/8); standalone `dist/EditorHub/EditorHub.exe --headless-smoke` & `EditorHub-0.1.0-win64-Setup.exe` end-to-end extraction smoke test **PASSED**.

| Phase 5–6 Component | Artifact Path | Exact Size (Bytes) | Size (MiB) | Budget / Status |
| :--- | :--- | ---: | ---: | :--- |
| **Main Binary** (includes statically linked `libnle_engine.a`) | `dist/EditorHub/EditorHub.exe` | 13,523,456 | 12.90 MiB | `< 60 MB` (PASS) |
| *— Static C++20 Core Engine Lib (Eval + Media + Audio + MIDI + Spectral + Raster)* | *`cpp/nle-engine/build/libnle_engine.a`* | *1,381,982* | *1.32 MiB* | *Linked into `EditorHub.exe`* |
| **FFmpeg Runtime DLLs** (5 LGPL shared DLLs) | `dist/EditorHub/*.dll` | 92,338,176 | 88.06 MiB | `<= 110 MB` (PASS) |
| **Built-in Assets** (`plugins/*.json`, `effects/*.json`) | `dist/EditorHub/plugins/` | 2,979 | 0.003 MiB | `< 50 MB` (PASS) |
| **Total Unpacked Portable Footprint** | `dist/EditorHub/` | **105,864,611** | **100.96 MiB** | **`< 400 MB` (PASS; ~299 MiB headroom)** |
| **Single-File Windows Setup EXE** | `dist/EditorHub-0.1.0-win64-Setup.exe` | 46,048,104 | 43.91 MiB | Verified E2E |
| **Portable ZIP Archive** | `dist/EditorHub-0.1.0-win64-portable.zip` | 44,943,880 | 42.86 MiB | Verified |

## v1.0.1 Release — Home Hub Launch Screen & Standard Win32 GUI Setup Wizard

- [x] **Home Hub Launch Screen (`AppScreen::Home` + `[ Video | Audio | Picture ]` Workspace Navigation)**:
  - Added `WorkspaceMode::{Video, Audio, Picture}`, `FileDropRoute` / `route_file_extension`, `RecentProjectEntry`, `RecentProjectsList`, and `Project.primary_workspace` in `crates/nle-core/src/model.rs` (zero new dependencies; `nle-core` remains strictly 4 deps).
  - Implemented `crates/nle-ui/src/home.rs` strictly adhering to Classic Apple HIG Solid Dark (opaque dark surfaces + 1px hairline borders, zero Liquid Glass/blur/glow): top bar (`EditorHub` + version badge, `Open Project (.proj)`, `AI Plugins & API Key` keyring modal), 3 equal-width launcher cards (**Video**, **Audio & MIDI**, **Picture**) with vector geometric icons, preset dropdowns, primary & import buttons, OS file drag-and-drop routing, and Recent Projects list with empty-state `"Create Demo Project"`.
  - Updated `crates/nle-ui/src/workspace.rs` top-left bar with compact **`Home`** button + **`[ Video | Audio | Picture ]`** segmented switcher preserving all in-memory project state across transitions.
  - Updated `crates/nle-app/src/main.rs` to launch into `AppScreen::Home` by default with **lazy idle activation** (zero timeline decode/playback polling while on Home Hub), `%LOCALAPPDATA%\EditorHub\recent_projects.json` persistence (zero API keys stored), smart file-extension drag-drop routing, and `Home -> Video -> Audio -> Picture -> Home` verification in `--headless-smoke`.
- [x] **Standard Native Win32 Graphical Installation Wizard (`scripts/sfx_installer.cpp` + `scripts/package_windows.ps1`)**:
  - Upgraded `scripts/sfx_installer.cpp` from a silent SFX stub into a 3-page native Win32 GUI Setup Wizard (`CreateWindowExW` + `PROGRESS_CLASSW` + `SHBrowseForFolderW` folder picker, compiled cleanly with MinGW-w64 GCC 15 `-Wall -Wextra` and zero external dependencies):
    - **Page 1 (Options)**: Destination folder input (default `%LOCALAPPDATA%\EditorHub`) + `Browse...`, Desktop & Start Menu/Uninstall checkboxes, `Install` / `Cancel`.
    - **Page 2 (Installing)**: Background `std::thread` extraction with live status text & native Win32 progress bar.
    - **Page 3 (Complete)**: Installation summary + optional `[x] Launch EditorHub now` checkbox + `Finish`.
  - Preserved silent/CI mode (`--silent` / `--install-dir <dir> --no-launch`) for automated packaging E2E verification.
- [x] **Verification & Repackaged Footprint (`v1.0.1`)**:
  - *Verified*: CTest **1/1 passed**; `cargo check --workspace --tests` (0 warnings); `cargo test --workspace` **52/52 passed** (`nle-core` 12/12, `nle-engine-ffi` 8/8, `nle-plugin` 8/8, `nle-render` 7/7, `nle-ui` 8/8, `nle-app` 9/9); Debug & isolated-PATH Release `--headless-smoke` (`Home->Video->Audio->Picture->Home`, `C++20 v1.0.1`) **PASSED**; `EditorHub-1.0.1-win64-Setup.exe` E2E extraction + smoke test **PASSED**.
  - Unpacked portable footprint: **101.29 MiB** (`< 400 MB`, ~298.7 MiB headroom); `EditorHub-1.0.1-win64-Setup.exe`: **44.08 MiB** (`SHA256: cde75cf922c9f92e664e8ab24e473d61d479c2b1d7f7e89a5a13603294ef3b24`); `EditorHub-1.0.1-win64-portable.zip`: **42.99 MiB** (`SHA256: 8dbb4cd5cc56b26ad8c389abf1c660565633b59117070cd69457f09dcb8364f3`).

## Post-v1.0.1 — Pro Solid Dark UI Polish, C++20 Pixel-Pipeline Sink & Dual-Agent Hub (`gilbarbara/agent-hub-mcp`)

- [x] **Pro Solid Dark UI Visual Polish (`crates/nle-ui` + `crates/nle-app`)**:
  - Rebuilt `theme.rs` with strict neutral luminance ladder (`#111113` canvas / `#19191C` panels / `#242428` elevated / `#2E2E34` hover / `#2A2A30` 1px hairlines), system font loader (`Segoe UI` + `SimHei` + `Cascadia Mono/Consolas`), strict typography scale, and `4px/8px` grid (`38px` toolbar, `26px` control height).
  - Created `crates/nle-ui/src/icons.rs` (38 unified 1.5px vector wireframe icons, zero emojis) and `crates/nle-ui/src/widgets.rs` (`ghost_icon_button`, `segmented_control`, `inspector_slider` with double-click reset, restrained single primary CTA per view), removing nested double-border frames across `home.rs`, `workspace.rs`, `studio_views.rs`, and `piano_roll.rs`.
  - Added `--screen <home|video|audio|picture>` direct-launch flag in `crates/nle-app/src/main.rs`.
- [x] **C++20 Core Engine Pixel-Pipeline Sink (`cpp/nle-engine/src/processing/color_processing.{hpp,cpp}` + `nle-engine-ffi` + `nle-app`)**:
  - Sunk primary Lift/Gamma/Gain + BT.709 saturation + temperature + opacity grading (`nle_apply_color_grade_rgba8`) and scaled Picture-over-Video RGBA8 alpha-over compositing (`nle_composite_overlay_rgba8`) into C++20 with pure C11 ABI (`NleColorGradeParams`) and safe Rust FFI wrappers, eliminating the last remaining per-pixel preview loops in `nle-app`.
  - *Verified*: `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` **PASSED**; CTest **1/1 passed** (`1.46s`); `cargo check --workspace --tests` (0 warnings); `cargo test --workspace` **53/53 passed**; `--headless-smoke` **PASSED**.
- [x] **Dual-Agent Collaboration via `gilbarbara/agent-hub-mcp@0.4.0`**:
  - Installed `agent-hub-mcp@0.4.0` globally, configured shared persistent `FileStorage` (`AGENT_HUB_DATA_DIR=C:\Users\Administrator\.agent-hub`) + Streamable HTTP server (`http://127.0.0.1:3737/mcp`, `scripts/start_agent_hub.ps1`) for both Antigravity (`mcp_config.json`) and Cursor (`d:\editorhub-cursor\.cursor\mcp.json`).
  - Created isolated Cursor worktree `d:\editorhub-cursor` (`feat/cursor-collab`) with NTFS junctions for `.ffmpeg` and `cpp\nle-engine\third_party`, documented protocol in `docs/AGENT_HUB_PROTOCOL.md`, registered `antigravity-lead`, and delegated `EH-COLLAB-001` (`EH-AUDIT-001`, `EH-ECO-001`, `EH-CI-001`) to `cursor-partner`.

## Autonomous Self-Prompting Specs Index (`specs/`)

- [x] **S01** ([specs/S01_cpp_raster_image_and_audio_wav_io.md](specs/S01_cpp_raster_image_and_audio_wav_io.md)) — `antigravity-lead`: Added C++20 `stb_image.h` real PNG/JPG/BMP raster import (`nle_raster_has_stb_image`, `nle_raster_import_image`), CoW sparse tile layer Brightness/Contrast/Saturation adjust (`nle_raster_adjust_layer_color` + Picture workspace controls), and pure C++20 PCM16/PCM24/IEEE-float32 WAV decoder (`nle_audio_decode_wav_file`) wired directly into Audio Spectral Repair & LUFS.
- [x] **S02** ([specs/S02_real_timeline_export_midi_cc_and_snap.md](specs/S02_real_timeline_export_midi_cc_and_snap.md)) — `antigravity-lead`: Upgraded FFmpeg `.mkv` export to evaluate real sequence frames (`evaluate_preview_frame`) + mixed unmuted MIDI tracks, added real-time MIDI CC (`0xB0`) & Pitch Bend (`0xE0`) playback dispatch (`MidiEngine::send_realtime_event`), and implemented magnetic timeline snapping (`S` hotkey, `compute_snapped_start`, live `1px` `#0A84FF` vertical guide line).
  - *S01+S02 Verified*: `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` **PASSED**; native CTest (`FFmpeg=1, miniaudio=1, TSF=1, stb_image=1, stb_image_write=1, PocketFFT=1`) **1/1 passed** (0 warnings); isolated fallback CTest (`ALL OFF`) **1/1 passed** (`1.21s`, 0 warnings); `cargo check --workspace --tests` (0 warnings); `cargo test --workspace` **54/54 passed** (`nle-core` 12/12, `nle-engine-ffi` 8/8, `nle-plugin` 8/8, `nle-render` 7/7, `nle-ui` 9/9, `nle-app` 10/10); Debug `--headless-smoke` **PASSED**.
- [x] **S03** ([specs/S03_cursor_audit_ecosystem_ci.md](specs/S03_cursor_audit_ecosystem_ci.md)) — `cursor-partner` (`feat/cursor-collab` `4ecc081`, merged in `51e8428`): Delivered redline audit ([docs/AUDIT_REPORT.md](docs/AUDIT_REPORT.md)), standalone boundary integration tests (`api_key_isolation.rs`, `abi_null_bounds.rs`, `ecosystem_boundary.rs`), 2 curated AI manifests (`kling_motion_video.json`, `luma_ray_video.json`), 1 script effect (`noir_halation.json`), 3 curated 3D `.cube` LUTs (`assets/luts/`, `398,220 B`), and Windows MinGW-w64 CI (`.github/workflows/ci.yml`). All 3 non-redline audit observations (`MidiEngine::open_input_device` mutex re-entrancy, `InMemoryCredentialStore` redacting `Debug`, `nv12_to_rgba8_bt709` `uv_stride`/`size_t` guard) remediated immediately on `main`.
- [x] **S04** ([specs/S04_release_packaging_and_footprint_audit.md](specs/S04_release_packaging_and_footprint_audit.md)) — `antigravity-lead`: Full verification gate (`gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` PASS, native CTest `1/1` PASS `1.34s`, isolated fallback CTest `1/1` PASS `0.94s`, `cargo test --workspace` **54/54** PASS, `nle-core` strictly 4 deps, `openssl-sys` absent, isolated-PATH Release `--headless-smoke` PASS on both portable folder & `Setup.exe` E2E extraction) and `< 400 MB` Windows dual-package audit:

| S04 Release Component | Artifact Path | Exact Size (Bytes) | Size (MiB) | Budget / Status |
| :--- | :--- | ---: | ---: | :--- |
| **Main Binary** (includes statically linked `libnle_engine.a`) | `dist/EditorHub/EditorHub.exe` | 14,053,376 | 13.40 MiB | `< 60 MB` (PASS) |
| *— Static C++20 Engine Lib* | *`cpp/nle-engine/build/libnle_engine.a`* | *1,555,390* | *1.48 MiB* | *Linked into `EditorHub.exe`* |
| **FFmpeg Runtime DLLs** (5 LGPL shared DLLs) | `dist/EditorHub/*.dll` | 92,338,176 | 88.06 MiB | `<= 110 MB` (PASS) |
| **Built-in Assets** (`plugins/*.json`, `effects/*.json`) | `dist/EditorHub/plugins/` | 2,979 | 0.003 MiB | `< 50 MB` (PASS) |
| **Total Unpacked Portable Footprint** | `dist/EditorHub/` | **106,394,531** | **101.47 MiB** | **`< 400 MB` (PASS; ~298.53 MiB headroom)** |
| **Single-File Windows Setup EXE** (`SHA256: d8d37dd6...ddf33b`) | `dist/EditorHub-1.0.1-win64-Setup.exe` | 46,335,777 | 44.19 MiB | E2E Isolated Smoke PASS |
| **Portable ZIP Archive** (`SHA256: f0288e6b...da133e2`) | `dist/EditorHub-1.0.1-win64-portable.zip` | 45,192,641 | 43.10 MiB | Isolated Smoke PASS |

- [x] **S05** ([specs/S05_audio_wav_export_and_piano_roll_cc_lane.md](specs/S05_audio_wav_export_and_piano_roll_cc_lane.md)) — `antigravity-lead`: Implemented pure C++20 RIFF WAVE 16-bit PCM exporter (`nle_audio_export_wav_file`), safe Rust FFI (`export_wav_file`), Audio workspace `Import WAV` / `Export WAV` controls, undoable `nle-core` MIDI CC commands (`UpsertMidiCcEventCommand`, `DeleteMidiCcEventCommand`), and interactive Piano Roll automation lane (`VEL | CC1 Mod | CC7 Vol | CC10 Pan | CC64 Sus`).
  - *S05 Verified*: `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` **PASSED**; native CTest **1/1 passed** (`1.39s`, 0 warnings); `cargo check --workspace --tests` (0 warnings); `cargo test --workspace` **56/56 passed**; `--headless-smoke` **PASSED**.
- [x] **S06** ([specs/S06_picture_selection_fill_and_cow_layer_ops.md](specs/S06_picture_selection_fill_and_cow_layer_ops.md)) — `antigravity-lead`: Implemented C++20 CoW sparse raster layer reorder (`nle_raster_move_layer`), `O(tile_ptrs)` layer duplication (`nle_raster_duplicate_layer`), and rectangular selection fill/clear (`nle_raster_fill_rect`, preserving sparsity on `a == 0`); bound safe Rust FFI and added Picture workspace `Select` marquee tool, `Fill Sel`/`Clear Sel`, `Import Image`, and per-layer `Dup`/`Up`/`Down` controls.
  - *S06 Verified*: `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` **PASSED**; native CTest **1/1 passed** (`1.37s`, 0 warnings); isolated fallback CTest (`ALL OFF`) **1/1 passed** (`1.21s`, 0 warnings); `cargo check --workspace --tests` (0 warnings); `cargo test --workspace` **57/57 passed**; `--headless-smoke` **PASSED**.
- [x] **S07** ([specs/S07_wave2_readme_verification_and_release_audit.md](specs/S07_wave2_readme_verification_and_release_audit.md)) — `antigravity-lead`: Updated user-facing `README.md` (`S` Magnetic Snap shortcut, Audio WAV I/O, Piano Roll CC automation, Picture Marquee selection & CoW layer ops), passed full verification matrix (`gcc -std=c11 -Wall -Wextra -Wpedantic -Werror`, native CTest `1/1`, isolated fallback CTest `1/1`, `cargo test --workspace` **57/57**, `nle-core` strictly 4 deps, `openssl-sys` absent, isolated-PATH Release `--headless-smoke` on both portable & `Setup.exe`), and verified `< 400 MB` Wave-2 footprint:

| S07 Wave-2 Release Component | Artifact Path | Exact Size (Bytes) | Size (MiB) | Budget / Status |
| :--- | :--- | ---: | ---: | :--- |
| **Main Binary** (includes statically linked `libnle_engine.a`) | `dist/EditorHub/EditorHub.exe` | 14,098,432 | 13.45 MiB | `< 60 MB` (PASS) |
| *— Static C++20 Engine Lib* | *`cpp/nle-engine/build/libnle_engine.a`* | *1,566,962* | *1.49 MiB* | *Linked into `EditorHub.exe`* |
| **FFmpeg Runtime DLLs** (5 LGPL shared DLLs) | `dist/EditorHub/*.dll` | 92,338,176 | 88.06 MiB | `<= 110 MB` (PASS) |
| **Built-in Assets** (`plugins/*.json`, `effects/*.json`) | `dist/EditorHub/plugins/` | 2,979 | 0.003 MiB | `< 50 MB` (PASS) |
| **Total Unpacked Portable Footprint** | `dist/EditorHub/` | **106,439,587** | **101.51 MiB** | **`< 400 MB` (PASS; ~298.49 MiB headroom)** |
| **Single-File Windows Setup EXE** (`SHA256: d2bf85b3...eeed22f`) | `dist/EditorHub-1.0.1-win64-Setup.exe` | 46,352,889 | 44.21 MiB | E2E Isolated Smoke PASS |
| **Portable ZIP Archive** (`SHA256: 27523204...8d08f93`) | `dist/EditorHub-1.0.1-win64-portable.zip` | 45,209,753 | 43.12 MiB | Isolated Smoke PASS |

- [x] **S08** ([specs/S08_live_3d_lut_browser_and_packaging.md](specs/S08_live_3d_lut_browser_and_packaging.md)) — `antigravity-lead`: Added automatic `assets/luts/*.cube` discovery, interactive toolbar 3D LUT preset picker (`SelectLutPreset`), live C++20 `Lut3D` hot-swap in Video preview, and `assets/luts/*.cube` bundling in `scripts/package_windows.ps1`.
  - *S08 Verified*: `cargo check --workspace --tests` (0 warnings); `cargo test --workspace` **58/58 passed** (`nle-app` 13/13 incl. `s08_cube_lut_discovery_selection_and_live_preview_apply`); `--headless-smoke` **PASSED**.
- [x] **S09** ([specs/S09_cursor_s08_lut_tests_and_release_audit.md](specs/S09_cursor_s08_lut_tests_and_release_audit.md)) — `cursor-partner` (`feat/cursor-collab` `ebe3338`, fast-forward merged into `main`): Delivered regression tests (`lut_assets_validation.rs` 3/3, `ecosystem_assets_validation.rs` 3/3) verifying all 3 remediated audit observations (`MidiEngine` mutex re-entrancy, `InMemoryCredentialStore` redacted `Debug`, `nv12_to_rgba8` `uv_stride` guard) plus every packaged `.cube` LUT, AI plugin manifest, and script effect, and appended the verification addendum to [docs/AUDIT_REPORT.md](docs/AUDIT_REPORT.md).
  - *Full Integrated Gate (`S01`–`S09`)*: `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` **PASS**; native CTest `1/1` (`1.26s`); isolated fallback CTest `1/1` (`1.21s`); `cargo test --workspace` **74/74 passed** (58 unit + 16 boundary/regression integration tests); isolated-PATH Release `--headless-smoke` (`plugins=3, preview=640x360`) **PASS** on both portable folder & `Setup.exe`.
  - *Integrated `< 400 MB` Windows Dual-Package Footprint*: `EditorHub.exe` `13.48 MiB` (`14,134,784 B`) + 5 FFmpeg DLLs `88.06 MiB` (`92,338,176 B`) + 3 AI manifests & 2 script effects `9,380 B` + 3 curated `.cube` LUTs `412,974 B` (`0.39 MiB`) = **`101.94 MiB` (`106,895,314 B`, ~298 MiB headroom)**; `EditorHub-1.0.1-win64-Setup.exe` `44.26 MiB` (`SHA256: 25d744b7...45a6830`); `EditorHub-1.0.1-win64-portable.zip` `43.17 MiB` (`SHA256: 245476f0...6914c89f`).

## Wave-3: Media Encoder Batch Transcoding Queue, Presets & Watch Folders (`specs/S10`–`S13`)

- [x] **S10** ([specs/S10_cpp_encoder_engine_and_c11_abi.md](specs/S10_cpp_encoder_engine_and_c11_abi.md)) — `antigravity-lead`: Implemented C++20 `src/encoder/encoder_engine.{hpp,cpp}` (`std::jthread` worker pool `1..4`, LGPL-safe HW-first encoder capability prober & runtime `avcodec_open2` fallback, aspect-aware scaling, 3D `.cube` LUT + watermark + `HH:MM:SS:FF` timecode burn-in, MP4/MOV/MKV/WebM/GIF/PNG-seq/24-bit WAV/AAC/FLAC/Opus output, lock-free atomic telemetry) and pure C11 `nle_encoder_*` ABI.
  - *S10 Verified*: `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` **PASS**; native CTest (`FFmpeg=1`, real MP4 encode -> `nle_media_probe` verified `320x180`, 24-bit WAV, cancel & invalid-arg guards) **1/1 passed** (`1.87s`, 0 warnings); isolated fallback CTest (`ALL OFF`) **1/1 passed** (`1.00s`, 0 warnings).
- [x] **S11** ([specs/S11_cursor_encoder_presets_and_boundary_tests.md](specs/S11_cursor_encoder_presets_and_boundary_tests.md)) — `cursor-partner` (`feat/cursor-collab` `eb7b277`, merged into `main`): Delivered all 10 built-in declarative JSON presets under `presets/encoder/` (`h264_1080p_hq`, `h264_4k_web`, `vertical_9x16_short`, `prores_422_proxy`, `webm_vp9_web`, `animated_gif`, `png_image_sequence`, `wav_48k_24bit_master`, `aac_256k`, `flac_lossless`) plus standalone schema & malformed-input tests (`crates/nle-core/tests/encoder_presets_schema.rs`, `16/16` passed).
- [x] **S12** ([specs/S12_encoder_ffi_watch_folders_and_ui.md](specs/S12_encoder_ffi_watch_folders_and_ui.md)) — `antigravity-lead`: Implemented pure-Rust `EncoderPreset`/`WatchFolderConfig`/`WorkspaceMode::Encoder` (`nle-core` remains strictly 4 deps), safe Rust RAII `EncoderQueue` & `probe_encoder_capabilities` (`nle-engine-ffi`), Home Hub 4th `Encoder` card, `[ Video | Audio | Picture | Encoder ]` switcher, persistent top-bar `Queue: X/Y · ZZ%` badge, `Send to Encoder` studio triggers in Video/Audio/Picture, Classic Apple HIG Solid Dark `encoder_view.rs` (searchable preset browser, custom JSON preset saver, Watch Folder manager, multi-output `+ Output` fan-out, monospaced telemetry, `HW/SW` codec badge), and 2-second file-size-stability Watch Folder auto-enqueuer with `Source/` move-on-complete.
  - *S12 Verified*: `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` **PASS**; native CTest **1/1 passed** (`1.77s`, 0 warnings); `cargo check --workspace --tests` (0 warnings); `cargo test --workspace` **79/79 passed** (`nle-app` 14/14 incl. `s12_encoder_send_timeline_fanout_and_watch_folder_end_to_end`, `nle-core` 16/16, `nle-engine-ffi` 17/17, `nle-plugin` 15/15, `nle-render` 7/7, `nle-ui` 10/10 incl. `s12_encoder_workspace_and_home_card_emit_commands`); `--headless-smoke` (`Home->Video->Audio->Picture->Encoder->Home, plugins=3, presets=10`) **PASS**; `nle-core` strictly 4 deps; `openssl-sys` absent.
- [x] **S13** ([specs/S13_encoder_packaging_and_final_audit.md](specs/S13_encoder_packaging_and_final_audit.md)) — `antigravity-lead`: Bundled `presets/encoder/*.json` (10 presets) in `scripts/package_windows.ps1`, updated user-facing `README.md` with the 4th `Encoder` workspace & `Send to Encoder` / Watch Folder workflow, passed full dual-language verification gate (`gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` PASS, native CTest `1/1` `1.77s`, isolated fallback CTest `1/1` `1.22s`, `cargo test --workspace` **79/79** 0 warnings, `nle-core` strictly 4 deps, `openssl-sys` absent, isolated-PATH Release `--headless-smoke` PASS on both portable folder & extracted `Setup.exe`), and verified `< 400 MB` Wave-3 Windows dual-package footprint:

| S13 Wave-3 Release Component | Artifact Path | Exact Size (Bytes) | Size (MiB) | Budget / Status |
| :--- | :--- | ---: | ---: | :--- |
| **Main Binary** (includes statically linked `libnle_engine.a`) | `dist/EditorHub/EditorHub.exe` | 14,437,888 | 13.77 MiB | `< 60 MB` (PASS) |
| **FFmpeg Runtime DLLs** (5 LGPL shared DLLs) | `dist/EditorHub/*.dll` | 92,338,176 | 88.06 MiB | `<= 110 MB` (PASS) |
| **Built-in Plugins & Effects** (3 AI manifests + 2 script effects) | `dist/EditorHub/plugins/` | 9,380 | 0.009 MiB | `< 50 MB` (PASS) |
| **Curated 3D LUTs** (3 `.cube` presets) | `dist/EditorHub/assets/luts/` | 412,974 | 0.39 MiB | `< 50 MB` (PASS) |
| **Media Encoder Presets** (10 declarative `.json` presets) | `dist/EditorHub/presets/encoder/` | 5,746 | 0.005 MiB | `< 50 MB` (PASS) |
| **Total Unpacked Portable Footprint** | `dist/EditorHub/` | **107,204,164** | **102.24 MiB** | **`< 400 MB` (PASS; ~297.76 MiB headroom)** |
| **Single-File Windows Setup EXE** (`SHA256: 65d0a831...8850fc`) | `dist/EditorHub-1.0.1-win64-Setup.exe` | 46,548,121 | 44.39 MiB | E2E Isolated Smoke PASS |
| **Portable ZIP Archive** (`SHA256: 261234d7...bed35c`) | `dist/EditorHub-1.0.1-win64-portable.zip` | 45,405,305 | 43.30 MiB | Isolated Smoke PASS |

## Wave-4: Dual-Agent Parallel Hardening & UX Polish (`specs/CURSOR_01`–`CURSOR_04` + `S14`)

- [x] **CURSOR_01** ([specs/CURSOR_01_media_encoder.md](specs/CURSOR_01_media_encoder.md)) — `cursor-partner` (`fe3c724`, merged): Delivered C++20 `WatchFolderPoller` + `FanOutBatch` (`src/encoder/`), 8 additional broadcast/proxy presets (18 total in `presets/encoder/`), updated `encoder_presets_schema.rs`, and standalone `nle_encoder_batch_tests` CTest.
- [x] **CURSOR_02** ([specs/CURSOR_02_spectral_and_loudness.md](specs/CURSOR_02_spectral_and_loudness.md)) — `cursor-partner` (`be93ede`, merged): Delivered C++20 `PocketFFT` COLA Wiener `SpectralProcessor` & ITU-R BS.1770-4 / EBU R128 reference loudness meter (`src/audio/spectral_processor.{hpp,cpp}`) + `nle_spectral_processor_tests` CTest (`SNR +10.24 dB`, `LUFS -19.983`, `True Peak +0.743 dBTP`).
- [x] **CURSOR_03** ([specs/CURSOR_03_security_realtime_audit_and_fuzz.md](specs/CURSOR_03_security_realtime_audit_and_fuzz.md)) — `cursor-partner` (`1638c45`, merged): Delivered Wave-3 four-redline audit addendum ([docs/AUDIT_REPORT.md](docs/AUDIT_REPORT.md), 0 REDLINE; 1 MEDIUM `EncoderQueue::submit_frames` `size_t` overflow guard remediated on `main`), 500-step Undo/Redo fuzz (`edge_cases_core.rs`), malformed `.cube`/`.mid`/`nle_encoder_*` stress (`edge_cases_ffi.rs`), and 4K/8K `GpuTexturePool` VRAM extreme cap test (`edge_cases_vram.rs`).
- [x] **CURSOR_04** ([specs/CURSOR_04_ci_release_and_presets.md](specs/CURSOR_04_ci_release_and_presets.md)) — `cursor-partner` (`0a8786e`, merged): Upgraded `.github/workflows/ci.yml` + added `.github/workflows/release.yml` (`< 400 MB` gate & automated Release upload), added 4 curated AI Video/Image/Audio manifests (7 total in `plugins/`), 10 lightweight `9^3` `.cube` LUTs (13 total in `assets/luts/`, `595 KB < 1 MiB`), and validation tests.
- [x] **CURSOR-I18N-ZH & Frameless Responsive UI Polish** — `cursor-partner` (`c48a09a`, merged) + `antigravity-lead`:
  - Audited and integrated Simplified Chinese default UI (`crates/nle-ui/src/i18n.rs`, live `中文 / EN` toggle, `%APPDATA%\EditorHub\ui_locale.json` persistence) and zero-bloat system CJK font loader (`crates/nle-ui/src/fonts.rs`, no embedded CJK font bytes).
  - Removed thick black native OS title bar (`with_decorations(false)` + custom frameless title-bar drag, 8-edge resize grips, and native-style Minimize/Maximize/Close controls), removed top-right sidebar toggle pills, hid side panels by default on startup (openable via `View` menu, closeable via `×`), and made all inner panel cards/inputs scale fluidly with outer panel width.
  - *Full Integrated Gate*: `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` **PASS**; CTest **3/3 PASSED** (`8.44s`); `cargo test --workspace` **95/95 PASSED** (0 warnings); `--headless-smoke` (`plugins=7, presets=18, preview=640x360`) **PASS**.
- [x] **S14** (Main-Line Parallel UX Polish) — `antigravity-lead`: Added global keyboard shortcuts (`Ctrl+0` Home Hub, `Ctrl+1..4` Video/Audio/Picture/Encoder, context-aware `Ctrl+Shift+M` Send to Encoder, updated Shortcuts modal), added Classic Apple HIG Solid Dark selected-preset technical spec card in `crates/nle-ui/src/encoder_view.rs`, and added `s14_global_workspace_and_send_to_encoder_shortcuts_emit_commands` headless egui test.
  - *S14 Verified*: `cargo test --workspace` **80/80 passed** (0 warnings; `nle-ui` 11/11); `--headless-smoke` **PASS**; zero overlap with `CURSOR_01`–`CURSOR_04` whitelists.
- [x] **S15** (Global Settings System & Atomic Persistence) — `antigravity-lead`:
  - `crates/nle-core/src/settings.rs`: Added pure-Rust `AppSettings` (7 groups: General, Audio & MIDI, Performance & Cache, AI & Plugins non-secret overrides, Encoder & Export, Shortcuts with conflict detection & reset, plus validation/sanitization & restart-required diffing; `#[serde(default)]` backwards compatibility; **zero** API keys/secrets in struct or serialized JSON; `nle-core` remains strictly 4 deps).
  - `crates/nle-render/src/texture_pool.rs`: Added live `GpuTexturePool::set_budget_bytes()` with immediate LRU eviction.
  - `crates/nle-ui/src/settings_view.rs` + `icons.rs` + `i18n.rs` + `home.rs` + `workspace.rs`: Built Classic Apple HIG Solid Dark 2-pane Settings modal (`180px` `#161618` left nav + `1px` `#2A2A30` divider + `#1C1C1E` right form, zero Liquid Glass, monospaced numeric readouts, 75+ bilingual ZH/EN keys, global `Ctrl+,`/`Cmd+,` toggle & `Esc` close, unified `Icon::Settings` gear button on Home Hub and all workspaces, live shortcut chord recorder with conflict highlight, two-step cache clear confirmation, OS keyring-only API key manager with green/red test indicator, read-only C++20 HW/SW encoder capability pills, and one-click Diagnostics clipboard copy).
  - `crates/nle-app/src/settings_store.rs` + `main.rs`: Implemented atomic `.json.tmp` -> rename persistence at `%APPDATA%\EditorHub\settings.json` with automatic `.json.bak` recovery on corrupt JSON, startup auto-reopen option, non-blocking live `ApplySettings` wiring (VRAM budget, encoder concurrency, recent cap, locale, metronome gain, MIDI input, SoundFont, auto-save timer), 440Hz stereo audio test tone, real cache disk usage & cleanup, and OS config folder launcher.
  - *S15 Verified*: `cargo check --workspace` (0 warnings); `cargo test --workspace` **102/102 PASSED** (`nle-core` 22/22, `nle-engine-ffi` 21/21, `nle-plugin` 16/16, `nle-render` 8/8, `nle-ui` 19/19, `nle-app` 16/16); `--headless-smoke` (`Home->Video->Audio->Picture->Encoder->Home, C++20 v1.0.1, plugins=7, presets=18, preview=640x360`) **PASS**; `nle-core` strictly 4 deps; `openssl-sys` absent.
- [x] **S16** ([specs/S16_adobe_interop.md](specs/S16_adobe_interop.md)) — `antigravity-lead`: Built the C++20 **Adobe Creative Suite Bidirectional Interop Engine** (`cpp/nle-engine/src/interop/`) with gitignored lightweight `pugixml` & `miniz` (`scripts/setup_native_deps.ps1` + conditional `NLE_ENABLE_PUGIXML`/`NLE_ENABLE_MINIZ` in `CMakeLists.txt`):
  - **Photoshop (`.psd`)**: `psd_codec.{hpp,cpp}` — 8BPS v1 RGB 8-bit/16-bit import (Raw/RLE/ZIP/ZIP+Pred, per-layer blend modes/opacity/visibility/group dividers/sparse layer masks channel `-2`, graceful smart-object/adjustment-layer downgrade warnings) directly into `256x256` CoW sparse tiles; RLE PackBits export with mandatory flattened Composite Image Data for native PS/PR/Explorer previews.
  - **Premiere Pro (`FCP7 XML v4`, `CMX 3600 .edl`, `.prproj`)**: `fcp7_xml.{hpp,cpp}` bidirectional exact `TimeTicks (600_000/s)` <-> `timebase`/`ntsc` multi-track video/audio + opacity/motion keyframes + Cross Dissolve + markers + `file://localhost/...` URLs; `edl_codec.{hpp,cpp}` bidirectional cuts & dissolves; `prproj_importer.{hpp,cpp}` Gzip-inflated best-effort read-only importer summarizing unsupported proprietary effects into `InteropReport` (never exports `.prproj`).
  - **Audition (`.sesx` + BWF `.wav`)**: `sesx_codec.{hpp,cpp}` bidirectional UTF-8 `<sesx>` multitrack XML (mute/solo, sample offsets, source in/out, gain dB, fades, markers) plus 24-bit Broadcast Wave Format `.wav` with 602-byte `bext` timecode chunk.
  - **Media Encoder (`.epr`)**: `epr_importer.{hpp,cpp}` read-only XML preset parser converting to EditorHub `EncoderPreset` JSON mapped via `nle_encoder_probe_capabilities()` to local LGPL-safe HW/SW encoders with fallback warnings.
  - **Pure C11 ABI + Rust & UI Integration**: Added 12 `nle_interop_*` C11 endpoints, safe Rust FFI (`crates/nle-engine-ffi/src/interop.rs`), pure-Rust `InteropTimeline`/`InteropAudioSession`/`ImportInteropSequenceCommand` & Home Hub drop routing (`.psd`/`.xml`/`.prproj`/`.edl`/`.sesx`/`.epr`) in `nle-core` (strictly 4 deps), `File -> Import Adobe File / Export for Adobe...` menus + Classic Solid Dark bilingual Compatibility Report card in `nle-ui`/`nle-app`.
  - *S16 Verified*: `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` **PASS**; native CTest **4/4 PASSED** (0 warnings, `nle_interop_tests` PSD 3-layer `max_diff=1`, FCP7 XML zero-drift, EDL, Gzip `.prproj`, `.sesx`+BWF, `.epr`, malformed fault-tolerance); isolated ALL-OFF fallback CTest **4/4 PASSED** (0 warnings); `cargo check --workspace --tests` (0 warnings); `cargo test --workspace` **107/107 PASSED** (`nle-core` 24, `nle-engine-ffi` 22, `nle-plugin` 16, `nle-render` 8, `nle-ui` 20, `nle-app` 17); `--headless-smoke` **PASS**; `nle-core` strictly 4 deps; `openssl-sys` absent.

## Wave-5: Photoshop-Class Picture Engine & Workspace (`specs/S_ps_01`–`S_ps_03`)

- [x] **S_ps_01** ([specs/S_ps_01_tile_layer_core.md](specs/S_ps_01_tile_layer_core.md)): C++20 `256×256` CoW sparse tile store + mipmap cache + dirty-rect compositor, full nested layer tree (Raster/Group/Fill/Text/Non-Destructive Adjustment), 12 blend modes, layer & clipping masks, named CoW history, RGB/Luma histogram, multi-format Image/PSD I/O, pure C11 ABI & CTest (`nle_ps_core_tests` + Native CTest **5/5 PASSED**).
- [x] **S_ps_02** ([specs/S_ps_02_brush_selection_filters.md](specs/S_ps_02_brush_selection_filters.md)): C++20 Catmull-Rom smooth brush/pencil/eraser, Clone Stamp, Spot Healing, Flood Fill, Gradient, Eyedropper, 8-bit Selection engine (Marquee/Lasso/MagicWand/ColorRange + Boolean + Feather/Expand/Invert + Marching Ants contours), Crop/Lanczos Resize/Free Transform, Gaussian/Motion/USM/HighPass/Denoise/Vignette filters, One-Click Subject Cutout & CTest (`nle_ps_tools_tests` + Native CTest **6/6 PASSED**).
- [x] **S_ps_03** ([specs/S_ps_03_ui_canvas_and_linkage.md](specs/S_ps_03_ui_canvas_and_linkage.md)): Rust Core/FFI, Photoshop-class Picture workspace UI (40px narrow left tool strip, 34px context bar, zoom/pan checkerboard canvas with Marching Ants/brush cursor/crop/transform overlays, right Color+Histogram/Properties/Layers/History dock, pro shortcuts), zero-copy Video timeline live link + frame retouch round-trip, AI Inpaint/Outpaint/Cutout & `< 400 MB` repackaging.

## Wave-5: Photoshop-Class Picture Engine & Workspace (`specs/S_ps_01`–`S_ps_03`)

## Wave-6: Smart Beat-Sync & Transcript Rough-Cut (`specs/S_smart_rough_cut.md`)

- [x] **S_smart_rough_cut** ([specs/S_smart_rough_cut.md](specs/S_smart_rough_cut.md)): Classic Apple HIG Solid Dark slider styling, C++20 STFT Beat & Silence Detector (`beat_detector.{hpp,cpp}`) + C11 ABI + CTest, Rust Core atomic `BatchRippleDeleteRangesCommand` / `AutoBeatSyncAssembleCommand` / `DeleteSubtitleCuesCommand` with `Undo/Redo`, and 3-tab Smart Cut UI (`Beat-Sync` / `Silence Cut` / `Text Rough-Cut`) + timeline beat markers.

## Wave-7: API Model Control Center & Multi-Track/Params/FX (`specs/S_api_model_control.md`, `specs/S_tracks_params_fx.md`)

- [x] **S_api_model_control** ([specs/S_api_model_control.md](specs/S_api_model_control.md)): Pure API-Key multi-provider config (`ModelProviderConfig` + OS `keyring`), dynamic `/models` discovery + manual Model IDs, role slot routing, LLM Tool-Calling → atomic `CompositeCommand` bridge (`ai_controller.rs`), Confirm/Auto modes, and AI Model Control panel.
- [x] **S_tracks_params_fx** ([specs/S_tracks_params_fx.md](specs/S_tracks_params_fx.md)): Multi-type track management (`Video`/`Adjustment`/`Audio`/`Midi`/`Subtitle`), full Video Inspector (Transform + 8-pt Monitor Gizmo, 10-mode Compositing, Speed & Time, Color, Keyframes), C++20 FX & Transition kernels (`fx_kernels.{hpp,cpp}`) + C11 ABI + CTest, and Effects Browser with drag-and-drop.

## Wave-8: 7-Hour Autonomous Marathon (`specs/ROADMAP_7H.md`)
- [x] **M1**: Panel order fix, collapsible Inspector, per-FX parameter sliders & keyframe controls.
- [x] **M2**: Live multi-turn read-tool LLM execution, provider CRUD, per-action plan approval & panel order cleanup.
- [x] **M3**: Full `PreviewCacheKey` (`extra_hash`), `transition_out`, and `exposure`/`contrast` live preview.
- [x] **M4**: Timeline audio waveforms, clip status badges, FX drag-and-drop, and `< 8ms` UI frame budget test.
- [x] **M5–M6**: C++20 `transform_compositor`, Wave-5/6/7 audit & fuzz tests, full 8-stage gate, `< 400 MiB` repackaging & `docs/SESSION_7H_REPORT.md`.
- [x] **CURSOR_05** ([specs/CURSOR_05_cpp_transform_blend_and_fx_tests.md](specs/CURSOR_05_cpp_transform_blend_and_fx_tests.md)): C++20 2D affine transform & 10-mode blend compositor + CTest (`nle_transform_compositor_tests`, `9/9` CTests PASS) + Rust FFI & live preview.
- [x] **CURSOR_06** ([specs/CURSOR_06_wave567_security_audit_and_fuzz.md](specs/CURSOR_06_wave567_security_audit_and_fuzz.md)): Wave-5/6/7 four-redline audit & fuzz/boundary tests (`wave7_fuzz_commands.rs`, `model_registry_edge_cases.rs`, `docs/AUDIT_REPORT.md`).
- [x] **CURSOR_07** ([specs/CURSOR_07_fx_presets_and_interop_stress.md](specs/CURSOR_07_fx_presets_and_interop_stress.md)): 6 FX preset JSONs (`presets/fx/*.json`) & Adobe interop stress tests (`fx_presets_schema.rs`, `edge_cases_interop.rs`).
- [x] **CURSOR_08** ([specs/CURSOR_08_ui_perf_and_e2e_hardening.md](specs/CURSOR_08_ui_perf_and_e2e_hardening.md)): UI performance & layout stress tests (`perf_and_layout_stress.rs`).
