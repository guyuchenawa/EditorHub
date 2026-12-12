//! Custom-painted desktop-grade studio controls for `nle-ui`.
//!
//! Designed to eliminate default egui widget roughness:
//! - Ghost Icon Buttons (transparent idle -> soft hover -> #0A84FF active)
//! - Recessed Segmented Controls (sunken trough + elevated active pill + 1px hairline border)
//! - Attribute Inspector Rows (right-aligned short label + slim track + circle knob + double-click reset)
//! - Restrained Primary CTA vs. Neutral Secondary buttons (strictly 1 primary accent CTA per view)

use std::ops::RangeInclusive;

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, Pos2, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};

use crate::icons::{draw_icon, Icon};
use crate::i18n::{t, Key as I18nKey};
use crate::theme::{FluentPalette, LayoutMetrics};

/// Panel section header (`12px` tracked secondary gray, no noisy box).
pub fn panel_section_header(ui: &mut Ui, title: &str) {
    let cjk = title.chars().any(|c| !c.is_ascii());
    let tracked = if cjk { title.to_string() } else { title.to_uppercase() };
    ui.label(
        RichText::new(tracked)
            .font(FontId::proportional(LayoutMetrics::PANEL_TITLE_SIZE))
            .strong()
            .color(FluentPalette::TEXT_SECONDARY)
            .extra_letter_spacing(if cjk { 0.0 } else { 0.8 }),
    );
}

/// Subtle 1px horizontal divider with clean 4px breathing room.
pub fn hairline_divider(ui: &mut Ui) {
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, FluentPalette::STROKE_SUBTLE);
    ui.add_space(4.0);
}

/// Ghost icon-only button (`26×26`): transparent idle, rounded hover fill, `#0A84FF` active.
pub fn ghost_icon_button(
    ui: &mut Ui,
    icon: Icon,
    active: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    let size = Vec2::splat(LayoutMetrics::CONTROL_HEIGHT);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);

    let (bg, stroke, icon_col) = if !enabled {
        (Color32::TRANSPARENT, Stroke::NONE, FluentPalette::TEXT_MUTED)
    } else if active {
        (
            Color32::from_rgb(68, 68, 76),
            Stroke::new(1.0_f32, Color32::from_rgb(108, 108, 118)),
            Color32::WHITE,
        )
    } else if resp.is_pointer_button_down_on() {
        (FluentPalette::SURFACE_LAYER2, Stroke::NONE, Color32::WHITE)
    } else if resp.hovered() {
        (FluentPalette::SURFACE_HOVER, Stroke::NONE, FluentPalette::TEXT_PRIMARY)
    } else {
        (Color32::TRANSPARENT, Stroke::NONE, FluentPalette::TEXT_SECONDARY)
    };

    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    }
    if stroke != Stroke::NONE {
        ui.painter()
            .rect_stroke(rect, CornerRadius::same(5), stroke, StrokeKind::Inside);
    }
    draw_icon(ui.painter(), rect.shrink(5.0), icon, icon_col);

    if !tooltip.is_empty() {
        resp.on_hover_text(tooltip)
    } else {
        resp
    }
}

/// Compact ghost button (`26px` height) with a 14px vector icon and clean text label.
pub fn ghost_icon_text_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    active: bool,
    tooltip: &str,
) -> Response {
    let font_id = FontId::proportional(LayoutMetrics::BODY_SIZE);
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        font_id,
        if active {
            Color32::WHITE
        } else {
            FluentPalette::TEXT_PRIMARY
        },
    );
    let pad_x = 6.0_f32;
    let icon_w = 14.0_f32;
    let gap = 4.0_f32;
    let total_w = pad_x * 2.0 + icon_w + gap + galley.size().x;
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(total_w.ceil(), LayoutMetrics::CONTROL_HEIGHT),
        Sense::click(),
    );

    let (bg, stroke, fg) = if active {
        (
            Color32::from_rgb(68, 68, 76),
            Stroke::new(1.0_f32, Color32::from_rgb(108, 108, 118)),
            Color32::WHITE,
        )
    } else if resp.is_pointer_button_down_on() {
        (
            FluentPalette::SURFACE_LAYER2,
            Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG),
            Color32::WHITE,
        )
    } else if resp.hovered() {
        (
            FluentPalette::SURFACE_HOVER,
            Stroke::NONE,
            FluentPalette::TEXT_PRIMARY,
        )
    } else {
        (
            Color32::TRANSPARENT,
            Stroke::NONE,
            FluentPalette::TEXT_SECONDARY,
        )
    };

    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    }
    if stroke != Stroke::NONE {
        ui.painter()
            .rect_stroke(rect, CornerRadius::same(5), stroke, StrokeKind::Inside);
    }

    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + pad_x + icon_w * 0.5, rect.center().y),
        Vec2::splat(icon_w),
    );
    draw_icon(ui.painter(), icon_rect, icon, fg);

    let text_pos = Pos2::new(
        icon_rect.right() + gap,
        rect.center().y - galley.size().y * 0.5,
    );
    let text_galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(LayoutMetrics::BODY_SIZE), fg);
    ui.painter().galley(text_pos, text_galley, fg);

    if !tooltip.is_empty() {
        resp.on_hover_text(tooltip)
    } else {
        resp
    }
}

