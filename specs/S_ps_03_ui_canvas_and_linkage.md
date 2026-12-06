# S_ps_03: Picture Workspace UI, Interactive Canvas, Pro Shortcuts & Video/AI Linkage

## 1. Objective
Deliver a complete Classic Apple HIG Solid Dark (zero Liquid Glass) Photoshop-class **Picture Workspace** in Rust (`nle-core`, `nle-engine-ffi`, `nle-ui`, `nle-app`) backed by `S_ps_01` & `S_ps_02` C++20 engines, with seamless zero-copy Video timeline linkage and AI Inpaint/Outpaint/Cutout integration.

## 2. Architecture & File Plan
- **`crates/nle-core/src/photo.rs` (NEW)**: Pure-Rust `PhotoToolKind` (14+ tools), `PhotoSelectionOp`, `PhotoFilterKind`, `PhotoAdjustmentKind`, `PhotoBlendMode` (12 modes), `PhotoHistoryEntry`, and `PHOTO_LIVE_ASSET_URI` (strictly 4 deps maintained).
- **`crates/nle-engine-ffi`**: Safe RAII bindings for all `S_ps_01` & `S_ps_02` C11 endpoints + FFI integration test.
- **`crates/nle-ui/src/picture_workspace.rs` (NEW) + `icons.rs` + `i18n.rs` + `commands.rs` + `workspace.rs`**:
  - Always-visible **40px Left Narrow Tool Strip** (1.5px monochrome vector icons, FG/BG swatches with `X`/`D`).
  - Always-visible **34px Top Context Options Bar** (dynamic per-tool options, Filters, One-Click Subject Cutout, AI Inpaint/Outpaint, Link to Video, Export).
  - **Interactive Checkerboard Canvas**: pointer-centered wheel zoom (`10%–3200%`), `Space` drag pan, `Ctrl+0`/`Ctrl+1`, animated Marching Ants, live brush circle cursor, Crop rule-of-thirds, Free Transform 8-handle box, clean `stroke_begin/move/end`.
  - Default-visible **280px Right Inspector Dock**: `Color & Histogram` | `Properties` | `Layers` (12 blend modes, Opacity/Fill, Locks, Clipping Mask, Eye, Mask, Reorder, bottom bar) | `History`.
  - Pro shortcuts (`[`/`]`, `Ctrl+D`, `Ctrl+Shift+I`, `Ctrl+T`, `Ctrl+J`, `Ctrl+Z`/`Ctrl+Shift+Z`, `Ctrl+S`, `Ctrl+Shift+E`, `X`, `D`, `V/M/L/W/C/I/J/B/S/E/G/T/H/Z`).
- **`crates/nle-app/src/main.rs`**: Full command wiring, dirty-rect refresh, zero-copy `photo://active_document` live Video timeline link, Video -> Picture single-frame retouch round-trip, AI Inpaint/Outpaint/Text-to-Image via `nle-plugin` + `keyring`.

## 3. Verification Gate
- `cargo check --workspace --tests` (0 warnings), `cargo test --workspace` (100% pass), `--headless-smoke`, `nle-core` strictly 4 deps, `openssl-sys` absent, and `< 400 MB` Windows dual-package build.
