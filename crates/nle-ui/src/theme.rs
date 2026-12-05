//! Pro Desktop Solid Dark visual theme tokens, system font loader, and typography scale.
//!
//! Aesthetic target: Final Cut Pro / DaVinci Resolve / Linear dark studio chrome.
//! Guardrail: Strictly opaque neutral dark surfaces with restrained 1px hairline dividers.
//! Liquid Glass, neon glow gradients, and frosted blur chrome are strictly disallowed.

use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, Style,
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
    pub const STROKE_SUBTLE: Color32 = Color32::from_rgb(42, 42, 48); // #2A2A30 1px hairline separator
    pub const STROKE_STRONG: Color32 = Color32::from_rgb(64, 64, 72); // #404048 focused / active control border

    // Single Primary Accent (restrained: max 1 primary CTA per active view)
    pub const ACCENT_PRIMARY: Color32 = Color32::from_rgb(10, 132, 255); // #0A84FF primary active/CTA
    pub const ACCENT_LIGHT: Color32 = Color32::from_rgb(64, 156, 255); // #409CFF highlight readout
    pub const ACCENT_FILL: Color32 = Color32::from_rgb(0, 112, 224); // #0070E0 pressed accent

    // Typography Hierarchy
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(235, 235, 240); // #EBEBF0 body & controls
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(142, 142, 147); // #8E8E93 panel headers & labels
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(110, 110, 115); // #6E6E73 hints & tertiary info

    // Semantic Track, Clip, MIDI, Audio & Status Colors (desaturated studio tones)
    pub const CLIP_VIDEO_BG: Color32 = Color32::from_rgb(24, 52, 82);
    pub const CLIP_VIDEO_ACCENT: Color32 = Color32::from_rgb(64, 156, 255);
    pub const CLIP_AI_PENDING_BG: Color32 = Color32::from_rgb(72, 50, 18);
    pub const CLIP_AI_PENDING_ACCENT: Color32 = Color32::from_rgb(245, 166, 35);
    pub const CLIP_AI_FAILED_BG: Color32 = Color32::from_rgb(82, 26, 30);
    pub const CLIP_AI_FAILED_ACCENT: Color32 = Color32::from_rgb(242, 78, 68);
    pub const CLIP_AUDIO_BG: Color32 = Color32::from_rgb(20, 64, 44);
    pub const CLIP_AUDIO_ACCENT: Color32 = Color32::from_rgb(48, 209, 88);
    pub const CLIP_MIDI_BG: Color32 = Color32::from_rgb(56, 34, 82);
    pub const CLIP_MIDI_ACCENT: Color32 = Color32::from_rgb(175, 108, 238);
    pub const PLAYHEAD_RED: Color32 = Color32::from_rgb(242, 78, 68);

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
    pub const TOOLBAR_HEIGHT: f32 = 38.0;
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

/// Loads crisp native OS sans-serif, CJK fallback, and monospace fonts into `egui`.
///
/// Falls back cleanly to egui's bundled fonts in minimal/headless test environments.
pub fn install_system_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut loaded_proportional: Vec<String> = Vec::new();
    let mut loaded_mono: Vec<String> = Vec::new();

    #[cfg(target_os = "windows")]
    let prop_candidates: &[(&str, &str)] = &[
        ("sys_segoe_ui", r"C:\Windows\Fonts\segoeui.ttf"),
        ("sys_msyh_ttf", r"C:\Windows\Fonts\msyh.ttf"),
        ("sys_simhei", r"C:\Windows\Fonts\simhei.ttf"),
        ("sys_arial", r"C:\Windows\Fonts\arial.ttf"),
    ];
    #[cfg(target_os = "windows")]
    let mono_candidates: &[(&str, &str)] = &[
        ("sys_cascadia_mono", r"C:\Windows\Fonts\CascadiaMono.ttf"),
        ("sys_consolas", r"C:\Windows\Fonts\consola.ttf"),
    ];

    #[cfg(target_os = "macos")]
    let prop_candidates: &[(&str, &str)] = &[
        ("sys_sf_pro", "/System/Library/Fonts/SFNS.ttf"),
        ("sys_helvetica", "/System/Library/Fonts/Supplemental/Arial.ttf"),
    ];
    #[cfg(target_os = "macos")]
    let mono_candidates: &[(&str, &str)] = &[
        ("sys_sf_mono", "/System/Library/Fonts/SFNSMono.ttf"),
        ("sys_courier", "/System/Library/Fonts/Supplemental/Courier New.ttf"),
    ];

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let prop_candidates: &[(&str, &str)] = &[
        ("sys_inter", "/usr/share/fonts/truetype/inter/Inter-Regular.ttf"),
        ("sys_dejavu", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
    ];
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mono_candidates: &[(&str, &str)] = &[
        ("sys_dejavu_mono", "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"),
    ];

    for &(name, path) in prop_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            if is_single_ttf_or_otf(&bytes) {
                fonts
                    .font_data
                    .insert(name.to_string(), Arc::new(FontData::from_owned(bytes)));
                loaded_proportional.push(name.to_string());
            }
        }
    }

    for &(name, path) in mono_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            if is_single_ttf_or_otf(&bytes) {
                fonts
                    .font_data
                    .insert(name.to_string(), Arc::new(FontData::from_owned(bytes)));
                loaded_mono.push(name.to_string());
                break;
            }
        }
    }

    if !loaded_proportional.is_empty() {
        let fam = fonts.families.entry(FontFamily::Proportional).or_default();
        for (i, name) in loaded_proportional.into_iter().enumerate() {
            fam.insert(i, name);
        }
    }
    if !loaded_mono.is_empty() {
        let fam = fonts.families.entry(FontFamily::Monospace).or_default();
        for (i, name) in loaded_mono.into_iter().enumerate() {
            fam.insert(i, name);
        }
    }

    ctx.set_fonts(fonts);
}

fn is_single_ttf_or_otf(bytes: &[u8]) -> bool {
    if bytes.len() < 4 {
        return false;
    }
    // Reject TrueType Collection ('ttcf') and accept standard SFNT TTF/OTF headers.
    matches!(
        &bytes[..4],
        [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true"
    )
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

    // Flat crisp studio chrome (zero neon glow, minimal popup depth)
    visuals.window_shadow.blur = 0;
    visuals.popup_shadow.blur = 6;
    visuals.popup_shadow.spread = 0;
    visuals.popup_shadow.color = Color32::from_black_alpha(120);

    visuals.selection.bg_fill = FluentPalette::ACCENT_PRIMARY;
    visuals.selection.stroke = Stroke::new(1.0_f32, FluentPalette::ACCENT_LIGHT);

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
    visuals.widgets.active.bg_fill = FluentPalette::ACCENT_FILL;
    visuals.widgets.active.weak_bg_fill = FluentPalette::ACCENT_FILL;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, FluentPalette::ACCENT_PRIMARY);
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
    style.spacing.icon_width = 14.0;
    style.spacing.icon_spacing = 6.0;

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
