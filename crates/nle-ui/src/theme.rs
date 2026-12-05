//! Windows 11 / WinUI 3 Fluent Dark visual theme tokens for `egui`.

use egui::{Color32, CornerRadius, Margin, Stroke, Style, Visuals};

pub struct FluentPalette;

impl FluentPalette {
    // Layered WinUI 3 Dark Surfaces (Mica / Acrylic hierarchy)
    pub const CANVAS_BG: Color32 = Color32::from_rgb(28, 28, 28); // #1C1C1C
    pub const SURFACE_LAYER1: Color32 = Color32::from_rgb(36, 36, 36); // #242424
    pub const SURFACE_LAYER2: Color32 = Color32::from_rgb(44, 44, 44); // #2C2C2C
    pub const SURFACE_HOVER: Color32 = Color32::from_rgb(54, 54, 54); // #363636
    pub const STROKE_SUBTLE: Color32 = Color32::from_rgb(60, 60, 60); // #3C3C3C
    pub const STROKE_STRONG: Color32 = Color32::from_rgb(82, 82, 82); // #525252

    // Windows 11 Accent Blue
    pub const ACCENT_PRIMARY: Color32 = Color32::from_rgb(0, 120, 212); // #0078D4
    pub const ACCENT_LIGHT: Color32 = Color32::from_rgb(76, 194, 255); // #4CC2FF
    pub const ACCENT_FILL: Color32 = Color32::from_rgb(0, 95, 176);

    // Typography
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(243, 243, 243);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(176, 176, 176);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(130, 130, 130);

    // Pro NLE Semantic Track & Clip Colors
    pub const CLIP_VIDEO_BG: Color32 = Color32::from_rgb(38, 79, 115);
    pub const CLIP_VIDEO_ACCENT: Color32 = Color32::from_rgb(76, 194, 255);
    pub const CLIP_AI_PENDING_BG: Color32 = Color32::from_rgb(92, 66, 24);
    pub const CLIP_AI_PENDING_ACCENT: Color32 = Color32::from_rgb(255, 185, 0);
    pub const CLIP_AI_FAILED_BG: Color32 = Color32::from_rgb(104, 33, 38);
    pub const CLIP_AI_FAILED_ACCENT: Color32 = Color32::from_rgb(255, 107, 107);
    pub const CLIP_AUDIO_BG: Color32 = Color32::from_rgb(28, 92, 72);
    pub const CLIP_AUDIO_ACCENT: Color32 = Color32::from_rgb(63, 209, 156);
    pub const PLAYHEAD_RED: Color32 = Color32::from_rgb(232, 68, 58);
}

/// Applies Windows 11 Fluent Dark styling to the `egui::Context`.
pub fn apply_windows_fluent_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.window_fill = FluentPalette::SURFACE_LAYER1;
    visuals.panel_fill = FluentPalette::CANVAS_BG;
    visuals.extreme_bg_color = Color32::from_rgb(20, 20, 20);
    visuals.faint_bg_color = FluentPalette::SURFACE_LAYER1;
    visuals.window_stroke = Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE);
    visuals.window_corner_radius = CornerRadius::same(6);
    visuals.menu_corner_radius = CornerRadius::same(6);

    visuals.selection.bg_fill = FluentPalette::ACCENT_PRIMARY;
    visuals.selection.stroke = Stroke::new(1.0_f32, FluentPalette::ACCENT_LIGHT);

    visuals.widgets.noninteractive.bg_fill = FluentPalette::SURFACE_LAYER1;
    visuals.widgets.noninteractive.weak_bg_fill = FluentPalette::SURFACE_LAYER1;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, FluentPalette::TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(4);

    visuals.widgets.inactive.bg_fill = FluentPalette::SURFACE_LAYER2;
    visuals.widgets.inactive.weak_bg_fill = FluentPalette::SURFACE_LAYER2;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, FluentPalette::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(4);

    visuals.widgets.hovered.bg_fill = FluentPalette::SURFACE_HOVER;
    visuals.widgets.hovered.weak_bg_fill = FluentPalette::SURFACE_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, FluentPalette::TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(4);

    visuals.widgets.active.bg_fill = FluentPalette::ACCENT_FILL;
    visuals.widgets.active.weak_bg_fill = FluentPalette::ACCENT_FILL;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, FluentPalette::ACCENT_LIGHT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(4);

    let mut style = Style::default();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.window_margin = Margin::same(10);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    ctx.set_style(style);
}
