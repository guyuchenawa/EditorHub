# Project Guardrails: Lightweight NLE (< 400MB) — C++20 Engine + Rust App Architecture

You are building a professional, cross-platform Non-Linear Video Editor (NLE) with a **C++20 core media/audio/processing engine** (`cpp/nle-engine`) and a **Rust upper application layer** (`egui` + `wgpu` UI, `nle-core` timeline, `nle-plugin` AI ecosystem). Every architectural decision, library addition, and code change MUST strictly obey the following rules.

---

## 1. 400MB 体积预算与依赖准入红线 (Bundle Size & Dependency Budget)

Total distributable package size MUST remain strictly under **400MB**:
- **Main Binary + C++20 Engine Static/Shared Lib (Rust UI + Render + Network + Plugin Host + `nle-engine`)**: `< 60MB`
- **FFmpeg Dynamic Libraries (Hardware Accelerated)**: `80MB – 110MB`
- **Built-in Assets (Subset Fonts, Base `.cube` LUTs, Vector Icons)**: `< 50MB`
- **Local AI Runtime (`whisper.cpp` / ONNX Runtime C++ API) + Base Offline Speech Model (`whisper-tiny`)**: `< 110MB`
- **Safety Margin**: `~70MB`

### Mandatory Dependency Rules:
1. **BANNED Technologies**: Never introduce Electron, Chromium, CEF, Tauri/WebView, JVM, or Python runtimes.
2. **TLS & Crypto**: Never depend on `openssl` or `openssl-sys`. Always configure `reqwest` and network crates with `default-features = false` and `rustls-tls`.
3. **Feature Minimization**: Whenever adding a Rust crate to `Cargo.toml`, set `default-features = false` and explicitly enable only the required features.
4. **Asset Hygiene**: Never commit large binary media, un-subsetted CJK font files (`> 10MB`), or heavy AI model weights into the repository. Large models (e.g., `whisper-large`, matting models) must use on-demand runtime download to the user's app cache directory.
5. **Release Profile & Compiler Optimization**:
   - Rust root `Cargo.toml` `[profile.release]`: `opt-level = 3`, `lto = "thin"`, `strip = true`, `codegen-units = 1`.
   - C++20 `cpp/nle-engine` CMake: `-std=c++20` (MSVC `/std:c++20`), Release `-O3` / `/O2` with symbol stripping.

---

## 2. 跨语言职责边界与单向依赖拓扑 (C++20 / Rust Strict Boundary & DAG)

Enforce strict separation between the C++20 engine and Rust application crates. Circular dependencies or upward coupling are FORBIDDEN:

### C++20 Core Engine (`cpp/nle-engine`, CMake — Primary Compute Layer)
- **MinGW-w64 Compatibility Rule**: All optional third-party C/C++ libraries (`miniaudio`, `TinySoundFont`, `stb_image_write`, `PocketFFT`) MUST be provisioned via `scripts/setup_native_deps.ps1` into gitignored `cpp/nle-engine/third_party/` and compile cleanly with zero warnings under MinGW-w64 GCC (`x86_64-pc-windows-gnu`). Never introduce MSVC/WinRT-only dependencies.
- **`src/eval/`**: Unified timeline evaluation, Tempo Map (BPM/time signatures), exact 960 PPQ MIDI Tick <-> 48kHz sample conversion, and cubic Bezier keyframe solver.
- **`src/media/`**: Native FFmpeg C API (`libavformat`, `libavcodec`, `libswscale`, `libswresample`) with HW decode (D3D11VA/NVDEC/VideoToolbox/VAAPI), decode thread pool, LRU frame cache, GOP look-ahead, single-frame PNG/Base64 & PPM extraction (`stb_image_write`), Proxy transcoding, and multi-track video+audio+MIDI export muxing.
- **`src/audio/`**: `miniaudio` 48kHz low-latency I/O, lock-free SPSC ring buffers, Master Audio Clock (`std::atomic<uint64_t>`), multi-track mixer, SIMD-friendly `.peak` waveform peak computation, built-in DSP chain (EQ, compressor, limiter, denoiser), VST3/VSTi host interface with sample-accurate MIDI dispatch, `PocketFFT` STFT spectrogram & noise-print/region spectral repair, and EBU R128 LUFS / True Peak metering.
- **`src/midi/`**: 960 PPQ sequencer, SMF `.mid` Format 0/1 read/write, note quantization, metronome, 64-voice virtual-analog PolySynth, optional `TinySoundFont` (`.sf2`), MIDI bounce to PCM/WAV, and `winmm` (Windows) / CoreMIDI / ALSA lock-free hardware MIDI input.
- **`src/processing/`**: 3D `.cube` LUT parser & trilinear evaluator, YUV/NV12 -> RGBA8 pixel conversion, HSL secondary, Bezier mask rasterizer, SAD tracker, and `whisper.cpp` / ONNX Runtime local inference wrappers.
- **`src/raster/`**: `TileStore` (`256x256` Copy-on-Write sparse tiles) + `RasterLayer` + `RasterDocument` layer tree, brush & layer mask engine, PNG/PSD read/write, and zero-copy composite buffer export for Video timeline layers.
- **`include/nle_engine_c_api.h`**: Pure C11 ABI (`gcc -std=c11 -Wall -Wextra -Wpedantic -Werror`) with opaque handles and contiguous buffer pointers.
  - *Constraint*: **NEVER** pass C++ STL types across FFI. **NEVER** let C++ exceptions escape `extern "C"` functions (catch all exceptions at the boundary and return explicit `NleStatus` error codes).

