//! Unified 4px-grid layout constants, responsive breakpoints, and aligned form helpers
//! for all EditorHub workspaces and modals.

use egui::{Align, Layout, RichText, Ui, Vec2};

use crate::theme::FluentPalette;

pub const GRID_XS: f32 = 4.0;
pub const GRID_SM: f32 = 8.0;
pub const GRID_MD: f32 = 10.0;
pub const GRID_LG: f32 = 12.0;

pub const TOP_BAR_H: f32 = 36.0;
pub const SUB_BAR_H: f32 = 32.0;
pub const TRANSPORT_BAR_H: f32 = 34.0;
pub const TIMELINE_BAR_H: f32 = 30.0;
pub const STATUS_BAR_H: f32 = 22.0;
pub const CONTROL_H: f32 = 24.0;

pub const TITLE_FONT: f32 = 18.0;
pub const SECTION_FONT: f32 = 13.0;
pub const BODY_FONT: f32 = 12.5;
pub const CAPTION_FONT: f32 = 11.5;

pub const LABEL_COL_W: f32 = 96.0;
pub const SETTINGS_LABEL_W: f32 = 108.0;
pub const READOUT_W: f32 = 56.0;

pub const NARROW_BREAKPOINT: f32 = 1360.0;
pub const CENTRAL_MIN_W: f32 = 480.0;
pub const CENTRAL_MIN_RATIO: f32 = 0.42;

/// Computes responsive sidebar width based on current viewport width.
#[inline]
pub fn clamp_sidebar_width(
    screen_w: f32,
    default_w: f32,
    narrow_w: f32,
    min_w: f32,
    max_w: f32,
) -> f32 {
    let target = if screen_w < NARROW_BREAKPOINT {
        narrow_w
    } else {
        default_w
    };
    target.clamp(min_w, max_w)
}

/// Renders a strictly aligned two-column form row:
/// fixed-width right-aligned truncated label + left-aligned control filling remaining width.
pub fn aligned_form_row<R>(
    ui: &mut Ui,
    label_w: f32,
    label: &str,
    add_control: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GRID_SM;
        ui.allocate_ui_with_layout(
            Vec2::new(label_w, CONTROL_H),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(label)
                            .size(BODY_FONT)
                            .color(FluentPalette::TEXT_SECONDARY),
                    )
                    .truncate(),
                );
            },
        );
        ui.with_layout(Layout::left_to_right(Align::Center), add_control)
            .inner
    })
    .inner
}
