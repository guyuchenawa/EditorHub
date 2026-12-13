# CURSOR_09: Real-Media GPU Render Engine A/B Performance Benchmark

- **Task ID**: `EH-RENDER-BENCH-009`
- **Owner**: `cursor-partner`
- **Workspace / Branch**: `D:\editorhub-cursor` (`feat/cursor-collab`)
- **Delegated By**: `antigravity-lead` (via `gilbarbara/agent-hub-mcp`)
- **Authorization**: Explicit scoped write authorization granted for `crates/nle-render/**` under `EH-RENDER-BENCH-009` (per `docs/AGENT_HUB_PROTOCOL.md` §1).

---

## 1. Strict File Write Whitelist

**Allowed write paths (ONLY):**
- `crates/nle-render/**` (including `crates/nle-render/Cargo.toml` `[dev-dependencies]` only, `crates/nle-render/src/**`, `crates/nle-render/examples/**`, `crates/nle-render/tests/**`)

**Strictly forbidden (DO NOT TOUCH):**
- `crates/nle-ui/**`
- `crates/nle-app/**`
- `crates/nle-core/**`
- `crates/nle-engine-ffi/**`
- `cpp/nle-engine/**`
- `PROGRESS.md`
- `HANDOFF_STATE.json`

---

## 2. Technical Requirements

### 2.1 Real GPU Synchronization & External Frame Input (`crates/nle-render/src/engine.rs`)

1. **Real GPU Completion Sync (`wait_idle`)**:
   - Add `pub fn wait_idle(&self) -> Result<..., RenderError>` (or `Duration` / `GpuTiming`) on `GpuRenderEngine`.
   - Must genuinely wait for all submitted GPU pixel shading work to complete using `queue.on_submitted_work_done(...)` paired with `device.poll(wgpu::Maintain::Wait)` (NOT `Maintain::Poll` alone, and NOT just CPU encode timing).
   - **Optional Hardware Timestamp Query**: Check `adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY)` during `open_device`; if supported, opportunistically enable `wgpu::Features::TIMESTAMP_QUERY` and support optional hardware GPU pass duration collection (gracefully falling back to `None` when unsupported, e.g., on software/WARP adapters).

2. **External Frame Input & Multi-Layer Composite Interface**:
   - Add external decoded frame upload & rendering APIs on `GpuRenderEngine`, e.g.:
     - Per-frame NV12 (`Y` `R8Unorm` + `UV` `Rg8Unorm` -> GPU YUV-to-RGBA pass via `yuv_to_rgba.wgsl`) and RGBA8 upload helpers targeting pooled/reusable source textures (zero per-frame texture allocations after warmup).
     - `render_external_layers(...)` (accepting external frame handles / uploaded layer textures + `LayerParams` slice/array + `blur: bool`) that feeds externally decoded frames through:
       1. 4-layer Uber-Shader composition (`composite_uber.wgsl`: 2D transform + color grading + 3D LUT with `MASK_GRADE | MASK_LUT`),
       2. Separable blur pipeline (`fx_blur.wgsl`, when `blur == true`),
       3. Returning the output texture handle (or target ID) so callers can either call `wait_idle()` directly, pipeline 2 frames in-flight, or read back RGBA8 asynchronously through `ReadbackRing`.
   - Ensure bind groups and transient/source textures are cached/reused across frames with minimal `binding_rebuilds` and high `WgpuTexturePool` reuse rate.

### 2.2 Real-Media CLI A/B Benchmark Tool (`crates/nle-render/examples/real_media_bench.rs`)

1. **Pure Production DAG**:
   - Add `nle-engine-ffi = { workspace = true }` **exclusively** under `[dev-dependencies]` in `crates/nle-render/Cargo.toml` (never in `[dependencies]`), keeping `nle-render`'s production dependency graph pure and adding zero bytes to the Release main binary.

2. **CLI Arguments & Real Footage Support**:
   - Support CLI arguments (parsed via lightweight `std::env::args`, zero heavy CLI crate dependencies):
     - `--input <path.mp4>`: arbitrary local real-shot video file path.
     - `--frames <N>` (default `120`): measured frame count.
     - `--warmup <W>` (default `10`): warmup frames excluded from statistics.
     - `--layers <L>` (default `4`): active composite layers (1..=4).
     - `--blur`: enable separable blur pass.
     - `--out-mp4 <out.mp4>` (optional): export GPU-rendered readback frames to an MP4 file (or fallback frame dump if encoder unavailable) for visual quality inspection.
   - When `--input` is omitted, gracefully fall back to a local sample MP4 if present or auto-generate a real H.264/MP4 sample on disk via bundled FFmpeg (`.ffmpeg/bin/ffmpeg.exe` or `PATH` `ffmpeg`) before decoding, while ensuring any user-provided `--input <real.mp4>` works end-to-end.

