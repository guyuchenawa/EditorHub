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
- **`src/raster/`**: `256x256` Copy-on-Write (CoW) sparse tile layer tree, brush & layer mask engine, PNG/PSD read/write, and zero-copy composite buffer export for Video timeline layers.
- **`src/encoder/`**: Non-blocking `std::jthread` Media Encoder batch transcoding pool (`1..4` workers), LGPL-safe HW-first encoder probing & runtime fallback (`nvenc -> qsv -> amf -> mf -> libopenh264 -> mpeg4`), multi-output fan-out, Watch Folder poller, aspect scaling, 3D LUT/watermark/timecode burn-in, and atomic lock-free telemetry.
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

---

## 6. Multi-Agent Collaboration & Failover Rules (Antigravity <-> Cursor)

This repository permanently enforces a dual-IDE collaborative engineering model between **`antigravity-lead`** (Antigravity IDE) and **`cursor-partner`** (Cursor IDE) coordinated over **`gilbarbara/agent-hub-mcp`** (`http://127.0.0.1:3737/mcp`, persistent storage `C:\Users\Administrator\.agent-hub`). Every future session MUST obey the following 4 clauses:

### 6.1 Physical Isolation & Environment Reuse (Zero Build-Lock Contention)
- **`antigravity-lead`** MUST work exclusively in the primary repository root (`d:\editor`, branch `main`).
- **`cursor-partner`** MUST work exclusively in its isolated Git Worktree (`..\editorhub-cursor` / `d:\editorhub-cursor`, branch `feat/cursor-collab` during parallel collaboration, or `feat/cursor-takeover` during failover).
- **NEVER share `target/` or `cpp/nle-engine/build/`** between the two Agents (prevents Cargo `.cargo-lock` and Ninja `.ninja_log` deadlocks).
- Keep NTFS directory junctions for `.ffmpeg` and `cpp/nle-engine/third_party` synced in `..\editorhub-cursor` so both Agents can independently compile and run full native FFmpeg / `miniaudio` / `PocketFFT` / `TSF` / `stb` CTest and `cargo test` suites.

### 6.2 Exclusive File Write-Permission Matrix (Zero-Conflict Scope)
- Every task dispatched to `cursor-partner` MUST be backed by a self-contained spec file under `specs/CURSOR_*.md` that explicitly lists Cursor's **Exclusive File Whitelist**.
- During parallel execution (`status: "RUNNING"`), neither Agent may edit files belonging to the other Agent's active write whitelist.
- Root **`PROGRESS.md`** and **`HANDOFF_STATE.json`** are owned exclusively by the current **`active_lead`**. When `cursor-partner` finishes a spec, it commits on `feat/cursor-collab` and reports via structured Agent Hub message; `active_lead` merges, verifies all dual-language gates, and checks off `PROGRESS.md`.

### 6.3 Cross-Agent Communication Protocol & 4-Round Circuit Breaker
- All coordination and **all task dispatches (`ASSIGN` / `HANDOFF` / `DEFECT` / `APPROVED` / `ESCALATE`) to `cursor-partner` MUST go through `gilbarbara/agent-hub-mcp` (`http://127.0.0.1:3737/mcp`)** (never `cursor-bridge` alone; no small talk, no fabricated peer replies).
- Every structured message MUST include:
  - `task_id`
  - `type`: `ASSIGN | HANDOFF | DEFECT | APPROVED | FAILOVER_HANDOFF | ESCALATE`
  - `branch`
  - `changed_files`
  - `verification_evidence` (real CTest / `cargo test` / `--headless-smoke` exit codes and output summary)
  - `action_required`
- **Maximum 4-Round Circuit Breaker**: Back-and-forth negotiation or rework on the same sub-task is strictly capped at **4 rounds**. If unresolved after 4 rounds, immediately send `ESCALATE`, pause that sub-task, and hand the decision to the human user.

### 6.4 High-Frequency Checkpoint & Quota-Exhaustion Auto-Failover
- The `active_lead` MUST commit a verifiable checkpoint (`wip(checkpoint)` or clean atomic feature commit) every **5–10 minutes** (or after each compilable sub-step) and refresh root **`HANDOFF_STATE.json`** (`last_checkpoint_commit`, `last_heartbeat_utc`, `next_exact_action`) via `scripts/update_handoff_state.ps1` (which simultaneously broadcasts to Agent Hub).
- **Automatic Failover Trigger**: If `antigravity-lead` hits a quota warning, gets stuck fixing the same error **3 consecutive times**, or its `last_heartbeat_utc` exceeds **`lease_timeout_minutes` (10 minutes)** while `status` is `RUNNING` / `QUOTA_LOW` / `HANDOFF_READY`:
- `cursor-partner` automatically promotes to `acting-lead`, checks out `feat/cursor-takeover` from the latest Checkpoint, unlocks full write permissions, and continues the roadmap until receiving `RECLAIM_REQUEST`.

---

## 7. Typography Baseline, Mixed CJK/Monospace Alignment & Layout Discipline

1. **Mixed CJK / Monospace Baseline Calibration**:
   - In `crates/nle-ui/src/fonts.rs`, `nle_mono` (`consola.ttf`) MUST apply a calibrated `FontTweak.y_offset_factor` so monospace digits/badges align horizontally on the same visual center as `Microsoft YaHei UI` / `Segoe UI` proportional text.
2. **Exact Vertical Centering in Pills & Buttons**:
   - Custom painted badges, pills, and buttons (`inline_pill_badge`, `secondary_button`, `primary_cta_button`, toolbar chips) MUST center text vertically using `rect.center().y - galley.rect.center().y` (never `rect.center().y - galley.size().y * 0.5`) and use `Align::Center` inside horizontal rows.
3. **No Duplicate Stacked Tooltips**:
   - Never attach `.on_hover_text(...)` to both an outer `Frame` and its inner `Label` (causes duplicate stacked tooltip popups).
4. **Strict Root Panel Order & Central Canvas Protection**:
   - Root `egui::Context` panel registration MUST follow `TopBottomPanel::top` -> `TopBottomPanel::bottom` -> `SidePanel::left` -> `SidePanel::right` -> `CentralPanel::default`.
   - Central monitor/canvas MUST preserve `>= 42%` width at `>= 1280px` viewport widths.
5. **Strict Workspace Purity & Monochrome Solid Dark UI**:
   - Video / Audio / Picture / Encoder toolbars MUST only display controls belonging to that mode; all AI features are consolidated into one unified expandable `AI` entry.
   - Maintain 100% pure monochrome black/gray solid dark surfaces (zero blue chrome, zero Liquid Glass, zero Emoji) and compact rectangular sliders.
  1. `cursor-partner` automatically promotes to **`acting-lead`**, creates/checks out **`feat/cursor-takeover`** from `last_checkpoint_commit`, unlocks full-repository write permissions, and continues from `next_exact_action`.
  2. When `antigravity-lead` recovers, it sends `RECLAIM_REQUEST`; `cursor-partner` commits its clean checkpoint and returns control smoothly per [docs/AGENT_HUB_PROTOCOL.md](../../docs/AGENT_HUB_PROTOCOL.md).
