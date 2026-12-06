# Lightweight NLE Architecture & Plugin Protocol Specification (C++20 Engine + Rust App)

> **Target**: Cross-platform, Premiere-class Non-Linear Video Editor (NLE) powered by a **C++20 Media/Audio/Processing Engine** (`cpp/nle-engine`) and a **Rust Application/UI/AI Plugin Layer** (`crates/`), strictly under **400MB** total distributable size.
> **Guardrails**: See [.agent/rules/nle-guardrails.md](./.agent/rules/nle-guardrails.md) and [RULES.md](./RULES.md).

---

## 1. 400MB Bundle Size Budget & Build Profiles

| Component | Budget | Implementation Strategy |
| :--- | :--- | :--- |
| **Main Binary + `nle-engine` (C++20 + Rust UI/Render/Plugin)** | `< 60 MB` | C++20 (`-O3`/`/O2`, stripped) + Rust (`opt-level = 3`, `lto = "thin"`, `strip = true`, `reqwest(rustls-tls)`, no OpenSSL) |
| **FFmpeg Shared Libraries** (HW-accelerated) | `80 – 110 MB` | Dynamically linked `avcodec`, `avformat`, `avutil`, `swscale`, `swresample`, `avfilter` called directly from C++20 (`D3D11VA`/`NVDEC`/`VideoToolbox`/`VAAPI`) |
| **Built-in Assets** | `< 50 MB` | Subsetted CJK+Latin fonts (`< 10MB`), curated `.cube` 3D LUT pack, SVG/vector icon set |
| **Local AI Runtime + Base Speech Model** | `< 110 MB` | Native C++ `whisper.cpp` / ONNX Runtime + `whisper-tiny` (~75 MB); heavy models downloaded on demand to user cache |
| **Safety Margin** | `~70 MB` | Reserved for future codecs, LUTs, and plugin runtime growth |
| **Total** | **`< 400 MB`** | Audited on every dependency addition |

---

## 2. Hybrid C++20 + Rust Architecture & Strict Dependency DAG

```mermaid
graph TD
    subgraph Rust["Rust Upper Application Layer (Cargo Workspace)"]
        app["nle-app (Entry, Thread Orchestration, tokio Bridge)"]
        ui["nle-ui (egui Timeline, Viewer, Keyframes, AI Panel)"]
        render["nle-render (wgpu DAG Render Graph, Texture Pool, WGSL)"]
        plugin["nle-plugin (Manifest Engine, tokio Runner, keyring, Script Host)"]
        ffi["nle-engine-ffi (build.rs CMake Bridge + Safe RAII Wrappers)"]
        core["nle-core (Data Model, Timeline, Placeholder State, Undo/Redo)"]
    end

    subgraph Cpp["C++20 Core Engine (cpp/nle-engine, CMake)"]
        capi["include/nle_engine_c_api.h (Pure C11 ABI, Opaque Handles, Zero-Copy Buffers)"]
        eval["src/eval/ (Timeline Eval, Tempo Map, 960 PPQ Tick<->Sample, Cubic Bezier)"]
        media["src/media/ (FFmpeg HW Decode/Mux Export, LRU Cache, Proxy, stb PNG/Base64)"]
        audio["src/audio/ (miniaudio 48kHz, Lock-Free SPSC, DSP, VST3/VSTi, PocketFFT STFT, EBU R128 LUFS)"]
        midi["src/midi/ (960 PPQ Sequencer, SMF .mid I/O, PolySynth, TinySoundFont, winmm Hardware MIDI)"]
        proc["src/processing/ (3D .cube LUT, YUV/NV12->RGBA, Bezier Mask, whisper.cpp / ORT)"]
        raster["src/raster/ (PS 256x256 CoW Sparse Tile Layer Tree, Brush/Mask, Image/PSD I/O)"]
        encoder["src/encoder/ (Media Encoder Batch Queue, LGPL HW-First Prober, LUT/Watermark, Multi-Output)"]
    end

    app --> ui
    app --> render
    app --> plugin
    app --> ffi
    app --> core

    ui --> core
    render --> core
    plugin --> core
    ffi --> core

    ffi -. "C ABI (static/shared link)" .-> capi
    capi --> eval
    capi --> media
    capi --> audio
    capi --> midi
    capi --> proc
    capi --> raster
    capi --> encoder
```

