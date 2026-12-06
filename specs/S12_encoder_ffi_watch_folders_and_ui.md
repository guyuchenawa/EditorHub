# Spec S12: Media Encoder FFI, Watch Folders, Home Hub & Studio UI Integration

## 1. Goal & Context
Wire the C++20 `nle_encoder_*` engine (`S10`) across `nle-core`, `nle-engine-ffi`, `nle-ui`, and `nle-app`:
- Pure-Rust domain models (`WorkspaceMode::Encoder`, `EncoderPreset`, `WatchFolderConfig`) in `nle-core` (strictly preserving 4 pure-Rust deps!).
- Safe RAII Rust wrappers (`EncoderQueue`, `EncoderCapabilities`, `EncoderJobConfig`, `EncoderJobTelemetry`) in `nle-engine-ffi`.
- Classic Apple HIG Solid Dark UI (zero Liquid Glass, zero emojis, unified 1.5px vector icons, monospaced numeric readouts):
  - **Home Hub (`home.rs`)**: 4th launcher card **`Encoder` (Batch Transcode)** + direct file drop into Encoder.
  - **Top Toolbar (`workspace.rs`)**: 4-mode segmented switcher **`[ Video | Audio | Picture | Encoder ]`** + persistent right-side compact **`Queue: X/Y · ZZ%`** status badge that navigates to `Encoder` on click.
  - **Export Integration**: Both immediate export AND **`Send to Encoder`** buttons in Video, Audio (with MIDI bounce), and Picture workspaces.
  - **Encoder Workspace (`crates/nle-ui/src/encoder_view.rs`)**:
    - Left sidebar: Searchable Preset Browser (`Video / Audio / Proxy / Custom` + `Save Custom Preset`) + Watch Folders manager (`Add Watch Folder`, bind preset + output dir, toggle `Move source -> Source/`, enable/disable, remove).
    - Main area: Queue table with source badge, multi-output fan-out (`+ Add Output Preset`), `HW`/`SW` codec pill, thin progress bar, monospaced `FPS / speed / ETA / size`, per-job `Pause`/`Resume`/`Cancel`/`Retry`/`Up`/`Down`/`Open Folder`, plus compact bottom control bar (`Start All`, `Pause`, `Clear Completed`, concurrency `1–4`).
- **Watch Folders Runtime (`nle-app`)**: Low-overhead 2-second poll checking file size stability across 2 consecutive ticks before auto-enqueueing, and optionally moving completed source files into `<watch_dir>/Source/`.

## 2. Owner & Scope
- **Owner**: `antigravity-lead` (`d:\editor`, branch `main`)
- **Exclusive Write Whitelist**:
  - `crates/nle-core/src/{model.rs,encoder.rs,lib.rs}`
  - `crates/nle-engine-ffi/src/{sys.rs,lib.rs}`
  - `crates/nle-ui/src/{commands.rs,icons.rs,home.rs,workspace.rs,studio_views.rs,encoder_view.rs,lib.rs}`
  - `crates/nle-app/src/main.rs`

## 3. Verification Gate
- `cargo check --workspace --tests` (0 warnings)
- `cargo test --workspace` (100% pass, including FFI encoder round-trip, Watch Folder stability unit test, UI Encoder view test, and App `Send to Encoder` end-to-end test)
- `cargo run -p nle-app -- --headless-smoke` (`Home->Video->Audio->Picture->Encoder->Home`)
- `cargo tree -p nle-core --depth 1` confirms strictly 4 deps; `openssl-sys` absent.
