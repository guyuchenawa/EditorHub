# EditorHub Wave-3 / Task 4 Security & Boundary Audit

**Branch:** `feat/cursor-audit-ci` (forked from `main` @ `e655170`; remote `feat/cursor-collab` was absent on GitHub)  
**Scope:** CURSOR_04 / Task 4 — audit + edge fuzz + CI/release + AI/LUT pack  
**Out of scope (lead-owned):** `crates/nle-ui/**`, `crates/nle-app/**`, `PROGRESS.md`  
**Date:** 2026-12-06 (Asia/Shanghai)

---

## 1. Executive summary

| Area | Verdict | Notes |
|------|---------|-------|
| OpenSSL / `openssl-sys` | **PASS** | `reqwest` uses `rustls-tls` only; `cargo tree -i openssl-sys` does not resolve |
| Bundle budget `<400 MiB` | **PASS (design)** | Release profile `lto=thin` + `strip`; CI stages Linux tree and asserts `<419430400` B |
| C ABI / C11 | **PASS** | Public headers are C11; CMake sets `CMAKE_C_STANDARD 11`, C++20 for engine |
| RT audio callback | **PASS** | `miniaudio_data_callback` only calls `render_mix_device`; mutex used on start/stop, not in callback |
| Credential redaction | **PASS / MEDIUM** | `SecretKey` Debug/Display redacts; `InMemoryCredentialStore` derives Debug and can leak map values in test dumps |
| `.cube` LUT parser | **MEDIUM** | `std::stof` accepts `nan`/`inf` with no `isfinite` guard (locked by edge test) |
| Plugin schema 1.0 | **PASS** | Four new manifests + reference; `{{api_key}}` required; image/audio use empty `capabilities` |
| LUT pack | **PASS** | 10 × `LUT_3D_SIZE 9`, R-fastest, dir ≈197 KiB (`<1 MiB`) |
| Wave-3 encoder APIs | **N/A on main** | No `EncoderPreset` / `EncoderQueue` / `nle_encoder_*`; concurrency edge tests deferred |

---

## 2. Red-line checklist

### 2.1 No OpenSSL

- Workspace `reqwest` features: `default-features = false`, `rustls-tls`, `json`, `stream`.
- Verification command (also in GHA):

```bash
cargo tree -i openssl-sys
# expected: non-zero exit / "package ID … did not match any packages"
```

### 2.2 Package `<400 MiB`

- `[profile.release]`: `opt-level=3`, `lto="thin"`, `strip=true`, `codegen-units=1`.
- CI `release.yml` stages `bin/ + assets/luts/ + plugins/ + docs/` and fails if staged tree ≥ 400 MiB.
- LUT directory alone must stay `<1 MiB` (CI + `edge_cases_luts`).

### 2.3 Pure C11 ABI / MinGW-friendly C++20 engine

- `include/nle_engine_c_api.h` is the sole FFI surface for Rust.
- CMake: C11 + C++20, extensions off. GHA verifies `gcc -std=c11` before building.
- Cloud CI: Ubuntu/GCC job + **Windows MinGW64** job (`msys2/setup-msys2`, CMake/CTest + cargo edge suites).
- Full GUI portable/Setup packaging remains via `scripts/package_windows.ps1` (needs FFmpeg DLLs; not run in GHA).

### 2.4 Real-time audio zero-alloc

Evidence (`cpp/nle-engine/src/audio/audio_device_miniaudio.cpp`):

- Device start/stop take `device_mutex_`.
- Callback path: null checks → `AudioEngine::render_mix_device` only — no `new`/`malloc`/`lock` in the callback body.

### 2.5 Secrets never in projects / logs

| Mechanism | Status |
|-----------|--------|
| `SecretKey` Debug/Display → `[REDACTED]` | OK |
| `redact_headers_for_log` (Authorization / x-api-key / token) | OK |
| Manifests use `value_template: "…{{api_key}}"` | OK (asserted in `edge_cases_manifests`) |
| `InMemoryCredentialStore` `#[derive(Debug)]` over `HashMap<String,String>` | **MEDIUM** — test-only store; `{:?}` dumps plaintext keys |

**Recommendation (MEDIUM):** implement a custom `Debug` for `InMemoryCredentialStore` that prints plugin ids only, or wrap values as `SecretKey`.

---

## 3. AI plugin pack (Task 4)

