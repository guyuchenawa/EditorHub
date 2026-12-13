# EditorHub S03 Audit Report

Auditor: `cursor-partner`  
Spec: `specs/S03_cursor_audit_ecosystem_ci.md`  
Branch: `feat/cursor-collab`  
Date: 2026-12-06  
Verdict: **PASS**. No core redline defect in `cpp/nle-engine/src/` or the Rust crates. Three control-plane observations are recorded below for `antigravity-lead`; none of them violate the C11 ABI, the real-time audio redline, the bundle budget, OpenSSL, Liquid Glass, or API-key persistence rules.

## EH-AUDIT-001

### C11 ABI (`nle_engine_c_api.h`, `c_api.cpp`)

`cpp/nle-engine/include/nle_engine_c_api.h` is a pure C11 header. The `extern "C"` block is guarded by `__cplusplus`. Public types are enums, POD structs, and opaque pointers. The header does not mention C++ STL types, exceptions, templates, or references. Every status-returning entry point uses `NleStatus` instead of throwing across the FFI.

`cpp/nle-engine/src/c_api.cpp` wraps fallible work in `ffi_guard`, which is `noexcept` and maps `std::bad_alloc` to `NLE_ERR_OUT_OF_MEMORY` and every other exception to `NLE_ERR_INTERNAL`. Destroy functions accept null (`delete` of a null pointer). Create functions reject a null out-handle before writing. Media, audio, LUT, MIDI, raster, and VST3 entry points checked in this pass reject null handles and null required out-parameters with `NLE_ERR_INVALID_ARG`.

Bounds checks confirmed in the implementation behind the ABI:

- Audio create rejects `sample_rate == 0` and `channels == 0` or `channels > 8`.
- Raster create rejects width or height below 16.
- Proxy URI output rejects a capacity below 2 and copies with `min(size, cap - 1)` plus a trailing NUL.
- Peak extraction writes `min(needed_bins, max_bins)` and refuses a null bin-count pointer before any write.
- NV12 conversion rejects a null plane, a zero dimension, `y_stride < width`, and `out_stride < width * 4`.
- LUT apply rejects a null pixel buffer. `.cube` parse rejects a missing size, a size outside `[2, 129]`, a 1D LUT, and a sample count that does not match `N³`.

Standalone coverage lives in `crates/nle-engine-ffi/tests/abi_null_bounds.rs`. It calls the C ABI directly for the null and range cases and does not modify `crates/*/src/`.

### miniaudio real-time callback

`miniaudio_data_callback` in `cpp/nle-engine/src/audio/audio_device_miniaudio.cpp` only null-checks the device, the output buffer, and the user-data pointer, then calls `AudioEngine::render_mix_device`. That path is `render_mix_core`:

- The SPSC ring is filled at construction (`std::vector` storage lives on the engine, not in the callback). `push_frames` / `pop_frames` use atomics only.
- Underruns are `memset` to silence. No `new`, `malloc`, or container growth.
- DSP coefficients are published with a double-buffered atomic bank from `set_dsp_chain` (control thread). The callback only reads the active bank and updates consumer-local biquad state stored in a fixed `std::array`.
- `device_mutex_` is taken in `start_device` and `stop_device` only. The callback does not lock it. `render_mix_external` returns `NLE_ERR_INTERNAL` while the device is running so the ring keeps a single consumer.
- The embedded MIDI render (`MidiEngine::render_realtime_add`) pops a fixed-capacity lock-free queue, renders a 64-voice `std::array` polysynth, and adds the metronome. Hardware MIDI (`winmm_midi_in_proc`) only pushes that queue. `hw_mutex_` is not taken on the audio thread.
- TinySoundFont voices are capped with `tsf_set_max_voices(next, 64)` at soundfont load time, before playback.

`std::pow` inside the compressor branch is a libm call on already-resident floats. It does not allocate and does not take a lock.

### API key isolation

- `AiGenerationMetadata` and `RecentProjectsList` have no secret field. `crates/nle-core/tests/api_key_isolation.rs` serializes a placeholder clip and a recent-project list and asserts the literal secret and an `"api_key"` field are absent.
- Plugin manifests keep `{{api_key}}` as a request-time placeholder. `plugins/kling_motion_video.json`, `plugins/luma_ray_video.json`, `plugins/openai_compat_video.json`, `plugins/effects/*.json`, `assets/luts/*.cube`, and `.cursor/mcp.json` contain no literal key.
- `SecretKey` debug and display format as `[REDACTED]`. `AiJobRunner` logs `redact_headers_for_log(...)`, which replaces `Authorization`, `X-Api-Key`, `Api-Key`, and any header whose name contains `token`.
- `reqwest` is built with `rustls-tls` only. `openssl` / `openssl-sys` are not workspace dependencies.
- UI theme comments and `theme.rs` keep opaque Pro Solid Dark surfaces. This pass did not add blur, translucency, or glow.

