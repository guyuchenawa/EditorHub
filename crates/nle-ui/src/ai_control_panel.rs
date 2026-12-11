use crossbeam_channel::Sender;
use egui::{Align, CornerRadius, Frame, Layout, RichText, Ui};
use nle_core::{AiExecutionMode, ModelProviderConfig, ModelRole, ProviderProtocol};

use crate::commands::{UiCommand, UiSnapshot};
use crate::i18n::{active_locale, t, Key as I18nKey, Locale};
use crate::theme::{FluentPalette, LayoutMetrics};
use crate::widgets::{hairline_divider, panel_section_header, primary_cta_button, secondary_button};

fn role_label(role: ModelRole, is_zh: bool) -> &'static str {
    match (role, is_zh) {
        (ModelRole::AgentLlm, true) => "主控模型",
        (ModelRole::VideoGen, true) => "视频生成",
        (ModelRole::ImageGen, true) => "图像生成",
        (ModelRole::AudioGen, true) => "音频生成",
        (ModelRole::AgentLlm, false) => "AgentLlm",
        (ModelRole::VideoGen, false) => "VideoGen",
        (ModelRole::ImageGen, false) => "ImageGen",
        (ModelRole::AudioGen, false) => "AudioGen",
    }
}

pub struct AiControlPanelState {
    pub selected_provider_idx: usize,
    pub api_key_draft: String,
    pub manual_model_draft: String,
    pub prompt_draft: String,
    pub selected_role: ModelRole,
    pub show_add_provider: bool,
    pub new_prov_name: String,
    pub new_prov_url: String,
    pub new_prov_protocol: ProviderProtocol,
}

impl Default for AiControlPanelState {
    fn default() -> Self {
        Self {
            selected_provider_idx: 0,
            api_key_draft: String::new(),
            manual_model_draft: String::new(),
            prompt_draft: String::new(),
            selected_role: ModelRole::AgentLlm,
            show_add_provider: false,
            new_prov_name: String::new(),
            new_prov_url: "https://api.openai.com/v1".into(),
            new_prov_protocol: ProviderProtocol::OpenAiCompat,
        }
    }
}

