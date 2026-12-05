# Spec S05: C++20 Audio WAV Export & Interactive Piano Roll MIDI CC Lane

## 1. Goal & Context
Complete the round-trip Audio Spectral Repair and MIDI authoring workflows:
- `S01` added pure C++20 WAV decoding (`nle_audio_decode_wav_file`), but the Audio workspace lacks a pure C++20 WAV exporter and UI buttons to import/export `.wav` directly from the Spectral Repair panel.
- `S02` added real-time MIDI CC (`0xB0`) & Pitch Bend (`0xE0`) playback dispatch in `nle-app`, but the Piano Roll (`crates/nle-ui/src/piano_roll.rs`) only renders/edits a Velocity lane. Users need an interactive lane selector (`Velocity | CC1 Mod | CC7 Vol | CC10 Pan | CC64 Sustain`) backed by undoable `nle-core` commands.

Key files read/modified:
- `cpp/nle-engine/include/nle_engine_c_api.h`
- `cpp/nle-engine/src/audio/spectral_engine.{hpp,cpp}`
- `cpp/nle-engine/src/c_api.cpp`
- `cpp/nle-engine/tests/test_engine.cpp`
- `crates/nle-engine-ffi/src/{sys.rs,lib.rs}`
- `crates/nle-core/src/{midi.rs,lib.rs}`
- `crates/nle-ui/src/{commands.rs,piano_roll.rs,studio_views.rs,lib.rs}`
- `crates/nle-app/src/main.rs`

## 2. Owner & Scope
- **Owner**: `antigravity-lead` (`d:\editor`, branch `main`)
- **Exclusive Write Whitelist**: Only the files listed above (zero overlap with `S03` `cursor-partner` whitelist).

## 3. Contract
### C11 ABI (`cpp/nle-engine/include/nle_engine_c_api.h`)
```c
NleStatus nle_audio_export_wav_file(
    const char* output_wav_path_utf8,
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t sample_rate,
    uint32_t channels
);
```
- Pure C++20 RIFF/WAVE 16-bit signed PCM writer (clamped `[-1.0, 1.0]`, 1 or 2 channels, `sample_rate >= 8000`, zero external dependencies).
- Returns `NLE_ERR_INVALID_ARG` on null pointers, `frame_count == 0`, `channels == 0 || channels > 2`, or invalid sample rate; `NLE_ERR_IO` on file open/write failure.

### Rust FFI (`crates/nle-engine-ffi/src/lib.rs`)
```rust
pub fn export_wav_file(
    output_path: &Path,
    interleaved_pcm: &[f32],
    sample_rate: u32,
    channels: u32,
) -> Result<(), EngineError>
```

### Pure-Rust Domain Commands (`crates/nle-core/src/midi.rs`)
- `UpsertMidiCcEventCommand { clip_id: ClipId, event: MidiCcEvent }` — inserts or updates an existing CC event within `±60` ticks on the same controller/channel, sorted by `tick`, fully undoable.
- `DeleteMidiCcEventCommand { clip_id: ClipId, controller: u8, tick: i64 }` — removes the nearest matching CC event within `±120` ticks, fully undoable.

### UI Commands (`crates/nle-ui/src/commands.rs`)
- `UiCommand::ImportAudioWav { path: Option<String> }`
- `UiCommand::ExportAudioWav { path: Option<String> }`
- `UiCommand::UpsertMidiCcEvent { clip_id: ClipId, controller: u8, tick: i64, value: u8 }`
- `UiCommand::DeleteMidiCcEvent { clip_id: ClipId, controller: u8, tick: i64 }`

## 4. Implementation Steps
1. **C++20 WAV Exporter**: Implement `export_wav_file_f32` in `spectral_engine.{hpp,cpp}`, expose `nle_audio_export_wav_file` in `nle_engine_c_api.h` + `c_api.cpp`, and add round-trip export -> decode verification in `test_engine.cpp`.
2. **Rust FFI**: Bind `nle_audio_export_wav_file` in `sys.rs`, expose `export_wav_file` in `lib.rs`, and add round-trip assertion in `ffi_phase6_spectral_lufs_and_sparse_raster`.
3. **Pure-Rust MIDI CC Commands**: Add `UpsertMidiCcEventCommand` and `DeleteMidiCcEventCommand` in `crates/nle-core/src/midi.rs`, export in `crates/nle-core/src/lib.rs`, and add undo/redo unit tests.
4. **UI & App Wiring**:
   - Add `Import WAV` & `Export Repaired WAV` buttons in `AudioStudioView` (`crates/nle-ui/src/studio_views.rs`).
   - Add bottom lane selector (`Velocity | CC1 Mod | CC7 Vol | CC10 Pan | CC64 Sustain`) in `PianoRollView` (`crates/nle-ui/src/piano_roll.rs`) supporting left-click/drag to draw CC bars/points and right-click to delete.
   - Wire all 4 new `UiCommand` handlers in `crates/nle-app/src/main.rs` with native `rfd` file dialogs (when `path` is `None`) and unit tests.

## 5. Verification Gate
- `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -fsyntax-only cpp/nle-engine/include/nle_engine_c_api.h`
- `cmake --build cpp/nle-engine/build --parallel && ctest --test-dir cpp/nle-engine/build --output-on-failure`
- `cargo check --workspace --tests` (0 warnings)
- `cargo test --workspace` (100% pass)
- `cargo run -p nle-app -- --headless-smoke`