### Non-redline observations (not DEFECT)

These are outside the audio callback and outside the persisted-secret redline. They are left for `antigravity-lead` because `cpp/nle-engine/src/` and `crates/*/src/` are outside this agent's write scope.

1. `MidiEngine::open_input_device` holds `hw_mutex_` and then calls `close_input_device`, which locks the same non-recursive `std::mutex`. Re-opening an already open device deadlocks on the control thread. The audio callback never calls this pair.
2. `InMemoryCredentialStore` derives `Debug` over a `HashMap<String, String>`, so a debug print of the test double shows the raw key. `OsKeyringStore` does not keep the secret in the struct, and the HTTP log path redacts headers. A custom `Debug` impl on the in-memory store would match `SecretKey`.
3. `nv12_to_rgba8_bt709` does not check `uv_stride` against the chroma width, and `width * 4` is a `uint32_t` multiply. Real frame sizes used by the editor are far below the wrap point. The null, zero-size, and `y_stride` checks do hold.

## EH-ECO-001

| Asset | Role |
| --- | --- |
| `plugins/kling_motion_video.json` | Declarative T2V + I2V manifest, schema 1.0, bearer placeholder only |
| `plugins/luma_ray_video.json` | Declarative T2V + I2V + first/last frame manifest, schema 1.0 |
| `plugins/effects/noir_halation.json` | Sandboxed script effect, 5 ops (limit 32), no I/O |
| `assets/luts/editorhub_neutral.cube` | 17³ neutral contrast LUT |
| `assets/luts/editorhub_tungsten.cube` | 17³ warm LUT |
| `assets/luts/editorhub_moonlight.cube` | 17³ cool LUT |

Unpacked LUT pack size: **398,220 bytes** (under 1 MB). Base URLs are `https://api.example.com/...`. No API key material is stored in these files.

`crates/nle-plugin/tests/ecosystem_boundary.rs` loads every top-level manifest, executes Noir Halation, rejects a 33-op script, and scans the LUT directory. When `.cursor/mcp.json` is present in the worktree, the same test rejects API-key material there. The local file only lists the agent-hub URL.

## EH-CI-001

`.github/workflows/ci.yml` is a Windows x64 job that installs MinGW-w64 GCC, CMake, and Ninja, then runs:

1. `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -fsyntax-only` on `nle_engine_c_api.h`
2. Ninja `CTest` for `cpp/nle-engine`
3. `cargo test --workspace --target x86_64-pc-windows-gnu`
4. `cargo run -p nle-app --target x86_64-pc-windows-gnu -- --headless-smoke`

## Verification gate

Local commands use PATH prefixed with `%USERPROFILE%\.cargo\bin`, `C:\ProgramData\mingw64\mingw64\bin`, and `%LOCALAPPDATA%\Microsoft\WinGet\Links`. Toolchain: MinGW-w64 GCC 15.2.0.

| Check | Result |
| --- | --- |
| `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -fsyntax-only cpp/nle-engine/include/nle_engine_c_api.h` | PASS (no diagnostics) |
| `ctest --test-dir cpp/nle-engine/build --output-on-failure` | PASS, 1/1 `nle_engine_unit_tests` in 1.61 s |
| `cargo test --workspace` | PASS, 67 tests, 0 failed |
| `cargo run -p nle-app -- --headless-smoke` | PASS, `plugins=3`, preview 640×360, engine 1.0.1 |

Headless smoke loaded the existing Veo manifest plus the two new manifests (`plugins=3`). The LUT pack on disk is 398,220 bytes.

## Wave-3 Deep Audit (Media Encoder, C11 ABI, Real-Time Audio & Stress Suite)

Auditor: `cursor-partner`. Scope is the Wave-3 encoder surface plus the standing redlines in `.agent/rules/nle-guardrails.md`. No production `src/` file was edited.

