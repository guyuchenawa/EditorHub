//! Classic Apple HIG Solid Dark visual theme tokens for `egui`.
//!
//! Guardrail: Strictly opaque, high-contrast solid surfaces with crisp 1px borders
//! and professional control density. Liquid Glass / frosted blur / translucent chrome
//! are intentionally disallowed.

use egui::{Color32, CornerRadius, Margin, Stroke, Style, Visuals};

/// Classic Apple HIG Solid Dark color palette (macOS Pro App dark surfaces).
///
/// Retained as `FluentPalette` for backwards compatibility with existing `nle-ui` modules,
/// with `AppleHigPalette` exposed as a semantic alias.
pub struct FluentPalette;

pub type AppleHigPalette = FluentPalette;

impl FluentPalette {
    // Classic Apple HIG Opaque Dark Surfaces (zero translucency / zero glass)
    pub const CANVAS_BG: Color32 = Color32::from_rgb(30, 30, 30); // #1E1E1E windowBackground
    pub const SURFACE_LAYER1: Color32 = Color32::from_rgb(40, 40, 40); // #282828 controlBackground
    pub const SURFACE_LAYER2: Color32 = Color32::from_rgb(50, 50, 50); // #323232 elevated control
    pub const SURFACE_HOVER: Color32 = Color32::from_rgb(62, 62, 62); // #3E3E3E hover fill
    pub const STROKE_SUBTLE: Color32 = Color32::from_rgb(61, 61, 61); // #3D3D3D 1px hairline separator
    pub const STROKE_STRONG: Color32 = Color32::from_rgb(88, 88, 88); // #585858 focused/active border

    // Classic Apple HIG System Blue Accent
    pub const ACCENT_PRIMARY: Color32 = Color32::from_rgb(10, 132, 255); // #0A84FF systemBlue
    pub const ACCENT_LIGHT: Color32 = Color32::from_rgb(64, 156, 255); // #409CFF highlight blue
    pub const ACCENT_FILL: Color32 = Color32::from_rgb(0, 112, 224); // #0070E0 pressed blue

    // Typography (Apple HIG Dark Label hierarchy)
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(245, 245, 247); // #F5F5F7 label
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(174, 174, 178); // #AEAEB2 secondaryLabel
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(126, 126, 132); // #7E7E84 tertiaryLabel

    // Pro Suite Semantic Track, Clip, MIDI, Audio & Photo Colors (Solid Dark)
    pub const CLIP_VIDEO_BG: Color32 = Color32::from_rgb(32, 74, 118); // Deep Cobalt
    pub const CLIP_VIDEO_ACCENT: Color32 = Color32::from_rgb(64, 156, 255); // System Blue
    pub const CLIP_AI_PENDING_BG: Color32 = Color32::from_rgb(96, 66, 20); // Warm Amber
    pub const CLIP_AI_PENDING_ACCENT: Color32 = Color32::from_rgb(255, 159, 10); // #FF9F0A systemOrange
    pub const CLIP_AI_FAILED_BG: Color32 = Color32::from_rgb(106, 32, 36); // Crimson Surface
    pub const CLIP_AI_FAILED_ACCENT: Color32 = Color32::from_rgb(255, 69, 58); // #FF453A systemRed
    pub const CLIP_AUDIO_BG: Color32 = Color32::from_rgb(26, 86, 56); // Deep Forest
    pub const CLIP_AUDIO_ACCENT: Color32 = Color32::from_rgb(48, 209, 88); // #30D158 systemGreen
    pub const CLIP_MIDI_BG: Color32 = Color32::from_rgb(76, 44, 108); // Solid Pro Plum
    pub const CLIP_MIDI_ACCENT: Color32 = Color32::from_rgb(191, 90, 242); // #BF5AF2 systemPurple
    pub const PLAYHEAD_RED: Color32 = Color32::from_rgb(255, 69, 58); // #FF453A systemRed

    // Piano Roll & Spectral Helpers (100% opaque)
    pub const PIANO_WHITE_KEY: Color32 = Color32::from_rgb(228, 228, 232);
    pub const PIANO_BLACK_KEY: Color32 = Color32::from_rgb(24, 24, 26);
    pub const PIANO_ROW_LIGHT: Color32 = Color32::from_rgb(35, 35, 37);
    pub const PIANO_ROW_DARK: Color32 = Color32::from_rgb(27, 27, 29);
    pub const PIANO_GRID_BEAT: Color32 = Color32::from_rgb(66, 66, 70);
    pub const PIANO_GRID_SUB: Color32 = Color32::from_rgb(46, 46, 50);
}

/// Applies Classic Apple HIG Solid Dark styling to the `egui::Context`.
pub fn apply_apple_hig_dark_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.window_fill = FluentPalette::SURFACE_LAYER1;
    visuals.panel_fill = FluentPalette::CANVAS_BG;
    visuals.extreme_bg_color = Color32::from_rgb(22, 22, 24); // #161618 recessed well
    visuals.faint_bg_color = Color32::from_rgb(35, 35, 37); // #232325 alternating row
    visuals.window_stroke = Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE);
    visuals.window_corner_radius = CornerRadius::same(6);
    visuals.menu_corner_radius = CornerRadius::same(6);

    // Classic Apple HIG flat solid shadowless pro chrome (no glass / no heavy glow)
    visuals.window_shadow.blur = 0;
    visuals.popup_shadow.blur = 4;

    visuals.selection.bg_fill = FluentPalette::ACCENT_PRIMARY;
    visuals.selection.stroke = Stroke::new(1.0_f32, FluentPalette::ACCENT_LIGHT);

    visuals.widgets.noninteractive.bg_fill = FluentPalette::SURFACE_LAYER1;
    visuals.widgets.noninteractive.weak_bg_fill = FluentPalette::SURFACE_LAYER1;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, FluentPalette::TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(5);

    visuals.widgets.inactive.bg_fill = FluentPalette::SURFACE_LAYER2;
    visuals.widgets.inactive.weak_bg_fill = FluentPalette::SURFACE_LAYER2;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, FluentPalette::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(5);

    visuals.widgets.hovered.bg_fill = FluentPalette::SURFACE_HOVER;
    visuals.widgets.hovered.weak_bg_fill = FluentPalette::SURFACE_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, FluentPalette::TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(5);

    visuals.widgets.active.bg_fill = FluentPalette::ACCENT_FILL;
    visuals.widgets.active.weak_bg_fill = FluentPalette::ACCENT_FILL;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, FluentPalette::ACCENT_LIGHT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(5);

    let mut style = Style::default();
    style.visuals = visuals;
    // Compact pro-app Apple HIG desktop density
    style.spacing.item_spacing = egui::vec2(6.0, 5.0);
    style.spacing.window_margin = Margin::same(8);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.interact_size = egui::vec2(32.0, 22.0);
    ctx.set_style(style);
}

/// Compatibility entry point forwarding to `apply_apple_hig_dark_theme`.
pub fn apply_windows_fluent_theme(ctx: &egui::Context) {
    apply_apple_hig_dark_theme(ctx);
}