/// Primary restrained CTA button (`#0A84FF`, max 1 per active view).
pub fn primary_cta_button(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    enabled: bool,
    full_width: bool,
) -> Response {
    let font_id = FontId::proportional(LayoutMetrics::BODY_SIZE);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id.clone(), Color32::WHITE);
    let icon_w = if icon.is_some() { 14.0 + 6.0 } else { 0.0 };
    let min_w = (galley.size().x + icon_w + 22.0).ceil();
    let w = if full_width {
        ui.available_width().max(min_w)
    } else {
        min_w
    };
    let h = if full_width { 30.0 } else { LayoutMetrics::CONTROL_HEIGHT };
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), sense);

    let (bg, border, fg) = if !enabled {
        (
            FluentPalette::SURFACE_LAYER2,
            FluentPalette::STROKE_SUBTLE,
            FluentPalette::TEXT_MUTED,
        )
    } else if resp.is_pointer_button_down_on() {
        (
            Color32::from_rgb(54, 54, 60),
            Color32::from_rgb(112, 112, 122),
            Color32::WHITE,
        )
    } else if resp.hovered() {
        (
            Color32::from_rgb(86, 86, 96),
            Color32::from_rgb(140, 140, 150),
            Color32::WHITE,
        )
    } else {
        (
            Color32::from_rgb(68, 68, 76),
            Color32::from_rgb(112, 112, 122),
            Color32::WHITE,
        )
    };

    ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    let content_w = galley.size().x + icon_w;
    let start_x = rect.center().x - content_w * 0.5;
    if let Some(ic) = icon {
        let ic_rect = Rect::from_center_size(
            Pos2::new(start_x + 7.0, rect.center().y),
            Vec2::splat(14.0),
        );
        draw_icon(ui.painter(), ic_rect, ic, fg);
    }
    let text_galley = ui.painter().layout_no_wrap(label.to_string(), font_id, fg);
    ui.painter().galley(
        Pos2::new(start_x + icon_w, rect.center().y - text_galley.size().y * 0.5),
        text_galley,
        fg,
    );
    resp
}