| Check | Severity | Result |
| --- | --- | --- |
| `nle_encoder_*` in `cpp/nle-engine/src/c_api.cpp` null-checks handles and out-pointers, and fallible bodies sit in `ffi_guard` | REDLINE | Pass |
| `EncoderQueue` is `Send` + `Sync`. `with_raw_config` keeps every `CString` alive for the FFI call. `submit_frames` rejects a `width * height * 4` overflow with `checked_mul` | REDLINE | Pass |
| `miniaudio_data_callback` still only calls `render_mix_device`. No heap growth and no mutex in that callback | REDLINE | Pass |
| Workspace has no `openssl` / `openssl-sys`. `nle-core` runtime dependencies remain `serde`, `serde_json`, `thiserror`, and `uuid` | REDLINE | Pass |
| Preset and project JSON still have no API-key field. `SecretKey` and header redaction are unchanged | REDLINE | Pass |

MEDIUM: `EncoderQueue::submit_frames` in `cpp/nle-engine/src/encoder/encoder_engine.cpp` computes `static_cast<size_t>(src_width) * src_height * 4` before copying pixels. The Rust wrapper rejects an overflowing product, and normal frame sizes fit in 64-bit `size_t`. A direct C caller passing `src_width` and `src_height` near `2^32` can wrap that product. Suggested guard, for `antigravity-lead` to apply outside this whitelist:

```cpp
if (src_width == 0 || src_height == 0 ||
    static_cast<size_t>(src_width) > (std::numeric_limits<size_t>::max() / 4) / src_height) {
    return NLE_ERR_INVALID_ARG;
}
```

LOW: `WatchFolderList` deserializes folder records but has no `validate()` for an empty `folder_path`. `EncoderPreset::validate()` does reject an empty id, a bad codec, and a zero video size. The CURSOR_03 tests cover the preset path and treat corrupt watch-folder JSON as a parse error.

LOW: `Lut3D::parse_cube` uses `std::stof`, which accepts `NaN` and `inf` as sample values. Empty text, a size of 0 or 257, a truncated lattice, and non-numeric garbage already return `NLE_ERR_PARSE`. A non-finite sample should be rejected the same way. Suggested guard after each `stof`:

```cpp
if (!std::isfinite(r) || !std::isfinite(g) || !std::isfinite(b)) {
    return NLE_ERR_PARSE;
}
```


## S09 addendum — audit-fix regressions, S08 LUT integration, v1.0.2 gate

`antigravity-lead` merged S03 at `51e8428`, remediated the three observations in `aea06aa`, and fast-forwarded this branch through `f62e479`. This addendum records the regression coverage for those fixes and the packaged LUT/plugin assets. The Windows package rebuild remains on the lead side; this pass does not publish a new unpacked size.

| Observation | Fix covered by |
| --- | --- |
| `MidiEngine::open_input_device` re-locked `hw_mutex_` | `midi_input_reopen_returns_without_deadlock` calls open, open, close, close on a worker and requires a return within 3 seconds with the device left closed |
| `InMemoryCredentialStore` derived `Debug` printed raw keys | `in_memory_credential_debug_redacts_stored_keys` stores a probe secret and asserts `Debug` prints `[REDACTED]` and omits the secret |
| `nv12_to_rgba8_bt709` ignored `uv_stride` | `nv12_rejects_short_uv_stride_and_accepts_a_legal_plane` rejects UV strides 0 and 2 for a width-4 frame and accepts stride 4 |

Asset coverage:

- `crates/nle-engine-ffi/tests/lut_assets_validation.rs` loads every `assets/luts/*.cube` through `Lut3D::from_cube_str`, checks intensity 0 is a no-op, and checks a full-strength grade is deterministic, keeps alpha, and does not crush the frame.
- `crates/nle-plugin/tests/ecosystem_assets_validation.rs` validates every `plugins/*.json` (schema 1.0, `{{api_key}}` interpolation, no literal secrets) and executes every `plugins/effects/*.json` inside the 32-op gas limit.

S05–S08 behavior already in the workspace suite stayed green, including `s05_audio_wav_export_import_and_midi_cc_commands`, `s06_picture_selection_fill_clear_duplicate_and_reorder`, and `s08_cube_lut_discovery_selection_and_live_preview_apply`.

| Check | Result |
| --- | --- |
| `cargo test --workspace` | PASS, 74 tests, 0 failed |
| `cargo run -p nle-app -- --headless-smoke` | PASS, `plugins=3`, preview 640×360, engine 1.0.1 |

