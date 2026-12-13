# CURSOR_10: Phase 2 GPU IDCT Optimization & Native MF Benchmark (`crates/nle-render`)

- **task_id**: `CURSOR_10`
- **assignee**: `cursor-partner` (`D:\editorhub-cursor`, branch `feat/cursor-collab`, fast-forwarded to `main` `b883532`)
- **base_commit**: `b883532`

## Exclusive File Write Whitelist (Zero-Conflict Scope)
You may ONLY modify:
- `crates/nle-render/src/shaders/prores_idct.wgsl`
- `crates/nle-render/src/pipeline_cache.rs`
- `crates/nle-render/src/engine.rs`
- `crates/nle-render/examples/real_media_bench.rs`
- `crates/nle-render/tests/prores_idct_tests.rs`
- `crates/nle-render/tests/vram_4k_steady.rs`

Do NOT edit `cpp/nle-engine/**` or `crates/nle-engine-ffi/**` (owned by `antigravity-lead` for Phase 2 Media Foundation decoder).

## Objectives
1. **Optimize `prores_idct.wgsl` + `GpuRenderEngine`**:
   - Reduce 4K `gpu_sync_avg_ms` from `160.88 ms` toward `< 30 ms` (e.g. `var<workgroup>` shared-memory separable 1D butterfly IDCT, coalesced reads, single-pass output to `WgpuTexturePool` pooled texture) while preserving `<= 1 LSB` IDCT accuracy and `evictions == 0`.
2. **Add `--native-mf` Benchmark Switch (`real_media_bench.rs`)**:
   - Once `antigravity-lead` commits `NativeMediaDecoder` on `main`, wire `--native-mf` to decode H.264/HEVC NV12 frames via OS-native Media Foundation (`NLE_ENABLE_FFMPEG=OFF`) and upload directly to `GpuRenderEngine::upload_nv12_frame`.
3. **Hard Guardrails**:
   - Zero FFmpeg headers/libs/DLLs (`NLE_ENABLE_FFMPEG=OFF`).
   - Keep `nle-render` production dependencies strictly `nle-core`, `thiserror`, `pollster`, `wgpu`.
   - Zero compiler warnings (`cargo check --workspace --tests` + `cargo test -p nle-render`).
