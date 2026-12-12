//! Pro Desktop Solid Dark visual theme tokens, system font loader, and typography scale.
//!
//! Aesthetic target: Final Cut Pro / DaVinci Resolve / Linear dark studio chrome.
//! Guardrail: Strictly opaque neutral dark surfaces with restrained 1px hairline dividers.
//! Liquid Glass, neon glow gradients, and frosted blur chrome are strictly disallowed.

use egui::{
    Color32, CornerRadius, FontId, Margin, Stroke, Style,
    TextStyle, Visuals,
};

/// Strict neutral dark luminance hierarchy & restrained semantic colors.
///
/// Retained as `FluentPalette` for backwards compatibility with existing `nle-ui` modules,
/// with `AppleHigPalette` and `StudioPalette` exposed as semantic aliases.
pub struct FluentPalette;

pub type AppleHigPalette = FluentPalette;
pub type StudioPalette = FluentPalette;

impl FluentPalette {
    // 4-Step Neutral Dark Luminance Ladder (zero glass / zero translucency)
    pub const CANVAS_BG: Color32 = Color32::from_rgb(17, 17, 19); // #111113 deepest viewport / canvas
    pub const WELL_BG: Color32 = Color32::from_rgb(20, 20, 23); // #141417 recessed track / trough
    pub const SURFACE_LAYER1: Color32 = Color32::from_rgb(25, 25, 28); // #19191C panels / toolbars / cards
    pub const SURFACE_LAYER2: Color32 = Color32::from_rgb(36, 36, 40); // #242428 elevated controls / active pill
    pub const SURFACE_HOVER: Color32 = Color32::from_rgb(46, 46, 52); // #2E2E34 hover fill

    // Restrained 1px Hairline Strokes
    pub const STROKE_SUBTLE: Color32 = Color32::from_rgb(44, 44, 50); // #2C2C32 1px hairline separator
    pub const STROKE_STRONG: Color32 = Color32::from_rgb(64, 64, 72); // #404048 focused / active control border

    // Monochrome Neutral Control Accents (zero blue controls)
    pub const ACCENT_PRIMARY: Color32 = Color32::from_rgb(72, 72, 80); // #484850 active control/slider fill
    pub const ACCENT_LIGHT: Color32 = Color32::from_rgb(204, 204, 212); // #CCCCD4 highlight readout
    pub const ACCENT_FILL: Color32 = Color32::from_rgb(56, 56, 62); // #38383E pressed charcoal

    // Typography Hierarchy
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(235, 235, 240); // #EBEBF0 body & controls
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(142, 142, 147); // #8E8E93 panel headers & labels
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(110, 110, 115); // #6E6E73 hints & tertiary info

    // Semantic Track, Clip, MIDI, Audio & Status Colors (pure monochrome studio tones)
    pub const CLIP_VIDEO_BG: Color32 = Color32::from_rgb(38, 38, 43);
    pub const CLIP_VIDEO_ACCENT: Color32 = Color32::from_rgb(172, 172, 180);
    pub const CLIP_AI_PENDING_BG: Color32 = Color32::from_rgb(36, 36, 40);
    pub const CLIP_AI_PENDING_ACCENT: Color32 = Color32::from_rgb(156, 156, 164);
    pub const CLIP_AI_FAILED_BG: Color32 = Color32::from_rgb(46, 46, 52);
    pub const CLIP_AI_FAILED_ACCENT: Color32 = Color32::from_rgb(196, 196, 204);
    pub const CLIP_AUDIO_BG: Color32 = Color32::from_rgb(32, 32, 36);
    pub const CLIP_AUDIO_ACCENT: Color32 = Color32::from_rgb(152, 152, 160);
    pub const CLIP_MIDI_BG: Color32 = Color32::from_rgb(42, 42, 48);
    pub const CLIP_MIDI_ACCENT: Color32 = Color32::from_rgb(180, 180, 188);
    pub const PLAYHEAD_RED: Color32 = Color32::from_rgb(235, 235, 240);

    // Piano Roll & Spectral Helpers (100% opaque)
    pub const PIANO_WHITE_KEY: Color32 = Color32::from_rgb(218, 218, 224);
    pub const PIANO_BLACK_KEY: Color32 = Color32::from_rgb(20, 20, 23);
    pub const PIANO_ROW_LIGHT: Color32 = Color32::from_rgb(28, 28, 32);
    pub const PIANO_ROW_DARK: Color32 = Color32::from_rgb(21, 21, 24);
    pub const PIANO_GRID_BEAT: Color32 = Color32::from_rgb(54, 54, 62);
    pub const PIANO_GRID_SUB: Color32 = Color32::from_rgb(36, 36, 42);
}

/// Standardized 4px / 8px layout & typography metrics.
pub struct LayoutMetrics;

impl LayoutMetrics {
    pub const TOOLBAR_HEIGHT: f32 = 36.0;
    pub const CONTROL_HEIGHT: f32 = 26.0;
    pub const PANEL_PADDING: i8 = 12;
    pub const CARD_PADDING: i8 = 10;
    pub const GAP_SM: f32 = 4.0;
    pub const GAP_MD: f32 = 8.0;
    pub const GAP_LG: f32 = 16.0;