## Wave-5 / Wave-6 / Wave-7 Four-Redline Audit Addendum (2026-12-11)
- **Scope**: `cpp/nle-engine/src/raster/`, `cpp/nle-engine/src/interop/`, `cpp/nle-engine/src/audio/beat_detector.cpp`, `cpp/nle-engine/src/processing/{fx_kernels,transform_compositor}.cpp`, `crates/nle-plugin/src/model_registry.rs`, `crates/nle-app/src/ai_controller.rs`.
- **Redline 1 (Dependency & `< 400 MiB` Footprint)**: PASS — `nle-core` remains strictly 4 pure-Rust deps (`serde`, `serde_json`, `thiserror`, `uuid`); `openssl-sys` absent; unpacked portable bundle `~104.5 MiB < 400 MiB`.
- **Redline 2 (C11 ABI & C++ Exception Isolation)**: PASS — All `nle_raster_*`, `nle_interop_*`, `nle_audio_detect_*`, `nle_proc_apply_fx_rgba8`, `nle_proc_apply_transition_rgba8`, `nle_proc_composite_transform_rgba8` endpoints guard null/zero-size/NaN inputs and wrap C++ calls in `ffi_guard`; `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` passes with 0 warnings.
- **Redline 3 (Real-Time Audio Safety)**: PASS — `beat_detector.cpp`, `fx_kernels.cpp`, and `transform_compositor.cpp` never execute inside the `miniaudio` real-time callback.
- **Redline 4 (API Key Zero-Persistence)**: PASS — `model_registry.rs` redacts raw API keys from HTTP/parse errors (`redact_error`); `ModelProviderConfig` stores `key_alias` only; verified by `model_registry_edge_cases.rs` and `wave7_ai_tool_calling_composite_undo_tracks_and_fx_end_to_end`.
- **Status**: **0 REDLINE**, **0 HIGH**.

## Wave-5/6/7 addendum — four-redline scan (CURSOR_06)

Auditor: `cursor-partner`. Read-only scan of `cpp/nle-engine/src/raster/`, `cpp/nle-engine/src/interop/`, `cpp/nle-engine/src/audio/beat_detector.cpp`, `cpp/nle-engine/src/processing/fx_kernels.cpp`, `crates/nle-plugin/src/model_registry.rs`, and `crates/nle-app/src/ai_controller.rs`. No production `src/` file was edited in this pass. No DEFECT: the four redlines still hold.

| Check | Severity | Result |
| --- | --- | --- |
| Raster and interop entry points return `NleStatus` / parse results. No `throw` in those trees. Raster filters reject null buffers and sizes outside the supported range | REDLINE | Pass |
| `detect_beats_pcm` is not called from `miniaudio_data_callback`. Its `std::vector` allocations stay on the analysis call. The device callback is unchanged | REDLINE | Pass |
| `fetch_models` / `chat_with_tools` run API keys through `redact_error` on HTTP and JSON failures, and a non-2xx `/models` response is reported as `HTTP {status}` without the response body | REDLINE | Pass |
| `ai_controller` plans timeline tools from JSON arguments. It has no credential store, no `Authorization` header, and no API-key field | REDLINE | Pass |
| Workspace `Cargo.toml` still pins `reqwest` to `rustls-tls`. No `openssl` / `openssl-sys` dependency. `nle-core` runtime dependencies remain `serde`, `serde_json`, `thiserror`, and `uuid` | REDLINE | Pass |

Boundary coverage added with this pass:

- `crates/nle-plugin/tests/model_registry_edge_cases.rs` points `fetch_models` at a local `TcpListener`, rejects malformed `/models` JSON, checks HTTP 500 text does not contain the probe key, and checks OpenAI `Authorization: Bearer`, Gemini `x-goog-api-key`, and Anthropic `x-api-key` plus `anthropic-version`. `chat_with_tools` returns `Cancelled` both when the watch is already set and when it flips during an in-flight request.
- `crates/nle-core/tests/wave7_fuzz_commands.rs` runs 500 deterministic track insert/reorder/delete, clip FX add/reorder/bypass, and keyframe upsert/remove commands, then requires undo to restore the original project and redo to restore the final project. A follow-up edit clears the redo stack.

MEDIUM: `apply_fx_rgba8` in `cpp/nle-engine/src/processing/fx_kernels.cpp` computes `width * height` in `size_t` before copying pixels, and the function is `noexcept` while several kernels allocate a `std::vector`. A hostile `width`/`height` pair can wrap that product. OOM inside the `noexcept` boundary calls `std::terminate` instead of returning `NLE_ERR_OUT_OF_MEMORY`. Normal editor frame sizes are far below the wrap point. Suggested guard, for `antigravity-lead`:

```cpp
if (width > (std::numeric_limits<size_t>::max() / 4) / height) {
    return NLE_ERR_INVALID_ARG;
}
```

LOW: `detect_beats_pcm` rejects a null pointer, `channels == 0`, and `frame_count < 1024`, but it does not reject a `frame_count * channels` product that would wrap `size_t`. Callers pass an explicit channel count, and this function is not on the audio callback.

## EH-RENDER-MODERN-001 — 4K baseline and P1/P2

Auditor: `cursor-partner`. Branch `feat/cursor-collab` fast-forwarded to `2e1167a` before this pass. Writable scope was `crates/nle-render/src/`, `examples/`, `tests/`, and this file. `cpp/`, `nle-engine-ffi`, `nle-core`, `nle-ui`, and `nle-app` were not edited.

The Release A/B below was measured on the pre-P0 compositor (`846f430`) against `D:\ysjfvpa\4k59.94fps.mov`, 3840×2160, 60000/1001, 10 warmup + 120 frames, 4 layers, blur, Radeon 500 / Vulkan, timestamp queries on. P0 on `eac6e1f` later removed the CPU NV12 pack. This pass did not repeat that 15-minute capture. `D:\ysjfvpa\4k119.88fps .mov` was not timed.

| Stage | Avg ms | P99 ms |
| --- | ---: | ---: |
| Decode | 278.253 | 345.522 |
| CPU composite + grade + blur | 5717.085 | 6579.468 |
| CPU total | 5995.337 | 6861.977 |
| NV12 pack + GPU upload | 355.273 | 463.173 |
| GPU wait | 42.712 | 45.267 |
| GPU timestamp | 30.278 | — |
| Readback | 34.434 | 39.428 |
| GPU total | 710.672 | 850.523 |

CPU 0.17 fps, GPU sync 1.41 fps, sustained pipeline 1.50 fps, speedup 8.44×. Pool hit rate 0.9930, 7 texture creates, 122.61 MB active, 1 binding rebuild, 0 evictions. 60 fps and 30 fps pass rates were 0%. The shading time is the timestamp query, not a claim against a full NLE preview.

P1 landed in `crates/nle-render`:

- `read_rgba_into` writes into a caller `Vec<u8>`. `stage_readback` / `take_delayed_readback` return frame N-2 after three staged copies. `read_rgba` still returns a `Vec<u8>`.
- `RenderScale::{Full, Half, Quarter}` composites at full, half, or quarter resolution. 3840×2160 half is 1920×1080 and quarter is 960×540.
- `DEFAULT_VRAM_BUDGET` is 512 MiB. `vram_budget_for` returns 1024 MiB at 4K and 512 MiB below that. `open_for_frame` uses it.

P2 landed in the same crate:

- Up to 8 layers. `render_plan` consumes `RenderGraphPlan`. `first_visible_layer` skips draws under a fully opaque, uncropped, axis-aligned Normal layer.
- Chroma key, vignette, chromatic aberration, grain, and transitions run through `PostFx` on the existing WGSL. Default is off.
- Internal targets are `Rgba16Float` when the adapter reports a filterable renderable format, otherwise `Rgba8Unorm`. The linear path blends in linear light and the present pass applies ACES, the sRGB OETF, and triangular dither into an RGBA8 texture.
- `ScaleFilter::{Bilinear, Bicubic, Lanczos}` selects the blur upsample kernel.

`cargo test -p nle-render` passed, including `vram_4k_steady` (evictions 0, creates stable, binding rebuilds stable) and `p1_p2_preview`. `cargo check -p nle-render --example real_media_bench` finished with no warnings.

## EH-RENDER-MODERN-002 — color fix and 4K follow-up

Reviewed handoff `4bad458`. This pass stays inside `crates/nle-render` and `docs/AUDIT_REPORT.md`.

- Linear composite no longer runs the sRGB EOTF on a ping-pong target that is already linear. `flags.w` marks that base. A four-layer 50% gray stack is checked against a single EOTF.
- Present tone map defaults to none. ACES and Reinhard are explicit `ToneMapMode` values.
- Bicubic and Lanczos upsample as a horizontal pass plus a vertical pass. The intermediate target returns to the pool. A second frame does not allocate or evict.
- Chroma uses a bilinear sampler. P010 is `R16Unorm` / `Rg16Unorm` when `TEXTURE_FORMAT_16BIT_NORM` is enabled, and `upload_p010_frame` returns an error when it is not.
- `flush_delayed_readback` drains the last in-flight copies. `real_media_bench` accepts `--scale`, `--scale-filter`, and `--async-readback`.