### Rust Upper Application (`crates/`)
- **`crates/nle-core`**: Pure data structures (`Project`, `Sequence`, `Track`, `Clip`, `Keyframe`), Placeholder Clip hot-swap state machine, Command-pattern `Undo/Redo` stack, and serialization.
  - *Constraint*: MUST NOT depend on `wgpu`, `egui`, `eframe`, `nle-engine-ffi`, `reqwest`, or `tokio`.
- **`crates/nle-engine-ffi`**: Invokes CMake via `build.rs` to build and link `cpp/nle-engine`, wrapping `nle_engine_c_api.h` into idiomatic, memory-safe Rust RAII types (`Drop` releases C++ handles).
  - *Constraint*: Depends only on `nle-core` and raw C ABI bindings.
- **`crates/nle-render`**: `wgpu` DAG Render Graph evaluator, GPU texture pool, frame upload from C++ engine buffers/shared surfaces, and WGSL shaders (transforms, blend modes, transitions, color grading, masks).
  - *Constraint*: Depends only on `nle-core` and GPU abstractions.
- **`crates/nle-plugin`**: Declarative AI video plugin manifest parser, dynamic parameter schema, `tokio`/`reqwest` async job runner, `keyring` credential manager, and script/WASM plugin host.
  - *Constraint*: Depends only on `nle-core`.
- **`crates/nle-ui`**: `egui` timeline, viewer canvas, scopes, keyframe editor, and AI plugin panel.
  - *Constraint*: Communicates with engine crates exclusively via non-blocking channels (`crossbeam-channel` / `tokio::sync::mpsc`) and immutable state snapshots.
- **`crates/nle-app`**: Entry point, thread orchestration, and bridge between `eframe` UI loop, C++20 engine handles, and `tokio` async runtime.

---

## 3. 多线程与实时音视频性能铁律 (Concurrency & Real-Time Rules)

1. **Zero UI Blocking**: Inside `egui` UI update functions, NEVER perform disk I/O, synchronous network calls, video decoding, or heavy allocations. Target `< 8ms` per UI frame.
2. **Audio Clock Master**: The C++20 `miniaudio` output callback owns the master timeline clock (`std::atomic<uint64_t>` sample counter at 48kHz). Video PTS synchronizes to this clock.
3. **Real-Time Audio Safety**: Inside the C++ `miniaudio` audio callback thread (including MIDI event dispatch, PolySynth/TinySoundFont rendering, VSTi audio render, and spectral ring capture), NEVER allocate heap memory (`new`, `malloc`, `std::vector` growth), acquire blocking mutexes, or perform I/O. Use lock-free SPSC queues/ring buffers.
4. **Classic Apple HIG Solid Dark UI**: `nle-ui` uses opaque, high-contrast Classic Apple HIG Dark surfaces with crisp 1px borders and pro control density; Liquid Glass / frosted blur / translucent chrome are strictly prohibited.
4. **C++ RAII & Memory Safety**: Manage all FFmpeg `AVFormatContext` / `AVCodecContext` / `AVFrame` and engine resources using custom-deleter `std::unique_ptr` RAII wrappers.
5. **GPU-First Video Compositing**: Timeline compositing, scaling, rotation, blending, transitions, and viewport rendering run on GPU via `wgpu` WGSL shaders; heavy codec/color/audio/local-AI kernels run in C++20 with zero unnecessary copies across the C ABI.

---

## 4. AI 视频插件与 API Key 安全规范 (Plugin & Security Rules)

1. **Credential Isolation**: User API Keys MUST be stored and retrieved exclusively through the OS credential store via the `keyring` crate.
2. **Zero-Leak Guarantee**: NEVER write API Keys into `.proj` project files, JSON exports, crash dumps, or `tracing`/`log` output. Always redact `Authorization` and API key headers in debug logs.
3. **Non-Blocking Placeholder Workflow**:
   - Triggering an AI video generation job MUST immediately insert a `PendingPlaceholderClip` onto the target timeline track with live progress state.
   - HTTP submission, status polling, and video downloading run asynchronously on the `tokio` runtime.
   - Upon completion, save the media file to the project's `generated_media/` folder and atomically swap the placeholder into a standard `MediaClip` while preserving generation metadata (`plugin_id`, `model`, `prompt`, `params`, `seed`) for one-click regeneration.
4. **Extensible Manifests**: Support declarative JSON/TOML plugin manifests without requiring Rust or C++ recompilation.

---

## 5. 开发与验收门禁 (Execution & Verification Gates)

1. **Incremental Delivery**: Implement features step-by-step according to `ARCHITECTURE.md` and `PROGRESS.md`. Never dump massive, unverified code across multiple crates in one pass.
2. **No Placeholders in Logic**: Do not leave `todo!()`, `unimplemented!()`, or truncated `// ... rest of code` comments in core execution paths.
3. **Unified Dual-Language Verification**: Any change touching `cpp/nle-engine` or `nle-engine-ffi` MUST pass BOTH:
   - C++20 unit tests (`ctest --output-on-failure` via CMake)
   - Rust workspace verification (`cargo check --workspace` and `cargo test --workspace`)
4. **Size Audit**: Whenever adding new dependencies or native libraries, check release artifact sizes to verify compliance with the `< 400MB` budget.