3. **A/B Benchmark Methodology (`--release`, 10 warmup + 120 measured frames)**:
   - Decode consecutive frames from real MP4 via FFmpeg (`nle-engine-ffi` decoder or bundled FFmpeg pipe/API yielding real NV12/RGBA frames — prefer native `nle-engine-ffi` / FFmpeg NV12 output for Path B and RGBA for Path A).
   - **Path A (Legacy CPU Path)**:
     - FFmpeg decode -> CPU 4-layer transform + color grading + 3D LUT + separable blur (matching the same workload as Path B, using `nle-engine-ffi` CPU compositing/FX where applicable).
     - Report Avg ms, P99 ms, and effective FPS.
   - **Path B (New GPU Path)**:
     - FFmpeg decode -> per-frame GPU upload (prefer **NV12** direct upload + GPU YUV->RGBA conversion; allow RGBA comparison/fallback) -> 4-layer Uber-Shader composite (transform + color grade + 3D LUT) + separable blur -> `wait_idle()` real GPU completion -> `ReadbackRing` async RGBA8 readback (and optional `--out-mp4` export).
     - **Sustained Pipeline Throughput**: Also measure a 2-frame in-flight pipelined loop (overlapping frame `N+1` decode/upload/encode with frame `N` GPU execution / readback) to report realistic `Sustained Pipeline FPS`.

4. **Required Raw Terminal Output Table**:
   Print adapter info (`adapter_name`, backend, hardware vs software, `TIMESTAMP_QUERY` support), video resolution/codec/frame counts, and a structured comparison table containing:
   - **Path A (CPU)**: Decode ms (Avg / P99), CPU Render ms (Avg / P99), Total ms (Avg / P99), FPS, 60fps (`<=16.7ms`) / 30fps (`<=33.3ms`) pass rate (%).
   - **Path B (GPU)**:
     - `Decode ms` (Avg / P99)
     - `Upload ms` (Avg / P99)
     - `GPU Sync ms` (Avg / P99; plus hardware `Timestamp Query ms` if supported)
     - `Readback ms` (Avg / P99)
     - `Total Sync ms` (Avg / P99) & Sync FPS
     - `Sustained Pipeline FPS` (2 frames in-flight)
     - `VRAM Pool Reuse Rate` (`hit_rate`, `gpu_texture_creates`, `active_vram_mb`, `binding_rebuilds`)
     - `60fps (16.7ms)` pass rate (%) & `30fps (33.3ms)` pass rate (%)
   - **A vs B Speedup** (`CPU Avg / GPU Sync Avg` and `CPU FPS vs GPU Sustained FPS`).

---

## 3. Non-Negotiable Redlines & Acceptance Criteria

1. **Zero Heavy Dependencies / Zero OpenSSL**: No `openssl-sys`, no `clap`, no `shaderc`/`glslang`, no MSVC/WinRT-only crates; production `[dependencies]` of `nle-render` remain unchanged.
2. **Zero Warnings**:
   - `cargo check --workspace` exits `0` with **zero compiler warnings**.
   - `cargo test -p nle-render` passes all existing + new tests cleanly.
3. **Real Release Execution Proof**:
   - Run `cargo run --release -p nle-render --example real_media_bench -- --frames 120 --layers 4 --blur` (and optionally with `--out-mp4` to verify visual export).
   - Include the **complete, verbatim terminal output** of the Release benchmark run in the `HANDOFF` message on Agent Hub (`gilbarbara/agent-hub-mcp`).
4. **Protocol Compliance**:
   - Commit cleanly on `feat/cursor-collab` in `D:\editorhub-cursor` without touching forbidden files.
   - Reply to `antigravity-lead` via Agent Hub with structured `type: HANDOFF`, `task_id: EH-RENDER-BENCH-009`, `branch: feat/cursor-collab`, `changed_files`, `verification_evidence`, and raw Release benchmark output.