### Strict Cross-Language Isolation Rules
1. **C++20 Engine (`cpp/nle-engine`)**:
   - Compiled with `-std=c++20` (MSVC `/std:c++20`), managed via `CMakeLists.txt` + CTest.
   - Internal resources strictly use RAII (`std::unique_ptr` with custom deleters for FFmpeg contexts/frames).
   - **C ABI Contract (`include/nle_engine_c_api.h`)**:
     - Pure C structs (`extern "C"`), fixed-width integers (`uint32_t`, `int64_t`), opaque handles (`NleEngineHandle`, `NleAudioEngineHandle`, `NleLutHandle`).
     - Zero-copy friendly frame transfer via contiguous RGBA8/RGBA16F memory buffer views or platform GPU texture handles (`ID3D11Texture2D*` / `VkImage` / `CVPixelBufferRef`).
     - **No C++ STL types** across FFI; **no C++ exceptions** may cross `extern "C"` (all boundary calls wrap `try { ... } catch (...)` and return `NleStatus`).
2. **Rust Layer (`crates/`)**:
   - `nle-core`: Pure domain logic + `serde`. Zero GPU, UI, FFI, or network dependencies.
   - `nle-engine-ffi`: Builds `cpp/nle-engine` via `build.rs` (CMake), binds `nle_engine_c_api.h`, and exposes ergonomic safe Rust RAII types (`NleEngine`, `AudioEngine`, `Lut3D`, `VideoFrameBuffer`).
   - `nle-render` & `nle-ui`: `eframe + egui + wgpu` timeline, preview canvas, and GPU compositing. Never blocks UI thread (`< 8ms/frame`).
   - `nle-plugin`: `tokio` + `reqwest(rustls-tls)` + `keyring` declarative AI video generation engine.

---

## 3. Threading Model & Real-Time Data Flow

```mermaid
flowchart LR
    subgraph UI["Rust UI Thread (eframe / egui, < 8ms/frame)"]
        Timeline["Timeline & Viewer UI"]
        AIPanel["AI Plugin Panel"]
    end

    subgraph CppAudio["C++20 Real-Time Audio Thread (miniaudio, Lock-Free)"]
        Clock["Master Audio Clock (std::atomic<uint64_t> @ 48kHz)"]
        Mixer["Lock-Free SPSC RingBuffer Mixer + DSP Chain"]
    end

    subgraph CppMedia["C++20 Media Decode Pool (std::jthread)"]
        Demux["FFmpeg C API Demux + HW Decode (D3D11VA/NVDEC/VT/VAAPI)"]
        Cache["LRU Frame Cache + GOP Look-ahead"]
        Proc["Color / YUV->RGBA / 3D LUT / Mask / Local AI"]
    end

    subgraph Render["Rust GPU Render Context (wgpu)"]
        Graph["DAG Render Graph + WGSL Shaders"]
        TexPool["GPU Texture Pool"]
    end

    subgraph Async["Rust Async Runtime (tokio Multi-Thread)"]
        Queue["AI Generation Job Queue"]
        HTTP["reqwest (rustls) Submit / Poll / Download"]
        Keyring["OS Credential Store (keyring)"]
    end

    UI -- "UiCommand (crossbeam)" --> CppMedia
    UI -- "AiJobRequest (tokio mpsc)" --> Async
    Clock -- "Master PTS (C ABI atomic read)" --> CppMedia
    Clock -- "Master PTS (C ABI atomic read)" --> Render
    CppMedia -- "Contiguous Frame Buffer / Shared GPU Handle" --> Render
    Render -- "Composite Texture Handle" --> UI
    Async -- "Progress / HotSwap Event" --> UI
    CppAudio -- "Peak / VU Snapshot" --> UI
```

---

## 4. Core C ABI & Rust Trait Contracts

### 4.1 C ABI Surface (`cpp/nle-engine/include/nle_engine_c_api.h`)
- **Lifecycle & Diagnostics**:
  - `nle_engine_create(const NleEngineConfig* cfg, NleEngineHandle** out_handle)`
  - `nle_engine_destroy(NleEngineHandle* handle)`
  - `nle_engine_version(uint32_t* major, uint32_t* minor, uint32_t* patch)`
  - `nle_engine_has_ffmpeg(void) -> uint32_t`