/// Neutral low-contrast secondary button (`26px` height, `#242428` + `1px` `#2A2A30` hairline).
pub fn secondary_button(ui: &mut Ui, icon: Option<Icon>, label: &str, enabled: bool) -> Response {
    let font_id = FontId::proportional(LayoutMetrics::BODY_SIZE);
    let fg_probe = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id.clone(), FluentPalette::TEXT_PRIMARY);
    let icon_w = if icon.is_some() { 14.0 + 5.0 } else { 0.0 };
    let w = (fg_probe.size().x + icon_w + 18.0).ceil();
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(w, LayoutMetrics::CONTROL_HEIGHT), sense);

    let (bg, border, fg) = if !enabled {
        (
            FluentPalette::WELL_BG,
            FluentPalette::STROKE_SUBTLE,
            FluentPalette::TEXT_MUTED,
        )
    } else if resp.is_pointer_button_down_on() {
        (
            FluentPalette::SURFACE_LAYER1,
            FluentPalette::STROKE_STRONG,
            Color32::WHITE,
        )
    } else if resp.hovered() {
        (
            FluentPalette::SURFACE_HOVER,
            FluentPalette::STROKE_STRONG,
            Color32::WHITE,
        )
    } else {
        (
            FluentPalette::SURFACE_LAYER2,
            FluentPalette::STROKE_SUBTLE,
            FluentPalette::TEXT_PRIMARY,
        )
    };

    ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    let content_w = fg_probe.size().x + icon_w;
    let start_x = rect.center().x - content_w * 0.5;
    if let Some(ic) = icon {
        let ic_rect = Rect::from_center_size(
            Pos2::new(start_x + 7.0, rect.center().y),
            Vec2::splat(14.0),
        );
        draw_icon(ui.painter(), ic_rect, ic, fg);
    }
    let galley = ui.painter().layout_no_wrap(label.to_string(), font_id, fg);
    ui.painter().galley(
        Pos2::new(start_x + icon_w, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    resp
}

/// Recessed Segmented Control (sunken `#141417` trough + elevated `#242428` active pill with `1px` border).
pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: &str,
    current: &mut T,
    options: &[(T, Option<Icon>, &str)],
) -> bool {
    if options.is_empty() {
        return false;
    }
    let font_id = FontId::proportional(LayoutMetrics::BODY_SIZE);
    let pad_outer = 2.0_f32;
    let seg_pad_x = 9.0_f32;
    let icon_gap = 5.0_f32;
    let icon_size = 13.0_f32;

    let mut seg_widths: Vec<f32> = Vec::with_capacity(options.len());
    for (_, ic, label) in options {
        let g = ui
            .painter()
            .layout_no_wrap((*label).to_string(), font_id.clone(), FluentPalette::TEXT_PRIMARY);
        let extra = if ic.is_some() { icon_size + icon_gap } else { 0.0 };
        seg_widths.push((g.size().x + extra + seg_pad_x * 2.0).ceil());
    }

    let total_w: f32 = seg_widths.iter().sum::<f32>() + pad_outer * 2.0;
    let (outer_rect, _) = ui.allocate_exact_size(
        Vec2::new(total_w, LayoutMetrics::CONTROL_HEIGHT),
        Sense::hover(),
    );

    // Sunken trough
    ui.painter()
        .rect_filled(outer_rect, CornerRadius::same(6), FluentPalette::WELL_BG);
    ui.painter().rect_stroke(
        outer_rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE),
        StrokeKind::Inside,
    );

    let mut changed = false;
    let mut cursor_x = outer_rect.left() + pad_outer;
    let inner_h = outer_rect.height() - pad_outer * 2.0;

    for (idx, ((val, ic, label), seg_w)) in options.iter().zip(seg_widths.iter()).enumerate() {
        let seg_rect = Rect::from_min_size(
            Pos2::new(cursor_x, outer_rect.top() + pad_outer),
            Vec2::new(*seg_w, inner_h),
        );
        cursor_x += *seg_w;

        let resp = ui.interact(seg_rect, ui.id().with((id_salt, idx)), Sense::click());
        let selected = *current == *val;

        if selected {
            ui.painter().rect_filled(
                seg_rect,
                CornerRadius::same(4),
                FluentPalette::SURFACE_LAYER2,
            );
            ui.painter().rect_stroke(
                seg_rect,
                CornerRadius::same(4),
                Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG),
                StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(
                seg_rect,
                CornerRadius::same(4),
                Color32::from_rgb(28, 28, 33),
            );
        }

        let fg = if selected {
            FluentPalette::TEXT_PRIMARY
        } else if resp.hovered() {
            Color32::from_rgb(200, 200, 206)
        } else {
            FluentPalette::TEXT_SECONDARY
        };

        let g = ui
            .painter()
            .layout_no_wrap((*label).to_string(), font_id.clone(), fg);
        let extra = if ic.is_some() { icon_size + icon_gap } else { 0.0 };
        let content_w = g.size().x + extra;
        let sx = seg_rect.center().x - content_w * 0.5;
        if let Some(icon) = ic {
            let ic_rect = Rect::from_center_size(
                Pos2::new(sx + icon_size * 0.5, seg_rect.center().y),
                Vec2::splat(icon_size),
            );
            draw_icon(ui.painter(), ic_rect, *icon, fg);
        }
        ui.painter().galley(
            Pos2::new(sx + extra, seg_rect.center().y - g.size().y * 0.5),
            g,
            fg,
        );

        if resp.clicked() && !selected {
            *current = *val;
            changed = true;
        }
    }

    changed
}

