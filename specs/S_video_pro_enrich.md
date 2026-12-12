# Spec: `S_video_pro_enrich` — Professional Video Editing & Scopes

## 1. Scope & Guardrails
- **C++20 Core (`cpp/nle-engine/src/processing/video_pro_kernels.{hpp,cpp}`)**:
  1. **Video Scopes (`nle_proc_compute_scopes_rgba8`)**:
     - Computes `NleVideoScopesData` in a single pass:
       - `luma_waveform[128 * 64]` (normalized column-wise luma distribution)
       - `rgb_parade[3 * 64 * 64]` (R, G, B column-wise distributions)
       - `vectorscope[64 * 64]` (Cb/Cr chrominance scatter)
       - `histogram[4 * 256]` (R, G, B, Luma)
  2. **Stabilization (`nle_proc_estimate_motion_rgba8`, `nle_proc_stabilize_trajectory`)**:
     - Block-matching / phase-offset translation & rotation estimation between consecutive frames.
     - Gaussian/moving-average trajectory smoothing with auto-zoom border compensation.
  3. **Auto-Reframe (`nle_proc_auto_reframe_rgba8`)**:
     - Computes saliency/edge-weighted subject centroid and target aspect-ratio crop (`16:9`, `9:16`, `1:1`, `4:5`).
  4. **Title & Lower-Third Overlay (`nle_proc_render_title_overlay_rgba8`)**:
     - Renders styled title/caption background box (Lower-Third, Centered, Caption Bar), border, shadow, and Fade / Slide / Typewriter animation progress.
- **Rust Core (`crates/nle-core/src/video_pro.rs`)**:
  - `SpeedRampPoint`, `FrameBlendMode`, `SpeedRampCurve` (with integral time-remapping evaluation)
  - `TitleTemplateKind`, `TitleAnimKind`, `TitleStyleConfig`
  - `StabilizationConfig`, `AutoReframePreset`
  - `TimelineMarker`, `SafeGuideConfig`
  - `Clip` extensions (`link_group_id`, `audio_offset_ticks`, `speed_ramp`, `frame_blend`, `title_style`, `stabilization`, `auto_reframe`, `preserve_pitch`) — all `#[serde(default)]`.
  - Undoable Commands: `CreateCompoundClipCommand`, `DecomposeCompoundClipCommand`, `ToggleClipLinkCommand`, `JlCutTrimCommand`, `SetSpeedRampCommand`, `SetTitleStyleCommand`, `SetStabilizationCommand`, `SetAutoReframeCommand`, `AddMarkerCommand`, `DeleteMarkerCommand`.
- **UI (`crates/nle-ui/src/video_pro_panel.rs` + `workspace.rs`)**:
  - Monochrome dark Video Scopes panel (Waveform / RGB Parade / Vectorscope / Histogram / 2×2 Quad).
  - Program Monitor Safe Guides overlay (Title Safe / Action Safe / Rule of Thirds).
  - Timeline Compound Clip, Link/Unlink (`Ctrl+Alt+L`), Alt-drag J/L-Cut offset badge, `M` Marker hotkey & ruler pins, Speed Ramp, Stabilization, Auto-Reframe, and Title Style controls.