- **Media Decoding, Frame Extraction & Export (`src/media/`)**:
  - `nle_media_probe(NleEngineHandle*, const char* path, NleMediaInfo* out_info)`
  - `nle_media_decode_frame_rgba8(NleEngineHandle*, const char* path, int64_t pts_ticks, NleFrameBuffer** out_frame)`
  - `nle_frame_buffer_data(const NleFrameBuffer*)`, `nle_frame_buffer_info(...)`, `nle_frame_buffer_release(NleFrameBuffer*)`
  - `nle_media_extract_frame_ppm(...)` / PNG export hook for AI I2V plugins
- **Real-Time 48kHz Audio Engine (`src/audio/`)**:
  - `nle_audio_create(uint32_t sample_rate, uint32_t channels, NleAudioEngineHandle** out_handle)`
  - `nle_audio_destroy(NleAudioEngineHandle*)`
  - `nle_audio_clock_samples(const NleAudioEngineHandle*) -> uint64_t`
  - `nle_audio_clock_seconds(const NleAudioEngineHandle*) -> double`
  - `nle_audio_push_pcm(NleAudioEngineHandle*, const float* interleaved, size_t frame_count, size_t* out_written)`
  - `nle_audio_render_mix(NleAudioEngineHandle*, float* out_interleaved, size_t frame_count)` (lock-free, zero-allocation real-time path)
  - `nle_audio_compute_peaks(const float* interleaved, size_t frame_count, uint32_t channels, size_t samples_per_bin, NlePeakBin* out_bins, size_t max_bins, size_t* out_bin_count)`
- **Image Processing & 3D LUT (`src/processing/`)**:
  - `nle_lut_load_cube_memory(const char* cube_text, size_t len, NleLutHandle** out_lut)`
  - `nle_lut_destroy(NleLutHandle*)`
  - `nle_lut_apply_rgba8_inplace(const NleLutHandle*, uint8_t* rgba, uint32_t width, uint32_t height, float intensity)`
  - `nle_proc_nv12_to_rgba8(const uint8_t* y_plane, uint32_t y_stride, const uint8_t* uv_plane, uint32_t uv_stride, uint32_t width, uint32_t height, uint8_t* out_rgba, uint32_t out_stride)`

### 4.2 Rust Core Contracts (`nle-core`, `nle-plugin`, `nle-engine-ffi`)
- **`nle-core`**: `TimeTicks` (`600_000` ticks/sec), `Project`, `Sequence`, `Track`, `Clip`, `ClipKind::{Media, PendingPlaceholder, FailedPlaceholder, Title, Adjustment}`, `AiGenerationMetadata`, `EditCommand` + `UndoStack`.
- **`nle-engine-ffi`**: Safe RAII wrappers `NleEngine`, `AudioEngine`, `Lut3D`, `VideoFrame` implementing `Drop` + `Send` (where thread-safe), translating `NleStatus` into `EngineError`.
- **`nle-plugin`**: Declarative `PluginManifest`, `CredentialStore` (`keyring`), redacting HTTP builder, async `AiJobRunner`.

---

## 5. AI Video Plugin Manifest JSON Protocol (v1.0)

Declarative manifests live in `plugins/*.json` and hot-reload without recompiling Rust or C++.
Reference template: [plugins/openai_compat_video.json](./plugins/openai_compat_video.json).
- Supports `text_to_video`, `image_to_video` (frame captured via C++20 `nle-engine`), and `first_last_frame`.
- `{{api_key}}` resolved solely at HTTP request time from OS `keyring`, redacted in all logs, never persisted in `.proj`.
- `PendingPlaceholderClip` inserted immediately on the timeline, updated asynchronously via `tokio`, and atomically swapped to `MediaClip` upon download to `generated_media/`.

---

## 6. Toolchain Requirements & Phased Delivery