/// Attribute Inspector Row: right-aligned short label + slim track + circle thumb + monospaced value.
/// Double-clicking the track or readout resets the value to `default_val`.
#[allow(clippy::too_many_arguments)]
pub fn inspector_slider(
    ui: &mut Ui,
    id_salt: &str,
    label: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    default_val: f32,
    suffix: &str,
    decimals: usize,
) -> bool {
    let min_v = *range.start();
    let max_v = *range.end();
    let span = (max_v - min_v).max(1e-6);
    let mut changed = false;

    let avail_w = ui.available_width().max(160.0);
    let label_w = 74.0_f32.min(avail_w * 0.34);
    let readout_w = 54.0_f32;
    let gap = 8.0_f32;
    let track_w = (avail_w - label_w - readout_w - gap * 2.0).max(56.0);

    let (row_rect, _) = ui.allocate_exact_size(
        Vec2::new(avail_w, LayoutMetrics::CONTROL_HEIGHT),
        Sense::hover(),
    );

    // 1. Left column: right-aligned concise label
    let label_pos = Pos2::new(row_rect.left() + label_w, row_rect.center().y);
    ui.painter().text(
        label_pos,
        Align2::RIGHT_CENTER,
        label,
        FontId::proportional(LayoutMetrics::PANEL_TITLE_SIZE),
        FluentPalette::TEXT_SECONDARY,
    );

    // 2. Center column: custom slim slider track + crisp circle knob
    let track_rect = Rect::from_min_size(
        Pos2::new(row_rect.left() + label_w + gap, row_rect.top()),
        Vec2::new(track_w, row_rect.height()),
    );
    let resp = ui.interact(
        track_rect,
        ui.id().with(("insp_slider", id_salt)),
        Sense::click_and_drag(),
    );

    if resp.double_clicked() {
        let clamped = default_val.clamp(min_v, max_v);
        if (*value - clamped).abs() > 1e-6 {
            *value = clamped;
            changed = true;
        }
    } else if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let norm = ((pos.x - track_rect.left()) / track_rect.width()).clamp(0.0, 1.0);
            let next = min_v + norm * span;
            if (*value - next).abs() > 1e-6 {
                *value = next;
                changed = true;
            }
        }
    }

    let norm = ((*value - min_v) / span).clamp(0.0, 1.0);
    let cy = track_rect.center().y;
    let rail = Rect::from_min_max(
        Pos2::new(track_rect.left(), cy - 3.0),
        Pos2::new(track_rect.right(), cy + 3.0),
    );
    ui.painter()
        .rect_filled(rail, CornerRadius::same(2), FluentPalette::WELL_BG);
    ui.painter().rect_stroke(
        rail,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE),
        egui::StrokeKind::Inside,
    );
    let knob_x = track_rect.left() + norm * track_rect.width();
    let active_rail = Rect::from_min_max(rail.min, Pos2::new(knob_x, rail.max.y));
    ui.painter().rect_filled(
        active_rail,
        CornerRadius::same(2),
        if resp.hovered() || resp.dragged() {
            Color32::from_rgb(164, 164, 174)
        } else {
            Color32::from_rgb(116, 116, 126)
        },
    );

    let handle_w = if resp.dragged() || resp.hovered() { 9.0 } else { 8.0 };
    let handle_h = if resp.dragged() || resp.hovered() { 16.0 } else { 15.0 };
    let handle_rect = Rect::from_center_size(Pos2::new(knob_x, cy), Vec2::new(handle_w, handle_h));
    ui.painter().rect_filled(
        handle_rect,
        CornerRadius::same(2),
        if resp.dragged() || resp.hovered() {
            Color32::WHITE
        } else {
            Color32::from_rgb(230, 230, 238)
        },
    );
    ui.painter().rect_stroke(
        handle_rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, FluentPalette::WELL_BG),
        egui::StrokeKind::Inside,
    );

    // 3. Right column: monospaced numeric readout (zero jitter)
    let readout_rect = Rect::from_min_size(
        Pos2::new(track_rect.right() + gap, row_rect.top()),
        Vec2::new(readout_w, row_rect.height()),
    );
    let readout_resp = ui.interact(
        readout_rect,
        ui.id().with(("insp_readout", id_salt)),
        Sense::click_and_drag(),
    );
    if readout_resp.double_clicked() {
        let clamped = default_val.clamp(min_v, max_v);
        if (*value - clamped).abs() > 1e-6 {
            *value = clamped;
            changed = true;
        }
    } else if readout_resp.dragged() {
        let delta = readout_resp.drag_delta().x * (span / 200.0);
        let next = (*value + delta).clamp(min_v, max_v);
        if (*value - next).abs() > 1e-6 {
            *value = next;
            changed = true;
        }
    }

    let formatted = format!("{:.*}{}", decimals, *value, suffix);
    ui.painter().text(
        Pos2::new(readout_rect.right(), readout_rect.center().y),
        Align2::RIGHT_CENTER,
        formatted,
        FontId::monospace(LayoutMetrics::CAPTION_SIZE),
        if resp.hovered() || resp.dragged() || readout_resp.hovered() {
            FluentPalette::TEXT_PRIMARY
        } else {
            FluentPalette::TEXT_SECONDARY
        },
    );

    if resp.hovered() {
        resp.on_hover_text(t(I18nKey::SliderTip));
    }

    changed
}

