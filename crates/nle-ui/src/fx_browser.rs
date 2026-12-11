use crossbeam_channel::Sender;
use egui::{CornerRadius, Frame, RichText, Sense, Ui};
use nle_core::{
    builtin_fx_catalog, ClipId, ClipTransition, EffectCategory, TransitionKind, TICKS_PER_SECOND,
};

use crate::commands::{UiCommand, UiSnapshot};
use crate::i18n::{active_locale, t, Key as I18nKey, Locale};
use crate::theme::{FluentPalette, LayoutMetrics};
use crate::widgets::{hairline_divider, panel_section_header};

#[derive(Default)]
pub struct FxBrowserState {
    pub search: String,
    pub category: Option<EffectCategory>,
    pub dragging_fx_id: Option<String>,
}

pub fn render_fx_browser(
    ui: &mut Ui,
    state: &mut FxBrowserState,
    snap: &UiSnapshot,
    selected_clip: Option<ClipId>,
    cmd_tx: &Sender<UiCommand>,
) {
    panel_section_header(ui, t(I18nKey::EffectsBrowserTitle));
    ui.add_space(4.0);

    let is_zh = active_locale() == Locale::ZhCn;
    ui.add(
        egui::TextEdit::singleline(&mut state.search)
            .desired_width(ui.available_width())
            .hint_text(if is_zh {
                "搜索特效 / 转场..."
            } else {
                "Search FX / Transitions..."
            }),
    );
    ui.add_space(4.0);

    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(state.category.is_none(), if is_zh { "全部" } else { "All" })
            .clicked()
        {
            state.category = None;
        }
        for (cat, label) in [
            (EffectCategory::BlurSharpen, if is_zh { "模糊锐化" } else { "Blur" }),
            (EffectCategory::StylizeGlow, if is_zh { "风格光效" } else { "Stylize" }),
            (EffectCategory::KeyingMask, if is_zh { "抠像遮罩" } else { "Keying" }),
            (EffectCategory::Distort, if is_zh { "画面变形" } else { "Distort" }),
        ] {
            if ui
                .selectable_label(state.category == Some(cat), label)
                .clicked()
            {
                state.category = Some(cat);
            }
        }
    });
    hairline_divider(ui);

    let q = state.search.trim().to_ascii_lowercase();
    let is_zh = active_locale() == Locale::ZhCn;

    egui::ScrollArea::vertical().show(ui, |ui| {
        for entry in builtin_fx_catalog() {
            if let Some(cat) = state.category {
                if entry.category != cat {
                    continue;
                }
            }
            let title = if is_zh { entry.name_zh } else { entry.name_en };
            if !q.is_empty()
                && !title.to_ascii_lowercase().contains(&q)
                && !entry.id.to_ascii_lowercase().contains(&q)
            {
                continue;
            }
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER2)
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let resp = ui.horizontal(|ui| {
                        ui.label(RichText::new(title).size(LayoutMetrics::BODY_SIZE));
                        if let Some(cid) = selected_clip {
                            if ui.small_button("+ FX").clicked() {
                                let _ = cmd_tx.send(UiCommand::ClipAddEffect {
                                    clip_id: cid,
                                    fx_id: entry.id.to_string(),
                                });
                            }
                        }
                    });
                    let interact = ui.interact(
                        resp.response.rect,
                        ui.id().with(("fx_item", entry.id)),
                        Sense::click_and_drag(),
                    );
                    if interact.double_clicked() {
                        if let Some(cid) = selected_clip {
                            let _ = cmd_tx.send(UiCommand::ClipAddEffect {
                                clip_id: cid,
                                fx_id: entry.id.to_string(),
                            });
                        }
                    }
                    if interact.drag_started() {
                        state.dragging_fx_id = Some(entry.id.to_string());
                        egui::DragAndDrop::set_payload(ui.ctx(), entry.id.to_string());
                    }
                });
            ui.add_space(2.0);
        }

        hairline_divider(ui);
        ui.label(
            RichText::new(t(I18nKey::TransitionsLabel))
                .strong()
                .size(LayoutMetrics::CAPTION_SIZE)
                .color(FluentPalette::TEXT_SECONDARY),
        );
        ui.add_space(4.0);
        for (kind, label_en, label_zh) in [
            (TransitionKind::CrossDissolve, "Cross Dissolve", "交叉溶解"),
            (TransitionKind::DipToBlack, "Dip to Black", "黑场过渡"),
            (TransitionKind::DipToWhite, "Dip to White", "白场过渡"),
            (TransitionKind::Wipe, "Wipe", "划像"),
            (TransitionKind::PushSlide, "Push / Slide", "推拉"),
        ] {
            let label = if is_zh { label_zh } else { label_en };
            if !q.is_empty() && !label.to_ascii_lowercase().contains(&q) && !label_en.to_ascii_lowercase().contains(&q) {
                continue;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).size(LayoutMetrics::CAPTION_SIZE));
                if let Some(cid) = selected_clip {
                    if ui.small_button(if is_zh { "入" } else { "In" }).clicked() {
                        let _ = cmd_tx.send(UiCommand::ClipSetTransition {
                            clip_id: cid,
                            is_in: true,
                            transition: Some(ClipTransition {
                                kind,
                                duration_ticks: TICKS_PER_SECOND / 2,
                            }),
                        });
                    }
                    if ui.small_button(if is_zh { "出" } else { "Out" }).clicked() {
                        let _ = cmd_tx.send(UiCommand::ClipSetTransition {
                            clip_id: cid,
                            is_in: false,
                            transition: Some(ClipTransition {
                                kind,
                                duration_ticks: TICKS_PER_SECOND / 2,
                            }),
                        });
                    }
                }
            });
        }

        if !snap.script_effects.is_empty() {
            hairline_divider(ui);
            ui.label(
                RichText::new(t(I18nKey::ScriptEffects))
                    .strong()
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::TEXT_SECONDARY),
            );
            for fx in &snap.script_effects {
                let sel = snap.active_script_effect.as_deref() == Some(fx.id.as_str());
                if ui.selectable_label(sel, &fx.name).clicked() {
                    let _ = cmd_tx.send(UiCommand::SetActiveScriptEffect {
                        effect_id: Some(fx.id.clone()),
                        mix: snap.script_effect_mix,
                    });
                }
            }
        }
    });
}