Added under `plugins/` (existing `openai_compat_video.json` untouched):

| ID | Role | Capabilities | Auth |
|----|------|--------------|------|
| `runway_gen3_video` | Gen-3 video | text/image-to-video | Bearer `{{api_key}}` + poll |
| `flux_pro_image` | Still image | `[]` (schema is video-only enum) | Bearer `{{api_key}}` + poll |
| `elevenlabs_sfx_audio` | SFX | `[]` | `xi-api-key: {{api_key}}` |
| `suno_music_audio` | Music | `[]` | Bearer `{{api_key}}` |

Parameter types normalized to schema enums (`slider_int` / `slider_float` / `bool` / `multiline_text` / `select`).

---

## 4. LUT pack

- Path: `assets/luts/editorhub_*.cube` (10 files).
- All declare `LUT_3D_SIZE 9` with 729 RGB triples (R-fastest).
- Aggregate size ≈ **197,741 bytes** (< 1 MiB).
- Loader: `Lut3D::from_cube_str` → `nle_lut_load_cube_memory`.

### MEDIUM — NaN / Inf triples

`color_processing.cpp` uses `std::stof` without `std::isfinite`. Edge test `nan_and_inf_cube_entries_currently_parse` documents acceptance. Hardening should reject non-finite samples with `NLE_ERR_PARSE`.

---

## 5. Edge / fuzz suites added

| File | Crate | Coverage |
|------|-------|----------|
| `crates/nle-core/tests/edge_cases_core.rs` | nle-core | 500-deep undo ring; malformed project JSON; malformed SRT |
| `crates/nle-engine-ffi/tests/edge_cases_ffi.rs` | nle-engine-ffi | Malformed `.cube` / MIDI; NaN/Inf cube behavior lock |
| `crates/nle-engine-ffi/tests/edge_cases_luts.rs` | nle-engine-ffi | Shipped LUT pack size-9 + `<1 MiB` + load |
| `crates/nle-render/tests/edge_cases_vram.rs` | nle-render | 4K reuse; 8K eviction; over-budget active textures |
| `crates/nle-plugin/tests/edge_cases_manifests.rs` | nle-plugin | Schema 1.0, `{{api_key}}`, empty caps, reject bad JSON |

**Not covered (API missing on `main`):** encoder job-queue concurrency / cancel races. Sibling encoder slices had not landed code at audit time; revisit when `nle_encoder_*` merges.

---

## 6. CI / Release

| Workflow | Purpose |
|----------|---------|
| `.github/workflows/ci.yml` | Ubuntu: C11 → CMake+CTest → cargo libs/edge → openssl-sys → LUT budget. **Windows MinGW64:** same engine CTest + edge suites. `nle-app` excluded (Linux eframe features; Windows GUI via `package_windows.ps1`). |
| `.github/workflows/release.yml` | Linux + Windows MinGW staged packs (<400 MiB); GUI Setup EXE still local `package_windows.ps1` |
| `.github/workflows/release.yml` | Tag `v*` / manual: Release lib/engine + LUT/plugin pack `<400 MiB`, upload artifact; attach to GitHub Release on tags |

---

## 7. Findings register

| ID | Severity | Finding | Status |
|----|----------|---------|--------|
| A1 | — | `openssl-sys` absent | Closed / Pass |
| A2 | — | RT audio callback allocation-free | Closed / Pass |
| A3 | MEDIUM | `.cube` parser accepts NaN/Inf via `stof` | Open (test-locked) |
| A4 | MEDIUM | `InMemoryCredentialStore` Debug can leak plaintext keys | Open (test-only surface) |
| A5 | INFO | Wave-3 encoder APIs absent; concurrency fuzz deferred | Tracked |
| A6 | INFO | `feat/cursor-collab` missing remotely; Task 4 branched from `main` | Noted |

---

## 8. Verification commands (local)

```bash
gcc -std=c11 -x c -c /dev/null -o /tmp/c11.o
cmake -S cpp/nle-engine -B cpp/nle-engine/build -G Ninja -DCMAKE_BUILD_TYPE=Release -DNLE_ENABLE_FFMPEG=OFF
cmake --build cpp/nle-engine/build --parallel && ctest --test-dir cpp/nle-engine/build --output-on-failure
cargo test --workspace
cargo tree -i openssl-sys   # must not list a package
du -sb assets/luts          # must be < 1048576
```
