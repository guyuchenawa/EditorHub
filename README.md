# EditorHub

A lightweight (`< 400 MB`), 3-in-1 creative studio (**Photo | Video | Audio**) powered by a **C++20 core media, MIDI, spectral audio, and sparse-tile raster engine** and a **Rust Classic Apple HIG Solid Dark UI** (`egui`/`eframe` + `wgpu`).

## Highlights

- **Ultra-Lightweight Footprint (v0.2.0)**:
  - Single-file Windows Setup Installer (`EditorHub-0.2.0-win64-Setup.exe`): **~43.9 MiB**
  - Portable Unpacked Package (`EditorHub/`): **~101.0 MiB** (`EditorHub.exe` 12.90 MiB + FFmpeg 7.1.5 LGPL shared DLLs 88.06 MiB), strictly under the 400 MB budget (~299 MiB headroom).
- **3-in-1 Segmented Suite `[ Photo | Video | Audio ]`** (see [ARCHITECTURE.md](ARCHITECTURE.md)):
  - **Video (NLE)**: Multi-track timeline, Ripple/Roll/Slip/Slide trim, nested sequences, 3D `.cube` LUT, HSL secondary, cubic Bezier masks + SAD tracking, 4K/8K VRAM pool, Proxy workflow, FFmpeg multi-track video+audio+MIDI muxing export, and declarative JSON AI video plugins (`reqwest(rustls-tls)` + OS `keyring`).
  - **MIDI & Piano Roll**: 960 PPQ Tempo Map & Metronome, SMF `.mid` Format 0/1 import/export, note quantizer, 64-voice virtual-analog **PolySynth**, optional **TinySoundFont (`.sf2`)**, sample-accurate **VSTi** routing, one-click Bounce to WAV, and zero-bloat Windows `winmm` hardware MIDI input.
  - **Audio (AU Spectral & Mastering)**: `PocketFFT` STFT spectrogram heatmap, Noise Print capture & spectral denoising, rectangular time-frequency region attenuation repair, and ITU-R BS.1770-4 / EBU R128 Momentary/Short-Term/Integrated LUFS + 4x True Peak metering.
  - **Photo (PS Sparse Tile Engine)**: `256×256` Copy-on-Write (CoW) sparse tile layer tree & masks, soft/hard brush/eraser/mask painting, blend modes, PNG & Adobe PSD (`8BPS`) read/write, and zero-copy **Live Link -> Video Timeline** compositing.

## Quick Start (Windows)

Download the latest build from [GitHub Releases](https://github.com/guyuchenawa/EditorHub/releases):

- **Installer**: Run `EditorHub-0.2.0-win64-Setup.exe` (installs to `%LOCALAPPDATA%\EditorHub`, creates a Desktop shortcut, and launches the app).
- **Portable**: Extract `EditorHub-0.2.0-win64-portable.zip` and run `EditorHub.exe`.

## Building from Source (Windows x64)

### Prerequisites

- Rust toolchain (`stable-x86_64-pc-windows-gnu`)
- MinGW-w64 GCC (`g++` with C++20 support)
- CMake & Ninja

### Steps

```powershell
# 1. Download local FFmpeg 7.1.5 LGPL shared libs & single-header C++ libs (miniaudio, tsf, stb, PocketFFT)
powershell -ExecutionPolicy Bypass -File scripts/setup_native_deps.ps1

# 2. Run C++20 engine unit tests (CTest)
cmake -S cpp/nle-engine -B cpp/nle-engine/build -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build cpp/nle-engine/build
ctest --test-dir cpp/nle-engine/build --output-on-failure

# 3. Run Rust workspace tests
cargo test --workspace

# 4. Package Release EXE, Portable ZIP & Installer into dist/
powershell -ExecutionPolicy Bypass -File scripts/package_windows.ps1
```

## Documentation

- [ARCHITECTURE.md](ARCHITECTURE.md) — System architecture, C++20/Rust DAG, thread isolation, and C11 ABI contract
- [PROGRESS.md](PROGRESS.md) — Roadmap milestones (Phases 1–6) and release size audit
- [RULES.md](RULES.md) — Size budget and engineering guardrails