### Required Local Toolchains
- **C++20 Compiler**: MSVC 2022+ (`/std:c++20`), GCC 12+ (`-std=c++20`), or Clang 15+ (`-std=c++20`).
- **CMake >= 3.22** (+ optional Ninja) and **CTest** for building & testing `cpp/nle-engine`.
- **Rust Stable Toolchain** (`cargo`, `rustc`) for building `crates/` and running `nle-engine-ffi` + `cargo test --workspace`.
- **FFmpeg Dev Libraries** (`libavformat`, `libavcodec`, `libswscale`, `libswresample`, `libavutil`) — auto-detected by CMake (`-DNLE_ENABLE_FFMPEG=ON`), with clean fallback test mode when FFmpeg headers are not yet installed.

### Phased Roadmap
- **Phase 1 (Current — C++20 Core Engine + Rust Core/FFI/Plugin/UI Foundation)**:
  - C++20 `cpp/nle-engine` (CMake, `nle_engine_c_api.h`, lock-free audio engine + master clock + `.peak` + DSP limiter/gain, 3D `.cube` LUT + NV12->RGBA8 converter, FFmpeg-ready media decoder + LRU frame cache, CTest unit tests).
  - Rust `crates/nle-engine-ffi` (`build.rs` CMake integration + Safe RAII wrapper + Rust->C++ FFI integration tests).
  - Rust `crates/nle-core` (timeline, clip editing, placeholder hot-swap state machine, Undo/Redo + unit tests).
  - Rust `crates/nle-plugin` (Manifest parser, JSONPath extractor, `keyring` credential store, Mock async job runner + unit tests).
  - Rust `crates/nle-ui` + `crates/nle-render` + `crates/nle-app` (`eframe + wgpu` shell, timeline, viewer uploading C++ frames, AI plugin panel).
- **Phase 2**: Ripple/roll/slip/slide trim, nested sequences, keyframe Bezier editor, GPU WGSL blend/transitions/color wheels, I2V & First-Last Frame capture via C++20 engine.
- **Phase 3**: HSL secondary, Bezier mask rasterizer + tracking, full `miniaudio` live device I/O + RNNoise/EQ/Compressor DSP, `cosmic-text` titles & C++ `whisper.cpp` offline captions.
- **Phase 4**: Proxy transcoding pipeline, 4K/8K GPU zero-copy surface interop, on-demand ONNX Runtime C++ matting, VST3 host & Lua/WASM plugin ecosystem.
- **Phase 5 (C++20 Core Expansion & Pro Audio MIDI Engine)**:
  - Unified `src/eval/` (Tempo Map, 960 PPQ Tick <-> 48kHz Sample exact conversion, cubic Bezier keyframe evaluator), FFmpeg multi-track video+audio+MIDI export & C++ `stb_image_write` PNG/Base64 I2V encoder.
  - Full `src/midi/` sequencer, SMF `.mid` Format 0/1 parser & writer, note quantizer, built-in metronome, 64-voice PolySynth + optional `TinySoundFont` (`tsf.h`) `.sf2` playback, sample-accurate VSTi MIDI routing in `vst3_host`, MIDI Bounce to PCM/WAV, and zero-bloat `winmm` hardware MIDI input via lock-free SPSC queues.
  - Rust `nle-core` MIDI domain + Undo/Redo, `nle-engine-ffi` RAII MIDI bindings, Classic Apple HIG Solid Dark theme (`theme.rs`), and interactive Piano Roll + BPM/Metronome UI in `nle-ui`/`nle-app`.
- **Phase 6 (AU Spectral Repair & PS Sparse Tile Raster Engine — 3-in-1 Suite)**:
  - **P6.1 (AU Spectral & Mastering)**: `PocketFFT` STFT spectrogram heatmap, Noise Print capture & spectral denoising, spectral region attenuation repair, EBU R128 LUFS / True Peak metering, and dedicated `Audio` workspace in `nle-ui`.
  - **P6.2 (PS Sparse Tile Engine)**: `256x256` Copy-on-Write (CoW) sparse tile layer tree in `src/raster/`, brush & mask engine, PNG/PSD I/O, `[ Photo | Video | Audio ]` top segmented workspace switcher, and zero-copy Photo canvas -> Video timeline preview integration.
  - **P6.3 (Verification & Size Audit)**: Full CTest + `cargo test --workspace` + `--headless-smoke` + Release packaging & `< 400 MB` footprint audit.
