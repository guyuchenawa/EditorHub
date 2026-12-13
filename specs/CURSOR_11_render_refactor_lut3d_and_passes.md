# CURSOR_11: `nle-render` Modular Refactor, Real `.cube` 3D LUT GPU Cache, On-Demand HSL/Mask Passes & Release Bench Audit

- **Task ID**: `CURSOR_11`
- **Assignee**: `cursor-partner` (`D:\editorhub-cursor`, branch `feat/cursor-collab`)
- **Base Commit**: `main` after `merge(render): integrate CURSOR_10 butterfly ProRes IDCT & --native-mf bench`
- **Exclusive Write Whitelist**:
  - `crates/nle-render/**`
  - `docs/AUDIT_REPORT.md`
  *(Zero overlap with `antigravity-lead`, who owns `cpp/nle-engine/**`, `crates/nle-engine-ffi/**`, `crates/nle-app/**`, `crates/nle-ui/**`.)*

---

## 1. Modular Refactor of `crates/nle-render/src/engine.rs`
`crates/nle-render/src/engine.rs` has grown past 100 KB. Split it cleanly into:
- `crates/nle-render/src/engine/mod.rs` (public `GpuRenderEngine`, `GpuRenderError`, `FrameRenderStats`, `RenderScale`, `ScaleFilter`, `ToneMapMode`, `from_shared_adapter` / `new_headless` constructors)
- `crates/nle-render/src/engine/upload.rs` (RGBA, NV12, P010 + 8-bit fallback upload paths)
- `crates/nle-render/src/engine/prores.rs` (`upload_prores_frame`, ProRes storage buffer reuse & `prores_idct.wgsl` dispatch)
- `crates/nle-render/src/engine/composite.rs` (`render_plan`, occlusion culling, per-layer color/LUT/mask passes, tone mapping)
- `crates/nle-render/src/engine/present.rs` (readback ring, `stage_readback`, `poll_readback`, `WgpuTexturePool` stats)

Keep all existing public APIs (`lib.rs` re-exports) 100% backwards compatible and `crates/nle-render/Cargo.toml` strictly at 4 production dependencies (`nle-core`, `thiserror`, `pollster`, `wgpu`).

## 2. Real `.cube` 3D LUT GPU Upload & Cache
- Replace any placeholder/stub 3D LUT binding with real `.cube` parsing + `wgpu::TextureDimension::D3` (`Rgba16Float` or `Rgba8Unorm` with trilinear `FilterMode::Linear`) upload and LRU/hash cache in `GpuRenderEngine`.
- Ensure steady-state 4K rendering with an active 3D LUT causes **0 texture creations and 0 BindGroup rebuilds** once cached.

## 3. On-Demand HSL Secondary & Mask Passes
- Ensure secondary HSL / feathered mask passes only execute when a layer actually has non-default HSL or mask parameters (zero overhead when inactive).

## 4. Release Benchmarks & `docs/AUDIT_REPORT.md`
Run in Release mode on `D:\editorhub-cursor`:
1. `cargo run --release -p nle-render --example real_media_bench -- --native-prores` (on `D:\ysjfvpa\4k59.94fps.mov` if present)
2. `cargo run --release -p nle-render --example real_media_bench -- --native-mf` (on local H.264/HEVC MP4 if present)
Append the exact raw benchmark numbers (without overwriting historical baselines) to `docs/AUDIT_REPORT.md`.

## 5. Verification Gate
- `cargo check -p nle-render --tests` (0 warnings)
- `cargo test -p nle-render` (all tests pass, including `prores_idct_tests` `<= 1 LSB` and `vram_4k_steady`)
- `cargo tree -p nle-render` (4 prod deps, no `openssl-sys`)
