# CURSOR_08: UI Performance & Layout Stress Tests

- **Exclusive Whitelist**:
  - `crates/nle-ui/tests/perf_and_layout_stress.rs`
- **Requirements**:
  - Stress-test `NleWorkspaceUi::render` across 50 frames at `1280×720` and `1920×1080` with 20+ tracks, 50+ clips, FX stacks, and `SettingsDialogState` open, asserting zero panics and bounded frame time.
