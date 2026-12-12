use crossbeam_channel::Sender;
use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use nle_core::video_pro::{AutoReframePreset, TitleAnimKind, TitleTemplateKind};
use nle_core::ClipId;

use crate::commands::{UiCommand, UiSnapshot};
use crate::i18n::{active_locale, Locale};
use crate::theme::FluentPalette;
use crate::widgets::{hairline_divider, panel_section_header, secondary_button};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScopeViewMode {
    #[default]
    Waveform,
    RgbParade,
    Vectorscope,
    Histogram,
    Quad,
}

#[derive(Debug, Default)]
pub struct VideoProPanelState {
    pub scope_mode: ScopeViewMode,
    pub marker_label_draft: String,
    pub stab_smoothness: f32,
}

pub fn render_video_pro_panel(
    ui: &mut Ui,
    state: &mut VideoProPanelState,
    snap: &UiSnapshot,
    selected_clip_id: Option<ClipId>,
    cmd_tx: &Sender<UiCommand>,
) {
    let is_zh = active_locale() == Locale::ZhCn;
    panel_section_header(ui, if is_zh { "示波器与专业剪辑" } else { "Scopes & Pro" });
    ui.add_space(4.0);

    egui::ScrollArea::vertical().show(ui, |ui| {
        // 1. Video Scopes
        ui.horizontal_wrapped(|ui| {
            for (mode, lbl) in [
                (ScopeViewMode::Waveform, if is_zh { "波形" } else { "Wave" }),
                (ScopeViewMode::RgbParade, "RGB"),
                (ScopeViewMode::Vectorscope, if is_zh { "矢量" } else { "Vec" }),
                (ScopeViewMode::Histogram, if is_zh { "直方图" } else { "Hist" }),
                (ScopeViewMode::Quad, if is_zh { "四分屏" } else { "Quad" }),
            ] {
                ui.selectable_value(&mut state.scope_mode, mode, lbl);
            }
        });

        let (scope_rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 110.0), Sense::hover());
        ui.painter()
            .rect_filled(scope_rect, CornerRadius::same(4), FluentPalette::WELL_BG);
        ui.painter().rect_stroke(
            scope_rect,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE),
            egui::StrokeKind::Inside,
        );

        if let Some(sc) = &snap.video_scopes {
            match state.scope_mode {
                ScopeViewMode::Waveform | ScopeViewMode::Quad => {
                    let cols = 128usize;
                    let cw = scope_rect.width() / cols as f32;
                    for x in 0..cols {
                        let mut max_y = 0usize;
                        for y in 0..64 {
                            if sc.luma_waveform[y * cols + x] > 0 {
                                max_y = y;
                                break;
                            }
                        }
                        let h = ((63 - max_y) as f32 / 63.0) * (scope_rect.height() - 8.0);
                        let px = scope_rect.left() + x as f32 * cw;
                        ui.painter().rect_filled(
                            Rect::from_min_max(
                                Pos2::new(px, scope_rect.bottom() - 4.0 - h),
                                Pos2::new(px + cw.max(1.0), scope_rect.bottom() - 4.0),
                            ),
                            0.0,
                            Color32::from_rgb(188, 188, 196),
                        );
                    }
                }
                ScopeViewMode::RgbParade => {
                    let cw = scope_rect.width() / 64.0;
                    for x in 0..64 {
                        let mut sum = 0u32;
                        for y in 0..64 {
                            sum += sc.rgb_parade[y * 64 + x];
                        }
                        let h = ((sum as f32).min(40.0) / 40.0) * (scope_rect.height() - 8.0);
                        let px = scope_rect.left() + x as f32 * cw;
                        ui.painter().rect_filled(
                            Rect::from_min_max(
                                Pos2::new(px, scope_rect.bottom() - 4.0 - h),
                                Pos2::new(px + cw.max(1.0), scope_rect.bottom() - 4.0),
                            ),
                            0.0,
                            Color32::from_rgb(172, 172, 180),
                        );
                    }
                }
                ScopeViewMode::Vectorscope => {
                    let c = scope_rect.center();
                    let r = (scope_rect.height() * 0.42).min(scope_rect.width() * 0.42);
                    ui.painter().circle_stroke(
                        c,
                        r,
                        Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG),
                    );
                    for vy in 0..64 {
                        for vx in 0..64 {
                            if sc.vectorscope[vy * 64 + vx] > 0 {
                                let px = scope_rect.left() + (vx as f32 / 63.0) * scope_rect.width();
                                let py = scope_rect.top() + (vy as f32 / 63.0) * scope_rect.height();
                                ui.painter().rect_filled(
                                    Rect::from_center_size(Pos2::new(px, py), Vec2::splat(2.0)),
                                    0.0,
                                    Color32::from_rgb(200, 200, 208),
                                );
                            }
                        }
                    }
                }
                ScopeViewMode::Histogram => {
                    let cw = scope_rect.width() / 64.0;
                    let max_v = (0..64)
                        .map(|i| sc.histogram[3 * 256 + i * 4])
                        .max()
                        .unwrap_or(1)
                        .max(1) as f32;
                    for i in 0..64 {
                        let v = sc.histogram[3 * 256 + i * 4] as f32;
                        let h = (v / max_v) * (scope_rect.height() - 8.0);
                        let px = scope_rect.left() + i as f32 * cw;
                        ui.painter().rect_filled(
                            Rect::from_min_max(
                                Pos2::new(px, scope_rect.bottom() - 4.0 - h),
                                Pos2::new(px + cw.max(1.0), scope_rect.bottom() - 4.0),
                            ),
                            0.0,
                            Color32::from_rgb(180, 180, 188),
                        );
                    }
                }
            }
        } else {
            ui.painter().text(
                scope_rect.center(),
                egui::Align2::CENTER_CENTER,
                if is_zh { "等待画面帧..." } else { "Waiting for frame..." },
                egui::FontId::proportional(11.5),
                FluentPalette::TEXT_MUTED,
            );
        }

        hairline_divider(ui);

        // 2. Safe Guides
        ui.label(RichText::new(if is_zh { "安全框与辅助线" } else { "Safe Guides" }).strong());
        ui.horizontal(|ui| {
            let mut safe = snap.safe_guides.show_title_action_safe;
            let mut thirds = snap.safe_guides.show_rule_of_thirds;
            if ui.checkbox(&mut safe, if is_zh { "安全框" } else { "Title/Action" }).changed()
                || ui.checkbox(&mut thirds, if is_zh { "三分线" } else { "Thirds" }).changed()
            {
                let _ = cmd_tx.send(UiCommand::ToggleSafeGuides {
                    title_action_safe: safe,
                    rule_of_thirds: thirds,
                });
            }
        });

        hairline_divider(ui);

        // 3. Compound Clip, Link & J/L-Cut, Auto-Reframe, Stabilization, Title Style
        if let Some(cid) = selected_clip_id {
            ui.label(RichText::new(if is_zh { "剪辑与重构图" } else { "Clip Pro Tools" }).strong());
            ui.horizontal_wrapped(|ui| {
                if secondary_button(ui, None, if is_zh { "复合片段" } else { "Compound" }, true).clicked() {
                    let _ = cmd_tx.send(UiCommand::CreateCompoundClip {
                        clip_ids: vec![cid],
                        name: "Compound Clip".into(),
                    });
                }
                if secondary_button(ui, None, if is_zh { "音画链接" } else { "Link" }, true).clicked() {
                    let _ = cmd_tx.send(UiCommand::ToggleClipLink { clip_id: cid });
                }
                if secondary_button(ui, None, "J-Cut -12f", true).clicked() {
                    let _ = cmd_tx.send(UiCommand::JlCutTrim {
                        clip_id: cid,
                        delta_audio_offset: -240_000,
                    });
                }
                if secondary_button(ui, None, "L-Cut +12f", true).clicked() {
                    let _ = cmd_tx.send(UiCommand::JlCutTrim {
                        clip_id: cid,
                        delta_audio_offset: 240_000,
                    });
                }
            });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (preset, lbl) in [
                    (AutoReframePreset::Landscape16x9, "16:9"),
                    (AutoReframePreset::Portrait9x16, "9:16"),
                    (AutoReframePreset::Square1x1, "1:1"),
                    (AutoReframePreset::Social4x5, "4:5"),
                ] {
                    if secondary_button(ui, None, lbl, true).clicked() {
                        let _ = cmd_tx.send(UiCommand::SetClipAutoReframe {
                            clip_id: cid,
                            preset,
                        });
                    }
                }
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if secondary_button(ui, None, if is_zh { "画面防抖" } else { "Stabilize" }, true).clicked() {
                    let _ = cmd_tx.send(UiCommand::SetClipStabilization {
                        clip_id: cid,
                        enabled: true,
                        smoothness: state.stab_smoothness.max(0.5),
                    });
                }
                if secondary_button(ui, None, if is_zh { "下三分之一标题" } else { "Lower Third" }, true).clicked() {
                    let mut style = nle_core::video_pro::TitleStyleConfig::default();
                    style.template = TitleTemplateKind::LowerThird;
                    style.animation = TitleAnimKind::Fade;
                    let _ = cmd_tx.send(UiCommand::SetClipTitleStyle {
                        clip_id: cid,
                        style,
                    });
                }
            });
        } else {
            ui.label(
                RichText::new(if is_zh { "选中片段以启用复合片段 / J-L Cut / 重构图" } else { "Select a clip for Pro tools" })
                    .small()
                    .color(FluentPalette::TEXT_MUTED),
            );
        }

        hairline_divider(ui);

        // 4. Markers
        ui.label(RichText::new(if is_zh { "时间轴标记点 (M)" } else { "Markers (M)" }).strong());
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.marker_label_draft)
                    .desired_width(120.0)
                    .hint_text(if is_zh { "标记备注" } else { "Marker note" }),
            );
            if secondary_button(ui, None, if is_zh { "+ 打点" } else { "+ Marker" }, true).clicked() {
                let lbl = if state.marker_label_draft.trim().is_empty() {
                    "Marker".to_string()
                } else {
                    state.marker_label_draft.trim().to_string()
                };
                state.marker_label_draft.clear();
                let _ = cmd_tx.send(UiCommand::AddTimelineMarker {
                    position: snap.sequence.playhead,
                    label: lbl,
                });
            }
        });
        for m in &snap.sequence.markers {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{:.2}s · {}", m.position as f64 / 600_000.0, m.label))
                        .monospace()
                        .small(),
                );
                if ui.small_button("×").clicked() {
                    let _ = cmd_tx.send(UiCommand::DeleteTimelineMarker { marker_id: m.id });
                }
            });
        }
    });
}