    // Typography Scale
    pub const PAGE_TITLE_SIZE: f32 = 18.0;
    pub const PANEL_TITLE_SIZE: f32 = 12.0;
    pub const BODY_SIZE: f32 = 12.5;
    pub const CAPTION_SIZE: f32 = 11.0;
    pub const MONO_SIZE: f32 = 12.0;
    pub const TIMECODE_SIZE: f32 = 14.5;
}

/// Loads OS Latin, CJK, and monospace faces. See `fonts`.
pub fn install_system_fonts(ctx: &egui::Context) {
    crate::fonts::install_system_fonts(ctx);
}

/// Applies Pro Desktop Solid Dark styling & system fonts to the `egui::Context`.
pub fn apply_apple_hig_dark_theme(ctx: &egui::Context) {
    install_system_fonts(ctx);

    let mut visuals = Visuals::dark();
    visuals.window_fill = FluentPalette::SURFACE_LAYER1;
    visuals.panel_fill = FluentPalette::CANVAS_BG;
    visuals.extreme_bg_color = FluentPalette::WELL_BG;
    visuals.faint_bg_color = Color32::from_rgb(22, 22, 25);
    visuals.window_stroke = Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(6);

    // Flat crisp studio chrome (zero neon glow, zero blur)
    visuals.window_shadow.blur = 0;
    visuals.popup_shadow.blur = 0;
    visuals.popup_shadow.spread = 0;
    visuals.popup_shadow.color = Color32::from_black_alpha(120);

    visuals.selection.bg_fill = Color32::from_rgb(68, 68, 76);
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(242, 242, 246));
    visuals.slider_trailing_fill = true;
    visuals.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.48 };

    // Noninteractive containers & labels: zero superfluous inner border
    visuals.widgets.noninteractive.bg_fill = FluentPalette::SURFACE_LAYER1;
    visuals.widgets.noninteractive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, FluentPalette::TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(5);

    // Inactive controls: clean neutral elevated surface with 1px hairline border
    visuals.widgets.inactive.bg_fill = FluentPalette::SURFACE_LAYER2;
    visuals.widgets.inactive.weak_bg_fill = FluentPalette::SURFACE_LAYER2;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, FluentPalette::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(5);

    // Hovered controls: soft luminance lift, never harsh neon
    visuals.widgets.hovered.bg_fill = FluentPalette::SURFACE_HOVER;
    visuals.widgets.hovered.weak_bg_fill = FluentPalette::SURFACE_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(5);
    visuals.widgets.hovered.expansion = 0.0;

    // Active/pressed controls
    visuals.widgets.active.bg_fill = Color32::from_rgb(78, 78, 86);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(78, 78, 86);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(122, 122, 132));
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(5);
    visuals.widgets.active.expansion = 0.0;

    // Open ComboBox/Menu button
    visuals.widgets.open.bg_fill = FluentPalette::SURFACE_HOVER;
    visuals.widgets.open.weak_bg_fill = FluentPalette::SURFACE_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, FluentPalette::TEXT_PRIMARY);
    visuals.widgets.open.corner_radius = CornerRadius::same(5);

    let mut style = Style::default();
    style.visuals = visuals;

    // 4px / 8px Spacing Grid & Uniform 26px Control Height
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.window_margin = Margin::same(LayoutMetrics::PANEL_PADDING);
    style.spacing.button_padding = egui::vec2(10.0, 4.0);
    style.spacing.interact_size = egui::vec2(32.0, LayoutMetrics::CONTROL_HEIGHT);
    style.spacing.combo_height = 220.0;
    style.spacing.slider_width = 136.0;
    style.spacing.slider_rail_height = 6.0;
    style.spacing.icon_width = 14.0;
    style.spacing.icon_spacing = 6.0;

    let mut scroll = egui::style::ScrollStyle::floating();
    scroll.bar_width = 5.0;
    scroll.floating_width = 2.0;
    scroll.floating_allocated_width = 0.0;
    scroll.foreground_color = false;
    scroll.dormant_background_opacity = 0.0;
    scroll.active_background_opacity = 0.0;
    scroll.interact_background_opacity = 0.12;
    scroll.dormant_handle_opacity = 0.0;
    scroll.active_handle_opacity = 0.35;
    scroll.interact_handle_opacity = 0.65;
    style.spacing.scroll = scroll;

    // Strict Typography Scale
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::proportional(LayoutMetrics::PAGE_TITLE_SIZE),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::proportional(LayoutMetrics::BODY_SIZE),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::proportional(LayoutMetrics::BODY_SIZE),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::proportional(LayoutMetrics::CAPTION_SIZE),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::monospace(LayoutMetrics::MONO_SIZE),
    );

    ctx.set_style(style);
}

/// Compatibility entry point forwarding to `apply_apple_hig_dark_theme`.
pub fn apply_windows_fluent_theme(ctx: &egui::Context) {
    apply_apple_hig_dark_theme(ctx);
}