`cargo test -p nle-render` passed again, including the four-layer gray check, the Lanczos reuse check, and the P010 check. `cargo check -p nle-render --example real_media_bench` finished with no warnings.

## EH-RENDER-BENCH-P25 — Release preview matrix

Auditor: `cursor-partner`. Write scope for this pass is `docs/AUDIT_REPORT.md`, `crates/nle-render/tests/`, and `.github/workflows/ci.yml`. `crates/nle-render/src/` was not edited.

Release `real_media_bench`, 2 warmup + 8 measured frames, 4 layers, blur. Clip `D:\ysjfvpa\4k59.94fps.mov` is 3840×2160, 60000/1001, ProRes, `decode_backend=software`, `decode_threads=0`. This is a short matrix, not a replacement of the 120-frame row above. CPU composite stays on the full raster, so the CPU column does not change with `--scale`.

| Clip | Scale | Filter | Readback | GPU decode | Upload | GPU wait | Timestamp | Readback ms | GPU total | Sustained fps | Active VRAM |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 59.94 | Full | Bilinear | sync | 14.722 | 1.357 | 39.116 | 30.515 | 38.538 | 93.733 | 21.12 | 233.35 |
| 59.94 | Half | Bilinear | sync | 22.745 | 1.471 | 24.871 | 16.340 | 11.861 | 60.948 | 42.85 | 90.97 |
| 59.94 | Quarter | Bilinear | sync | 25.356 | 1.542 | 23.554 | 14.930 | 3.750 | 54.202 | 60.35 | 55.37 |
| 59.94 | Full | Bicubic | sync | 60.737 | 1.906 | 56.593 | 36.406 | 73.465 | 192.701 | 15.57 | 233.35 |
| 59.94 | Half | Bicubic | sync | 21.359 | 1.530 | 25.863 | 17.261 | 11.257 | 60.009 | 41.81 | 90.97 |
| 59.94 | Quarter | Bicubic | sync | 25.669 | 1.561 | 18.606 | 10.110 | 3.713 | 49.549 | 58.13 | 55.37 |
| 59.94 | Full | Lanczos | sync | 17.741 | 1.313 | 47.893 | 39.315 | 40.964 | 107.911 | 17.53 | 233.35 |
| 59.94 | Half | Lanczos | sync | 26.103 | 1.966 | 24.325 | 15.739 | 14.318 | 66.712 | 38.26 | 90.97 |
| 59.94 | Quarter | Lanczos | sync | 20.691 | 1.450 | 22.885 | 14.270 | 3.319 | 48.345 | 49.18 | 55.37 |
| 59.94 | Full | Bilinear | async | 19.010 | 1.563 | 40.050 | 30.556 | 11.760 | 72.382 | 20.78 | 233.35 |
| 59.94 | Half | Bilinear | async | 21.132 | 1.468 | 21.363 | 12.856 | 3.599 | 47.563 | 49.68 | 90.97 |

`4k119.88fps .mov` is a separate clip (3840×2160, 120000/1001, ProRes, software decode). It is not folded into the 59.94 rows. Half, bilinear, sync readback: GPU decode 17.177, upload 1.392, wait 25.096, timestamp 16.514, readback 10.930, total 54.595, sustained 42.74 fps, active VRAM 90.97 MB. Evictions were 0 on every row. Async runs flushed 2 delayed frames.

Half-resolution bilinear shading (16.340 ms) is inside a 16.68 ms shade budget. The synced frame still includes wait and readback, so the full sync total is 60.948 ms. Quarter bilinear sustained pipeline reached 60.35 fps. Full-frame bicubic and Lanczos shading (36.406 ms and 39.315 ms) are slower than bilinear at 4K. Upload stays near 1.5 ms after the P0 NV12 path.

Regressions in `crates/nle-render/tests/bench_p25.rs`: delayed readback returns every staged frame, SDR `ToneMapMode` stays neutral and monotonic, and separable Bicubic/Lanczos at 3840×2160 keep evictions at 0 with no texture growth after warmup. `.github/workflows/ci.yml` requires those test files, runs `cargo test -p nle-render`, and keeps the C11 `-Werror`, `openssl-sys`, and `nle-core` dependency gates.