/// Borderless flat inline pill badge (zero nested double-border).
pub fn inline_pill_badge(ui: &mut Ui, text: &str, text_color: Color32) {
    let font_id = FontId::monospace(10.5);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font_id, text_color);
    let size = Vec2::new(galley.size().x + 12.0, 20.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), FluentPalette::SURFACE_LAYER2);
    ui.painter().galley(
        Pos2::new(
            rect.center().x - galley.rect.center().x,
            rect.center().y - galley.rect.center().y,
        ),
        galley,
        text_color,
    );
}

/// Clean right-aligned toolbar group helper.
pub fn right_aligned_row(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::right_to_left(Align::Center), add_contents);
}

/// Minimalist frameless window chrome controls (Close, Maximize/Restore, Minimize).
/// Call inside a `Layout::right_to_left(Align::Center)` region at the far right of the top bar.
pub fn window_chrome_controls(ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    let btn_size = Vec2::new(38.0, LayoutMetrics::TOOLBAR_HEIGHT);
    ui.spacing_mut().item_spacing.x = 0.0;

    // 1. Close (far right)
    let (close_rect, close_resp) = ui.allocate_exact_size(btn_size, Sense::click());
    let (close_bg, close_fg) = if close_resp.hovered() || close_resp.is_pointer_button_down_on() {
        (FluentPalette::SURFACE_HOVER, Color32::WHITE)
    } else {
        (Color32::TRANSPARENT, FluentPalette::TEXT_SECONDARY)
    };
    if close_bg != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(close_rect, CornerRadius::ZERO, close_bg);
    }
    let c = close_rect.center();
    let d = 4.2_f32;
    let s = Stroke::new(1.3_f32, close_fg);
    ui.painter()
        .line_segment([Pos2::new(c.x - d, c.y - d), Pos2::new(c.x + d, c.y + d)], s);
    ui.painter()
        .line_segment([Pos2::new(c.x + d, c.y - d), Pos2::new(c.x - d, c.y + d)], s);
    if close_resp.on_hover_text(t(I18nKey::WinClose)).clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    // 2. Maximize / Restore
    let (max_rect, max_resp) = ui.allocate_exact_size(btn_size, Sense::click());
    let (max_bg, max_fg) = if max_resp.hovered() || max_resp.is_pointer_button_down_on() {
        (FluentPalette::SURFACE_HOVER, Color32::WHITE)
    } else {
        (Color32::TRANSPARENT, FluentPalette::TEXT_SECONDARY)
    };
    if max_bg != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(max_rect, CornerRadius::ZERO, max_bg);
    }
    let mc = max_rect.center();
    let ms = Stroke::new(1.25_f32, max_fg);
    if is_max {
        let front = Rect::from_center_size(Pos2::new(mc.x - 1.0, mc.y + 1.0), Vec2::splat(7.5));
        ui.painter()
            .rect_stroke(front, CornerRadius::same(1), ms, StrokeKind::Inside);
        ui.painter().line_segment(
            [
                Pos2::new(front.left() + 2.0, front.top() - 2.0),
                Pos2::new(front.right() + 2.0, front.top() - 2.0),
            ],
            ms,
        );
        ui.painter().line_segment(
            [
                Pos2::new(front.right() + 2.0, front.top() - 2.0),
                Pos2::new(front.right() + 2.0, front.bottom() - 2.0),
            ],
            ms,
        );
    } else {
        let box_r = Rect::from_center_size(mc, Vec2::splat(8.5));
        ui.painter()
            .rect_stroke(box_r, CornerRadius::same(1), ms, StrokeKind::Inside);
    }
    if max_resp.on_hover_text(t(I18nKey::WinMaximize)).clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
    }

    // 3. Minimize
    let (min_rect, min_resp) = ui.allocate_exact_size(btn_size, Sense::click());
    let (min_bg, min_fg) = if min_resp.hovered() || min_resp.is_pointer_button_down_on() {
        (FluentPalette::SURFACE_HOVER, Color32::WHITE)
    } else {
        (Color32::TRANSPARENT, FluentPalette::TEXT_SECONDARY)
    };
    if min_bg != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(min_rect, CornerRadius::ZERO, min_bg);
    }
    let nc = min_rect.center();
    ui.painter().line_segment(
        [Pos2::new(nc.x - 4.5, nc.y + 0.5), Pos2::new(nc.x + 4.5, nc.y + 0.5)],
        Stroke::new(1.3_f32, min_fg),
    );
    if min_resp.on_hover_text(t(I18nKey::WinMinimize)).clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }
}

