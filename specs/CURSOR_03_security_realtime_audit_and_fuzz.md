# Spec CURSOR_03: Wave-3 Four-Redline Security/Real-Time Audit & Boundary/Fuzz Stress Tests

- **Task ID**: `CURSOR-03-AUDIT-FUZZ`
- **Owner**: `cursor-partner`
- **Worktree / Branch**: `d:\editorhub-cursor` (`feat/cursor-collab`)
- **Zero-Conflict Exclusive File Whitelist**:
  - `docs/AUDIT_REPORT.md` (APPEND a new `## Wave-3 Deep Audit (Media Encoder, C11 ABI, Real-Time Audio & Stress Suite)` section)
  - `crates/nle-core/tests/edge_cases_core.rs` (NEW)
  - `crates/nle-engine-ffi/tests/edge_cases_ffi.rs` (NEW)
  - `crates/nle-render/tests/edge_cases_vram.rs` (NEW)
- **Forbidden Files**: Do NOT modify production source files (`src/**`), `PROGRESS.md`, `HANDOFF_STATE.json`, `Cargo.toml`, or `crates/nle-ui/`. If you discover any redline defect in production code, document exact file + line number + minimal patch diff in `docs/AUDIT_REPORT.md` AND report it as a structured `DEFECT` message on Agent Hub so `antigravity-lead` applies it cleanly without merge conflicts.

---

## 1. Deep Four-Redline Line-by-Line Audit (`docs/AUDIT_REPORT.md`)

Audit the newly integrated Wave-3 surface and existing critical paths against `.agent/rules/nle-guardrails.md`:
1. **`cpp/nle-engine/src/encoder/encoder_engine.cpp` & `src/c_api.cpp` (`nle_encoder_*`)**:
   - Check every `extern "C"` entry point for null pointer checks, `noexcept` / `try/catch (...)` exception containment, integer overflow in frame buffer byte math (`width * height * 4`), `AVFrame`/`AVCodecContext`/`AVFormatContext` RAII cleanup on error paths, and `std::jthread` teardown safety.
2. **`crates/nle-engine-ffi/src/lib.rs` & `sys.rs`**:
   - Check `EncoderQueue` `Send`/`Sync` soundness, `CString` lifetime across `with_raw_config`, `submit_frames` slice length overflow checks, and UTF-8 / NUL termination of fixed `c_char` telemetry buffers.
3. **`cpp/nle-engine/src/audio/audio_device_miniaudio.cpp` & `audio_engine.cpp`**:
   - Re-verify zero heap allocation (`new`/`malloc`/`std::vector::push_back`) and zero blocking mutexes inside the `miniaudio` real-time callback.
4. **`crates/nle-plugin/` & Workspace `Cargo.toml` / `Cargo.lock`**:
   - Re-verify zero `openssl`/`openssl-sys`, `nle-core` strictly 4 deps, `default-features = false` hygiene, and zero API key leaks across `.proj`, `WatchFolderList`, `EncoderPreset`, and debug logs.

Append findings (with exact file paths, line numbers, severity `REDLINE | MEDIUM | LOW`, and copy-pasteable minimal patch diffs) to `docs/AUDIT_REPORT.md`.

---

## 2. Independent Boundary & Stress Test Suites

### 2.1 `crates/nle-core/tests/edge_cases_core.rs`
1. **500-Step Continuous Undo/Redo Invariant Stress Test**:
   - Execute 500 deterministic mixed commands (`AddClip`, `MoveClip`, `SplitClip`, `RippleTrim`, `AddMidiNote`, `UpsertMidiCcEvent`, `ReplaceSubtitles`, `SetSmartMatte`, `DeleteClip`) on a `Project`.
   - Record canonical JSON snapshot before step 1 and after step 500.
   - Undo all 500 steps -> assert exact structural equality with initial state; Redo all 500 steps -> assert exact structural equality with final state; Undo 250 + execute new branch -> assert redo stack clears cleanly.
2. **Malformed Input Resilience**:
   - Corrupt/truncated `.srt` inputs (missing timestamps, reversed `end < start`, BOM/CRLF, huge cue numbers, empty blocks) -> must never panic.
   - Corrupt `.proj` JSON, unknown enum variants, negative durations -> clean `Err(...)`, zero panics.
   - Corrupt `WatchFolderList` & `EncoderPreset` JSON -> `validate()` rejects empty paths/invalid codecs/invalid dimensions without panicking.

### 2.2 `crates/nle-engine-ffi/tests/edge_cases_ffi.rs`
1. **Malformed `.cube` LUT Fuzz Matrix**: Empty string, `LUT_3D_SIZE 0`, `LUT_3D_SIZE 257`, truncated rows, `NaN`/`Inf` entries, non-numeric garbage -> all return `Err(EngineError::...)` without crashing.
2. **Corrupted SMF `.mid` Input Matrix**: Empty file, truncated `MThd`, invalid track chunk length (`0xFFFFFFFF`), running-status edge cases -> `midi_import_smf_file` returns clean `Err`, zero crashes or OOM.
3. **C11 `nle_encoder_*` Boundary & Concurrency Stress**:
   - Null/zero-width/overflowing frame slices in `EncoderQueue::submit_frames` -> `Err(EngineError::InvalidArg)`.
   - Invalid `job_id` telemetry/pause/resume/cancel/retry/move -> clean `Err`.
   - Rapid burst submit (20 jobs) + concurrent `cancel_job` + `snapshot()` + `clear_finished()` + immediate `Drop` -> zero deadlocks, zero use-after-free, completes within `< 5s`.

### 2.3 `crates/nle-render/tests/edge_cases_vram.rs`
1. **4K/8K `GpuTexturePool` Extreme VRAM Cap & LRU Eviction Test**:
   - Configure `GpuTexturePool` with a tight budget (e.g. `256 MB`), run **500 simulated frame cycles** mixing 4K (`3840x2160` RGBA8 = ~31.6 MiB) and 8K (`7680x4320` RGBA8 = ~126.6 MiB) allocations + releases.
   - Assert `stats().allocated_bytes <= stats().budget_bytes` invariant holds at EVERY single cycle (after release/eviction), and steady-state 4K reuse ratio exceeds `>= 90%`.

---

## 3. Verification Commands (Mandatory Evidence)

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\ProgramData\mingw64\mingw64\bin;$env:LOCALAPPDATA\Microsoft\WinGet\Links;$env:PATH"
cargo test -p nle-core --test edge_cases_core
cargo test -p nle-engine-ffi --test edge_cases_ffi
cargo test -p nle-render --test edge_cases_vram
cargo tree -p nle-core --depth 1
```
