# Spec S02: Real Multi-Track Timeline Mux Export, MIDI CC/Bend Dispatch & Magnetic Snapping

## 1. Goal & Context
Close the remaining runtime fidelity gaps in Video and Audio/MIDI editing:
1. `export_timeline_video_audio()` in `crates/nle-app/src/main.rs` currently decodes a hardcoded synthetic URI for 8 frames instead of evaluating the real active sequence timeline (`build_render_plan_with_project` + C++20 decode + C++20 color grade/LUT/mask/overlay + Audio/MIDI PCM mix -> FFmpeg `.mkv`).
2. `trigger_midi_window()` in `crates/nle-app/src/main.rs` dispatches Note On/Off during playback, but does not yet dispatch MIDI CC (`0xB0`) and Pitch Bend (`0xE0`) automation events to the lock-free C++20 `MidiEngine`.
3. `crates/nle-ui/src/workspace.rs` has a Snap ghost icon toggle (`snap_enabled`), which should perform real magnetic snapping of dragged clips to the playhead, timeline origin (`0s`), and neighboring clip boundaries within `10px`, toggled via the `S` hotkey, with a crisp vertical alignment guide line.

**Existing files to read/extend**:
- `crates/nle-app/src/main.rs`
- `crates/nle-ui/src/{workspace.rs,lib.rs}`

## 2. Owner & Scope
- **Owner**: `antigravity-lead` (`d:\editor`, branch `main`)
- **Exclusive Write Whitelist**:
  - `crates/nle-app/src/main.rs`
  - `crates/nle-ui/src/{workspace.rs,lib.rs}`
  - `PROGRESS.md`, `HANDOFF_STATE.json`

## 3. Contract & Invariants
- **Real Timeline Export**:
  - Renders frames at sequence FPS across `min(sequence.duration_ticks(), 10s)` (clamped to `<= 30` frames in fast preview/test mode or exact frame count) using the SAME C++20 frame evaluation pipeline as `evaluate_preview_frame()` (Color Grade, HSL, Bezier Mask, Smart Matte, Script Effect, 3D LUT, and Live Picture Overlay).
  - Mixes active unmuted MIDI tracks via `midi.render_clip_pcm()` and passes stereo 48kHz PCM + rendered RGBA8 frames into `engine.export_video_audio()`.
- **MIDI CC & Pitch Bend RT Dispatch**:
  - Uses existing lock-free `midi.send_realtime_event(status, data1, data2)` inside `trigger_midi_window()`:
    - CC event: `status = 0xB0 | (ch & 0x0F)`, `data1 = controller`, `data2 = value`.
    - Pitch Bend event (`value -8192..8191` -> 14-bit `0..16383`): `status = 0xE0 | (ch & 0x0F)`, `data1 = lsb`, `data2 = msb`.
- **Magnetic Snapping (`workspace.rs`)**:
  - Pure helper `compute_snapped_start(raw_start_ticks, clip_duration, snap_targets, px_per_sec, threshold_px) -> (TimeTicks, Option<TimeTicks>)` unit-tested directly.
  - `S` hotkey toggles `self.snap_enabled`.
  - When snapped during clip drag, renders a crisp 1px `#0A84FF` vertical guide line across all timeline tracks.

## 4. Implementation Steps
1. Refactor `render_frame_at_pts(&mut self, pts: TimeTicks)` in `crates/nle-app/src/main.rs` so both `evaluate_preview_frame()` and `export_timeline_video_audio()` share one unified C++20 frame evaluation path.
2. Upgrade `export_timeline_video_audio()` to export the real evaluated frames & mixed MIDI/audio PCM via `self.engine.export_video_audio()`.
3. Extend `trigger_midi_window()` to dispatch `data.cc_events` and `data.pitch_bends` via lock-free `send_realtime_event`.
4. Implement magnetic timeline snapping (`compute_snapped_start`, `S` hotkey, live snap guide line) in `crates/nle-ui/src/workspace.rs`, plus unit tests in `nle-ui` and `nle-app`.

## 5. Verification Gate
- `cargo check --workspace --tests` (0 warnings)
- `cargo test --workspace` (all tests passed, including new magnetic snap + real timeline export + MIDI CC/Bend tests)
- `cargo run -p nle-app -- --headless-smoke` (PASS)
- Update `PROGRESS.md` & `HANDOFF_STATE.json` checkpoint.