/// Handles frameless window title-bar drag, double-click maximize, and 8-edge outer resize grips.
pub fn handle_frameless_window_chrome(ctx: &egui::Context, title_bar_rect: Rect) {
    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    let screen = ctx.screen_rect();

    // 1. 8-edge outer resize grips (5px border when not maximized)
    if !is_max && screen.width() > 64.0 && screen.height() > 64.0 {
        if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
            let m = 5.0_f32;
            let left = pos.x <= screen.left() + m;
            let right = pos.x >= screen.right() - m;
            let top = pos.y <= screen.top() + m;
            let bottom = pos.y >= screen.bottom() - m;
            let dir = match (left, right, top, bottom) {
                (true, _, true, _) => Some(egui::ResizeDirection::NorthWest),
                (_, true, true, _) => Some(egui::ResizeDirection::NorthEast),
                (true, _, _, true) => Some(egui::ResizeDirection::SouthWest),
                (_, true, _, true) => Some(egui::ResizeDirection::SouthEast),
                (true, _, _, _) => Some(egui::ResizeDirection::West),
                (_, true, _, _) => Some(egui::ResizeDirection::East),
                (_, _, true, _) => Some(egui::ResizeDirection::North),
                (_, _, _, true) => Some(egui::ResizeDirection::South),
                _ => None,
            };
            if let Some(d) = dir {
                let cursor = match d {
                    egui::ResizeDirection::NorthWest | egui::ResizeDirection::SouthEast => {
                        egui::CursorIcon::ResizeNwSe
                    }
                    egui::ResizeDirection::NorthEast | egui::ResizeDirection::SouthWest => {
                        egui::CursorIcon::ResizeNeSw
                    }
                    egui::ResizeDirection::West | egui::ResizeDirection::East => {
                        egui::CursorIcon::ResizeHorizontal
                    }
                    egui::ResizeDirection::North | egui::ResizeDirection::South => {
                        egui::CursorIcon::ResizeVertical
                    }
                };
                ctx.set_cursor_icon(cursor);
                if ctx.input(|i| i.pointer.primary_pressed()) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(d));
                    return;
                }
            }
        }
    }

    // 2. Title-bar drag & double-click maximize on unoccupied title-bar background
    if !ctx.is_pointer_over_area() || !ctx.wants_pointer_input() {
        if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
            if title_bar_rect.contains(pos) && pos.y > screen.top() + 5.0 {
                if ctx.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary)) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                } else if ctx.input(|i| i.pointer.primary_pressed()) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
            }
        }
    }
}
