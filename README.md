# Antigravity NLE

A lightweight (`< 400 MB`), Premiere-class Non-Linear Video Editor powered by a **C++20 core media/audio/processing engine** and a **Rust Windows 11 Fluent Dark UI** (`egui`/`eframe` + `wgpu`).

## Highlights

- **Ultra-Lightweight Footprint**:
  - Single-file Windows Setup Installer (`AntigravityNLE-0.1.0-win64-Setup.exe`): **~43.6 MiB**
  - Portable Unpacked Package (`AntigravityNLE/`): **~100.3 MiB** (`AntigravityNLE.exe` 12.28 MiB + FFmpeg 7.1.5 LGPL shared DLLs 88.06 MiB), well under the 400 MB budget.
- **Hybrid C++20 + Rust Architecture** (see [ARCHITECTURE.md](ARCHITECTURE.md)):
  - **`cpp/nle-engine` (C++20 / CMake / Ninja / Pure C11 ABI)**:
    - Hardware-accelerated media decode (D3D11VA -> SW fallback), LRU frame cache, proxy transcoding, single-frame extraction via FFmpeg `n7.1.5`.
    - Lock-free 48 kHz real-time audio engine (`miniaudio`), atomic Master Clock, multi-track mixer, 3-band EQ, compressor, denoiser gate, stereo VU meters, `.peak` waveform generator, and VST3 host scaffold.
    - 3D `.cube` LUT color grading, BT.709 NV12 -> RGBA8 conversion, HSL secondary grading, cubic Bezier masking, SAD planar patch tracking, plus offline/hookable VAD subtitle & chroma matting pipelines.
  - **`crates/` (Rust Workspace)**:
    - `nle-core`: Pure-Rust multi-track timeline, Command Undo/Redo, placeholder clip state machine.
    - `nle-engine-ffi`: Safe RAII FFI wrappers around `nle_engine_c_api.h` with automated CMake build integration.
    - `nle-render`: `wgpu` WGSL compositing shaders and 4K/8K GPU texture pool.
    - `nle-plugin`: Declarative JSON AI video generation plugins (`reqwest` + `rustls-tls`, zero OpenSSL), OS keyring credential storage, pure-Rust PNG/Base64 I2V encoder, on-demand model manager, and sandboxed script effects.
    - `nle-ui` & `nle-app`: Windows 11 Fluent Dark `egui` workspace with `--headless-smoke` verification.

## Quick Start (Windows)

Download the latest build from [GitHub Releases](https://github.com/guyuchenawa/editorhub/releases):

- **Installer**: Run `AntigravityNLE-0.1.0-win64-Setup.exe` (installs to `%LOCALAPPDATA%\AntigravityNLE`, creates a Desktop shortcut, and launches the app).
- **Portable**: Extract `AntigravityNLE-0.1.0-win64-portable.zip` and run `AntigravityNLE.exe`.

## Building from Source (Windows x64)

### Prerequisites

- Rust toolchain (`stable-x86_64-pc-windows-gnu`)
- MinGW-w64 GCC (`g++` with C++20 support)
- CMake & Ninja

### Steps

```powershell
# 1. Download local FFmpeg 7.1.5 LGPL shared libs & miniaudio.h
powershell -ExecutionPolicy Bypass -File scripts/setup_native_deps.ps1

# 2. Run C++ engine unit tests (CTest)
cmake -S cpp/nle-engine -B cpp/nle-engine/build -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build cpp/nle-engine/build
ctest --test-dir cpp/nle-engine/build --output-on-failure

# 3. Run Rust workspace tests
cargo test --workspace

# 4. Package Release EXE & Installer into dist/
powershell -ExecutionPolicy Bypass -File scripts/package_windows.ps1
```

## Documentation

- [ARCHITECTURE.md](ARCHITECTURE.md) — System architecture, crate DAG, thread isolation, and C ABI contract
- [PROGRESS.md](PROGRESS.md) — Roadmap milestones (Phases 1–4) and release size audit
- [RULES.md](RULES.md) — Size budget and engineering guardrails
