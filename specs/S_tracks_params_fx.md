# S_tracks_params_fx: Multi-Type Track Management, Full Video Inspector/Keyframes & FX/Transition Pipeline

## 1. Multi-Type Track Management (`crates/nle-core`, `crates/nle-ui`)
- `TrackKind`: `Video | Adjustment | Audio | Midi | Subtitle`.
- `Track` controls: `visible` (eye), `muted` (`M`), `solo` (`S`), `locked`, `sync_locked`, `patch_target` (`V1`/`A1`), `color_tag`, `height_px` (compact/standard/expanded + drag resize).
- Undoable commands: `InsertTrackAtCommand`, `BatchAddTracksCommand`, `DeleteTrackCommand`, `RenameTrackCommand`, `ReorderTrackCommand`, `SetTrackStateCommand`.

## 2. Full Video Parameters & Keyframes (`crates/nle-core`, `crates/nle-ui`)
- **Transform**: `pos_x/y`, `scale_x/y` (with `scale_locked`), `rotation_deg`, `anchor_x/y`, `crop_top/bottom/left/right` + Program Monitor interactive 8-point Gizmo.
- **Compositing**: `opacity` + 10 `BlendMode`s (`Normal`, `Multiply`, `Screen`, `Overlay`, `Add`, `SoftLight`, `HardLight`, `Darken`, `Lighten`, `Difference`).
- **Speed & Time**: `ClipSpeedParams` (`rate`, `reversed`, `freeze_frame_ticks`, `preserve_pitch`).
- **Color**: `exposure`, `contrast`, `highlights`, `shadows`, `temperature`, `tint`, `saturation`, `sharpen`, `lut_path`, `lut_intensity`.
- Per-parameter `KeyframeTrack` (`Linear`, `Bezier`, `Hold`) with prev/next navigation.

## 3. C++20 FX & Transition Kernels + Effects Browser (`cpp/nle-engine/src/processing/fx_kernels.{hpp,cpp}`)
- Pure C++20 RGBA8 kernels (0 warnings, zero external deps): `GaussianBlur`, `DirectionalBlur`, `UsmSharpen`, `Vignette`, `GlowBloom`, `ChromaticAberration`, `FilmGrain`, `Mosaic`, `ChromaKey`, `LumaKey`, `ShapeMask`, `Mirror`, `DropShadow`.
- Transitions: `CrossDissolve`, `DipToBlack`, `DipToWhite`, `Wipe`, `PushSlide`, `AudioConstantPower`.
- Pure C11 ABI (`nle_proc_apply_fx_rgba8`, `nle_proc_apply_transition_rgba8`) + CTest `nle_fx_kernels_tests`.
- Effects Browser UI with category filter, search, double-click apply, drag-and-drop onto timeline clips, Copy/Paste Attributes, and JSON FX presets.
