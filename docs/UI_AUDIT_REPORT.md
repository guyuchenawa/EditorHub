# EditorHub UI Audit Report

- **Audit Scope**: `crates/nle-ui/src/**`, `crates/nle-app/src/**`
- **Resolutions Tested**: `1280×720`, `1920×1080`, `2560×1440`
- **Locales**: `ZhCn`, `EnUs`
- **Views Audited**: `Home Hub`, `Video`, `Audio`, `Picture`, `Encoder`, `Settings` modal, `AI Control` panel
- **Screenshot Directory**: `artifacts/ui_audit/`
- **Baseline Frame Time**: `3.90 ms/frame` average across 14 renders (well within `< 8 ms/frame` budget)

---

## P0 — Critical Defects

| ID | Category | Location | Finding | Repro / Evidence | Status |
|---|---|---|---|---|---|
| P0-1 | Window Chrome | `crates/nle-app/src/main.rs:6221` | `ViewportBuilder` sets `.with_decorations(false)` without explicitly setting `.with_transparent(false)`. | Window creation | FIXED |
| P0-2 | Visual / No-Glass | `crates/nle-ui/src/theme.rs:106`, `crates/nle-ui/src/workspace.rs:3075,3115` | `visuals.popup_shadow.blur = 6` and translucent monitor HUD/subtitle fills (`alpha 225` / `alpha 200`). | `theme.rs`, `workspace.rs` | FIXED |
| P0-3 | Visual / No-Glass | `crates/nle-ui/src/settings_view.rs:190-210` | Settings modal background is translucent in `artifacts/ui_audit/settings_1280x720.png`, allowing Home Hub cards to bleed through. | `artifacts/ui_audit/settings_1280x720.png` | FIXED |
| P0-4 | i18n Hardcoding | `crates/nle-ui/src/picture_workspace.rs:286,304,316,320,324,331,420,576,592-604` | Hardcoded English labels (`"Swap FG/BG (X)"`, `"Size"`, `"Hardness"`, `"Opacity"`, `"Tolerance"`, `"Histogram"`, `"Blend"`) and raw `format!("{:?}", ...)` tool/blend names. | `artifacts/ui_audit/picture_1280x720.png` | FIXED |
| P0-5 | i18n Hardcoding | `crates/nle-ui/src/encoder_view.rs:356,363,391` | Hardcoded English button labels (`"Dn"`, `"Up"`, `"Pause"`). | `encoder_view.rs` | FIXED |
| P0-6 | i18n Hardcoding | `crates/nle-ui/src/ai_control_panel.rs:63,118,129,169,185` | Hardcoded English `"No model providers configured."` and raw `ProviderProtocol` debug names. | `artifacts/ui_audit/ai_control_1280x720.png` | FIXED |
| P0-7 | i18n Hardcoding | `crates/nle-ui/src/settings_view.rs:870,904,911,918,925,1034,1142,1173,1184` | Hardcoded English `"frames"`, `"Base URL"`, `"worker(s)"`, `"active"`, and `"Default: <Project>/..."` hints. | `settings_view.rs` | FIXED |
| P0-8 | Dead/Unwired Commands | `crates/nle-ui/src/lib.rs` / `picture_workspace.rs` / `workspace.rs` / `settings_view.rs` | 5 backend-handled `UiCommand` variants (`OpenDirectoryPath`, `PhotoSelectEllipse`, `PhotoTransformLayer`, `PhotoRemoveMask`, `TrackRename`) are never emitted by `nle-ui`. | Static `UiCommand` audit | FIXED |

---

## P1 — Experience & Spec Compliance

| ID | Category | Location | Finding | Repro / Evidence | Status |
|---|---|---|---|---|---|
| P1-1 | Monospace Numbers | `crates/nle-ui/src/picture_workspace.rs:339,562`, `settings_view.rs:672`, `encoder_view.rs:75,88` | Numeric readouts (`{doc_w}×{doc_h}`, `{:.0}%`, `{sr} Hz`, `format_bytes`, `format_duration_mmss`) missing `.monospace()`. | Static numeric scan | FIXED |
| P1-2 | Geometry Coverage | `crates/nle-ui/src/lib.rs:1314` | Multi-resolution geometry test only covers `1280×720` and `1920×1080` in `EnUs`; needs `2560×1440`, `ZhCn`, and `AI Control` panel assertions. | `crates/nle-ui/src/lib.rs` | FIXED |

---

## P2 — Polish & Observations (Passed / Informational)

- **Panel Registration Order**: Verified `top -> bottom -> left -> right -> central` across `home.rs`, `workspace.rs`, `encoder_view.rs`, `studio_views.rs`, and `picture_workspace.rs` (PASS).
- **Zero `Frame::group` & Zero Emoji**: 0 occurrences across `crates/nle-ui/src/*.rs` (PASS).
- **Per-Frame Update Loop**: `AppController::update()` gates `ctx.request_repaint()` on active playback, pending AI jobs, or active encode jobs (PASS).