pub fn render_ai_control_panel(
    ui: &mut Ui,
    state: &mut AiControlPanelState,
    snap: &UiSnapshot,
    cmd_tx: &Sender<UiCommand>,
) {
    panel_section_header(ui, t(I18nKey::AiControlTab));
    ui.add_space(4.0);

    let is_zh = active_locale() == Locale::ZhCn;
    let providers = &snap.settings.model_control.providers;
    if providers.is_empty() {
        ui.label(RichText::new("No model providers configured.").color(FluentPalette::TEXT_MUTED));
        return;
    }
    if state.selected_provider_idx >= providers.len() {
        state.selected_provider_idx = 0;
    }

    egui::ScrollArea::vertical().show(ui, |ui| {
        // 1. Provider & Keyring Card
        Frame::new()
            .fill(FluentPalette::SURFACE_LAYER2)
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let active_provider = &providers[state.selected_provider_idx];
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("ai_ctrl_provider")
                        .selected_text(&active_provider.name)
                        .show_ui(ui, |ui| {
                            for (idx, p) in providers.iter().enumerate() {
                                ui.selectable_value(&mut state.selected_provider_idx, idx, &p.name);
                            }
                        });
                    if secondary_button(ui, None, t(I18nKey::FetchModelsBtn), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::ModelFetchList {
                            provider_id: active_provider.id.clone(),
                        });
                    }
                    if ui.small_button("+").clicked() {
                        state.show_add_provider = !state.show_add_provider;
                    }
                    if providers.len() > 1 && ui.small_button("×").clicked() {
                        let _ = cmd_tx.send(UiCommand::ModelDeleteProvider {
                            provider_id: active_provider.id.clone(),
                        });
                    }
                });

                if state.show_add_provider {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.new_prov_name)
                                .desired_width(90.0)
                                .hint_text(if is_zh { "名称" } else { "Name" }),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut state.new_prov_url)
                                .desired_width(120.0)
                                .hint_text("https://.../v1"),
                        );
                    });
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("new_prov_proto")
                            .selected_text(format!("{:?}", state.new_prov_protocol))
                            .width(120.0)
                            .show_ui(ui, |ui| {
                                for proto in [
                                    ProviderProtocol::OpenAiCompat,
                                    ProviderProtocol::GeminiCompat,
                                    ProviderProtocol::AnthropicCompat,
                                ] {
                                    ui.selectable_value(
                                        &mut state.new_prov_protocol,
                                        proto,
                                        format!("{proto:?}"),
                                    );
                                }
                            });
                        if secondary_button(
                            ui,
                            None,
                            if is_zh { "添加" } else { "Add" },
                            !state.new_prov_name.trim().is_empty() && !state.new_prov_url.trim().is_empty(),
                        )
                        .clicked()
                        {
                            let slug = state
                                .new_prov_name
                                .trim()
                                .to_ascii_lowercase()
                                .replace(' ', "-");
                            let _ = cmd_tx.send(UiCommand::ModelUpsertProvider(ModelProviderConfig {
                                id: slug.clone(),
                                name: state.new_prov_name.trim().to_string(),
                                base_url: state.new_prov_url.trim().to_string(),
                                protocol: state.new_prov_protocol,
                                key_alias: slug,
                                custom_headers: Default::default(),
                                timeout_secs: 30,
                                cached_models: Vec::new(),
                                manual_models: Vec::new(),
                            }));
                            state.new_prov_name.clear();
                            state.show_add_provider = false;
                        }
                    });
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.api_key_draft)
                            .password(true)
                            .desired_width(150.0)
                            .hint_text("sk-... (Keyring)"),
                    );
                    if secondary_button(ui, None, t(I18nKey::SaveKey), !state.api_key_draft.trim().is_empty()).clicked() {
                        let _ = cmd_tx.send(UiCommand::ModelSaveProviderKey {
                            key_alias: active_provider.key_alias.clone(),
                            api_key: state.api_key_draft.trim().to_string(),
                        });
                        state.api_key_draft.clear();
                    }
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.manual_model_draft)
                            .desired_width(150.0)
                            .hint_text("custom-model-id"),
                    );
                    if secondary_button(
                        ui,
                        None,
                        t(I18nKey::AddManualModelBtn),
                        !state.manual_model_draft.trim().is_empty(),
                    )
                    .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::ModelAddManualId {
                            provider_id: active_provider.id.clone(),
                            model_id: state.manual_model_draft.trim().to_string(),
                        });
                        state.manual_model_draft.clear();
                    }
                });

                // Role slot binding
                ui.add_space(4.0);
                let mut all_models: Vec<String> = active_provider
                    .cached_models
                    .iter()
                    .chain(active_provider.manual_models.iter())
                    .cloned()
                    .collect();
                all_models.sort();
                all_models.dedup();

                let current_bound = snap
                    .settings
                    .model_control
                    .slots
                    .iter()
                    .find(|b| b.role == state.selected_role)
                    .map(|b| b.model_id.as_str())
                    .unwrap_or("gpt-4o-mini");

                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("ai_ctrl_role")
                        .selected_text(role_label(state.selected_role, is_zh))
                        .width(88.0)
                        .show_ui(ui, |ui| {
                            for r in [
                                ModelRole::AgentLlm,
                                ModelRole::VideoGen,
                                ModelRole::ImageGen,
                                ModelRole::AudioGen,
                            ] {
                                ui.selectable_value(&mut state.selected_role, r, role_label(r, is_zh));
                            }
                        });
                    egui::ComboBox::from_id_salt("ai_ctrl_model_slot")
                        .selected_text(current_bound)
                        .width(136.0)
                        .show_ui(ui, |ui| {
                            for m in &all_models {
                                if ui.selectable_label(current_bound == m, m).clicked() {
                                    let _ = cmd_tx.send(UiCommand::ModelBindSlot {
                                        role: state.selected_role,
                                        provider_id: active_provider.id.clone(),
                                        model_id: m.clone(),
                                    });
                                }
                            }
                        });
                });
            });

        ui.add_space(6.0);

        // 2. Execution Mode + Prompt Card
        Frame::new()
            .fill(FluentPalette::SURFACE_LAYER2)
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let mut mode = snap.settings.model_control.execution_mode;
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(mode == AiExecutionMode::Confirm, t(I18nKey::ConfirmMode))
                        .clicked()
                    {
                        mode = AiExecutionMode::Confirm;
                        let _ = cmd_tx.send(UiCommand::ModelSetExecutionMode(mode));
                    }
                    if ui
                        .selectable_label(mode == AiExecutionMode::Auto, t(I18nKey::AutoMode))
                        .clicked()
                    {
                        mode = AiExecutionMode::Auto;
                        let _ = cmd_tx.send(UiCommand::ModelSetExecutionMode(mode));
                    }
                });

                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::multiline(&mut state.prompt_draft)
                        .desired_rows(3)
                        .desired_width(ui.available_width())
                        .hint_text(if is_zh {
                            "例如：给选中片段添加暗角和淡入"
                        } else {
                            "e.g. Add vignette + fade in to selected clip"
                        }),
                );

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let presets = if is_zh {
                        [
                            ("电影暗角 + 淡入", "给选中片段添加电影暗角和交叉溶解淡入"),
                            ("调整轨 + 冷色调", "新建调整轨并应用冷色调"),
                        ]
                    } else {
                        [
                            ("Vignette + Fade", "Add vignette and cross dissolve fade in to selected clip"),
                            ("Adj + Cool", "Add adjustment track and apply cool color grade"),
                        ]
                    };
                    for (label, prompt) in presets {
                        if ui.small_button(label).clicked() {
                            state.prompt_draft = prompt.to_string();
                        }
                    }
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if snap.ai_agent_busy {
                        if secondary_button(ui, None, t(I18nKey::StopAiPrompt), true).clicked() {
                            let _ = cmd_tx.send(UiCommand::AiAgentStop);
                        }
                    } else if primary_cta_button(
                        ui,
                        None,
                        t(I18nKey::SendAiPrompt),
                        !state.prompt_draft.trim().is_empty(),
                        false,
                    )
                    .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::AiAgentSendPrompt {
                            prompt: state.prompt_draft.trim().to_string(),
                        });
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{} tok · {}ms", snap.ai_agent_tokens, snap.ai_agent_elapsed_ms))
                                .monospace()
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::TEXT_MUTED),
                        );
                    });
                });
            });

        // 3. Pending Plan Confirmation
        if !snap.pending_ai_actions.is_empty() {
            ui.add_space(6.0);
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER2)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    for (idx, (tool, summary, approved)) in snap.pending_ai_actions.iter().enumerate() {
                        let mut checked = *approved;
                        if ui
                            .checkbox(&mut checked, format!("{tool}: {summary}"))
                            .changed()
                        {
                            let _ = cmd_tx.send(UiCommand::AiAgentTogglePlanAction { index: idx });
                        }
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if primary_cta_button(ui, None, t(I18nKey::ConfirmExecutePlan), true, false).clicked() {
                            let _ = cmd_tx.send(UiCommand::AiAgentConfirmPlan);
                        }
                        if secondary_button(ui, None, t(I18nKey::CancelPlan), true).clicked() {
                            let _ = cmd_tx.send(UiCommand::AiAgentCancelPlan);
                        }
                    });
                });
        }

        if snap.can_undo {
            ui.add_space(4.0);
            if secondary_button(ui, None, t(I18nKey::UndoAiAction), true).clicked() {
                let _ = cmd_tx.send(UiCommand::Undo);
            }
        }

        hairline_divider(ui);
        for line in snap.ai_agent_log.iter().rev().take(12) {
            ui.label(
                RichText::new(line)
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::TEXT_SECONDARY),
            );
        }
    });
}
