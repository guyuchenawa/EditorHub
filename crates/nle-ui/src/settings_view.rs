//! Global Settings modal (`SettingsDialogState`) styled strictly with Classic Apple HIG
//! Solid Dark neutrals (`#161618` left nav / `#1C1C1E` content / single `1px` `#2A2A30` divider).
//!
//! Zero Liquid Glass, zero nested double borders, zero disk I/O inside `render()`.

use std::collections::{HashMap, HashSet};

use crossbeam_channel::Sender;
use egui::{
    Align, Color32, CornerRadius, Frame, Key, Layout, Modifiers, RichText, ScrollArea, Stroke, Ui,
    Vec2,
};
use nle_core::{
    AppSettings, AudioMidiSettings, ExportSettings, GeneralSettings, NamingConflictPolicy,
    PerformanceSettings, ProxyResolution, ShortcutCategory, ShortcutMap, StartupBehavior,
    UiDensity, WorkspaceMode,
};

use crate::commands::{UiCommand, UiSnapshot};
use crate::i18n::{self, t, Key as I18nKey, Locale};
use crate::icons::Icon;
use crate::theme::{FluentPalette, LayoutMetrics};
use crate::widgets::{
    ghost_icon_button, hairline_divider, inline_pill_badge, primary_cta_button, secondary_button,
};

const NAV_BG: Color32 = Color32::from_rgb(22, 22, 24); // #161618
const CONTENT_BG: Color32 = Color32::from_rgb(28, 28, 30); // #1C1C1E
const LABEL_COL_W: f32 = 136.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsCategory {
    General,
    AudioMidi,
    Performance,
    AiPlugins,
    Export,
    Shortcuts,
    About,
}

impl SettingsCategory {
    pub const ALL: [Self; 7] = [
        Self::General,
        Self::AudioMidi,
        Self::Performance,
        Self::AiPlugins,
        Self::Export,
        Self::Shortcuts,
        Self::About,
    ];

    fn title_key(self) -> I18nKey {
        match self {
            Self::General => I18nKey::SetCatGeneral,
            Self::AudioMidi => I18nKey::SetCatAudioMidi,
            Self::Performance => I18nKey::SetCatPerformance,
            Self::AiPlugins => I18nKey::SetCatAiPlugins,
            Self::Export => I18nKey::SetCatExport,
            Self::Shortcuts => I18nKey::SetCatShortcuts,
            Self::About => I18nKey::SetCatAbout,
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::General => Icon::Settings,
            Self::AudioMidi => Icon::Audio,
            Self::Performance => Icon::Sliders,
            Self::AiPlugins => Icon::Key,
            Self::Export => Icon::Encoder,
            Self::Shortcuts => Icon::PianoRoll,
            Self::About => Icon::Sparkles,
        }
    }
}

pub struct SettingsDialogState {
    pub open: bool,
    pub active_category: SettingsCategory,
    draft: AppSettings,
    draft_synced: bool,

    // Transient UI-only form drafts (never persisted to settings.json)
    vst3_path_draft: String,
    confirm_clear_cache: bool,
    ai_key_drafts: HashMap<String, String>,
    shortcut_search: String,
    recording_shortcut_id: Option<String>,
    copied_diag_feedback: bool,
}

impl Default for SettingsDialogState {
    fn default() -> Self {
        Self {
            open: false,
            active_category: SettingsCategory::General,
            draft: AppSettings::default(),
            draft_synced: false,
            vst3_path_draft: String::new(),
            confirm_clear_cache: false,
            ai_key_drafts: HashMap::new(),
            shortcut_search: String::new(),
            recording_shortcut_id: None,
            copied_diag_feedback: false,
        }
    }
}

impl SettingsDialogState {
    pub fn open_with(&mut self, current: &AppSettings) {
        self.draft = current.clone();
        self.draft_synced = true;
        self.open = true;
        self.confirm_clear_cache = false;
        self.recording_shortcut_id = None;
        self.copied_diag_feedback = false;
    }

    pub fn toggle_with(&mut self, current: &AppSettings) {
        if self.open {
            self.open = false;
            self.recording_shortcut_id = None;
        } else {
            self.open_with(current);
        }
    }

    pub fn render(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
        locale: &mut Locale,
    ) {
        if !self.open {
            return;
        }
        if !self.draft_synced {
            self.draft = snap.settings.clone();
            self.draft_synced = true;
        }

        // Handle Esc: if recording a shortcut, cancel recording; otherwise close settings dialog.
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.recording_shortcut_id.is_some() {
                self.recording_shortcut_id = None;
            } else {
                self.open = false;
                return;
            }
        }

        // Capture live shortcut recording if active
        if let Some(target_id) = self.recording_shortcut_id.clone() {
            if let Some(chord) = capture_pressed_chord(ctx) {
                self.draft.shortcuts.set_chord(&target_id, chord);
                self.recording_shortcut_id = None;
            }
        }

        let screen = ctx.screen_rect();
        let win_w = (screen.width() - 64.0).clamp(680.0, 880.0);
        let win_h = (screen.height() - 64.0).clamp(480.0, 620.0);
        let header_h = 38.0_f32;
        let footer_h = 44.0_f32;
        let body_h = (win_h - header_h - footer_h - 2.0).max(200.0);
        let nav_w = 180.0_f32;
        let right_w = (win_w - nav_w - 1.0).max(300.0);
        let modal_pos = egui::Pos2::new(
            (screen.center().x - win_w * 0.5).max(screen.left() + 8.0),
            (screen.center().y - win_h * 0.5).max(screen.top() + 8.0),
        );

        // Non-blur solid dark scrim to block stray clicks behind the modal
        egui::Area::new(egui::Id::new("editorhub_settings_scrim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .movable(false)
            .fade_in(false)
            .interactable(true)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::ZERO,
                    Color32::from_black_alpha(128),
                );
            });

        egui::Area::new(egui::Id::new("editorhub_settings_modal"))
            .order(egui::Order::Foreground)
            .fixed_pos(modal_pos)
            .movable(false)
            .fade_in(false)
            .constrain(true)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_min_size(Vec2::new(win_w, win_h));
                ui.set_max_size(Vec2::new(win_w, win_h));
                Frame::new()
                    .fill(CONTENT_BG)
                    .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::ZERO)
                    .show(ui, |ui| {
                        ui.set_min_size(Vec2::new(win_w, win_h));
                        ui.set_max_size(Vec2::new(win_w, win_h));
                        ui.spacing_mut().item_spacing = Vec2::ZERO;

                        // 1. Top Modal Header (38px fixed)
                        Frame::new()
                            .fill(NAV_BG)
                            .inner_margin(egui::Margin::symmetric(14, 6))
                            .show(ui, |ui| {
                                ui.set_min_size(Vec2::new(win_w - 28.0, header_h - 12.0));
                                ui.set_max_size(Vec2::new(win_w - 28.0, header_h - 12.0));
                                ui.horizontal_centered(|ui| {
                                    ui.label(
                                        RichText::new(t(I18nKey::SettingsTitle))
                                            .size(14.5)
                                            .strong()
                                            .color(FluentPalette::TEXT_PRIMARY),
                                    );
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new("Ctrl+,")
                                            .monospace()
                                            .size(LayoutMetrics::CAPTION_SIZE)
                                            .color(FluentPalette::TEXT_MUTED),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ghost_icon_button(
                                            ui,
                                            Icon::Close,
                                            false,
                                            true,
                                            t(I18nKey::ClosePanel),
                                        )
                                        .clicked()
                                        {
                                            self.open = false;
                                        }
                                    });
                                });
                            });
                        draw_exact_hairline(ui, win_w);

                        // 2. Middle Split: Left 180px Nav (#161618) | 1px #2A2A30 | Right Content (#1C1C1E)
                        ui.allocate_ui_with_layout(
                            Vec2::new(win_w, body_h),
                            Layout::left_to_right(Align::Min),
                            |ui| {
                                ui.spacing_mut().item_spacing = Vec2::ZERO;

                                // Left Navigation Rail (180px fixed)
                                Frame::new()
                                    .fill(NAV_BG)
                                    .inner_margin(egui::Margin::same(8))
                                    .show(ui, |ui| {
                                        ui.set_min_size(Vec2::new(nav_w - 16.0, body_h - 16.0));
                                        ui.set_max_size(Vec2::new(nav_w - 16.0, body_h - 16.0));
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 4.0;
                                            for cat in SettingsCategory::ALL {
                                                let active = self.active_category == cat;
                                                let text_col = if active {
                                                    FluentPalette::TEXT_PRIMARY
                                                } else {
                                                    FluentPalette::TEXT_SECONDARY
                                                };
                                                let (rect, resp) = ui.allocate_exact_size(
                                                    Vec2::new(nav_w - 16.0, 30.0),
                                                    egui::Sense::click(),
                                                );
                                                let bg = if active {
                                                    FluentPalette::SURFACE_LAYER2
                                                } else if resp.hovered() {
                                                    FluentPalette::SURFACE_HOVER
                                                } else {
                                                    Color32::TRANSPARENT
                                                };
                                                if bg != Color32::TRANSPARENT {
                                                    ui.painter().rect_filled(
                                                        rect,
                                                        CornerRadius::same(5),
                                                        bg,
                                                    );
                                                }
                                                if active {
                                                    let bar = egui::Rect::from_min_size(
                                                        egui::Pos2::new(rect.left() + 2.0, rect.top() + 6.0),
                                                        Vec2::new(2.5, rect.height() - 12.0),
                                                    );
                                                    ui.painter().rect_filled(
                                                        bar,
                                                        CornerRadius::same(1),
                                                        FluentPalette::TEXT_PRIMARY,
                                                    );
                                                }
                                                let ic_rect = egui::Rect::from_center_size(
                                                    egui::Pos2::new(rect.left() + 18.0, rect.center().y),
                                                    Vec2::splat(14.0),
                                                );
                                                crate::icons::draw_icon(
                                                    ui.painter(),
                                                    ic_rect,
                                                    cat.icon(),
                                                    if active {
                                                        Color32::WHITE
                                                    } else {
                                                        FluentPalette::TEXT_SECONDARY
                                                    },
                                                );
                                                ui.painter().text(
                                                    egui::Pos2::new(rect.left() + 32.0, rect.center().y),
                                                    egui::Align2::LEFT_CENTER,
                                                    t(cat.title_key()),
                                                    egui::FontId::proportional(LayoutMetrics::BODY_SIZE),
                                                    text_col,
                                                );
                                                if resp.clicked() {
                                                    self.active_category = cat;
                                                    self.confirm_clear_cache = false;
                                                    self.recording_shortcut_id = None;
                                                }
                                            }
                                        });
                                    });

                                // Single 1px vertical hairline (#2A2A30)
                                let (div_rect, _) = ui.allocate_exact_size(
                                    Vec2::new(1.0, body_h),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(
                                    div_rect,
                                    CornerRadius::ZERO,
                                    FluentPalette::STROKE_SUBTLE,
                                );

                                // Right Scrollable Form Content (#1C1C1E)
                                let inner_w = (right_w - 32.0).max(260.0);
                                let inner_h = (body_h - 32.0).max(160.0);
                                Frame::new()
                                    .fill(CONTENT_BG)
                                    .inner_margin(egui::Margin::same(16))
                                    .show(ui, |ui| {
                                        ui.set_min_size(Vec2::new(inner_w, inner_h));
                                        ui.set_max_size(Vec2::new(inner_w, inner_h));
                                        ScrollArea::vertical()
                                            .id_salt("settings_content_scroll")
                                            .auto_shrink([false, false])
                                            .max_width(inner_w)
                                            .max_height(inner_h)
                                            .show(ui, |ui| {
                                                ui.vertical(|ui| {
                                                    ui.set_min_width(inner_w - 12.0);
                                                    ui.set_max_width(inner_w - 12.0);
                                                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 8.0);
                                                    match self.active_category {
                                                        SettingsCategory::General => {
                                                            self.render_general(ui, snap, cmd_tx, locale);
                                                        }
                                                        SettingsCategory::AudioMidi => {
                                                            self.render_audio_midi(ui, snap, cmd_tx);
                                                        }
                                                        SettingsCategory::Performance => {
                                                            self.render_performance(ui, snap, cmd_tx);
                                                        }
                                                        SettingsCategory::AiPlugins => {
                                                            self.render_ai_plugins(ui, snap, cmd_tx);
                                                        }
                                                        SettingsCategory::Export => {
                                                            self.render_export(ui, snap, cmd_tx);
                                                        }
                                                        SettingsCategory::Shortcuts => {
                                                            self.render_shortcuts(ui);
                                                        }
                                                        SettingsCategory::About => {
                                                            self.render_about(ctx, ui, snap, cmd_tx);
                                                        }
                                                    }
                                                });
                                            });
                                    });
                            },
                        );

                        // 3. Fixed Bottom Action Bar (44px, single 1px top hairline)
                        draw_exact_hairline(ui, win_w);
                        Frame::new()
                            .fill(NAV_BG)
                            .inner_margin(egui::Margin::symmetric(14, 8))
                            .show(ui, |ui| {
                                ui.set_min_size(Vec2::new(win_w - 28.0, footer_h - 16.0));
                                ui.set_max_size(Vec2::new(win_w - 28.0, footer_h - 16.0));
                                ui.horizontal_centered(|ui| {
                                    if secondary_button(ui, None, t(I18nKey::SetResetTab), true)
                                        .clicked()
                                    {
                                        self.reset_active_category_defaults(locale);
                                    }
                                    if self.draft.requires_engine_restart_vs(&snap.settings) {
                                        ui.add_space(8.0);
                                        inline_pill_badge(
                                            ui,
                                            t(I18nKey::SetRestartNotice),
                                            FluentPalette::CLIP_AI_PENDING_ACCENT,
                                        );
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        if primary_cta_button(
                                            ui,
                                            None,
                                            t(I18nKey::SetApplySave),
                                            true,
                                            false,
                                        )
                                        .clicked()
                                        {
                                            let applied = self.draft.clone().sanitized();
                                            let next_loc = Locale::parse(&applied.general.language);
                                            if *locale != next_loc {
                                                *locale = next_loc;
                                                i18n::set_active_locale(next_loc);
                                                i18n::persist_locale(next_loc);
                                            }
                                            let _ = cmd_tx.send(UiCommand::ApplySettings(applied));
                                            self.open = false;
                                        }
                                        if secondary_button(ui, None, t(I18nKey::Cancel), true)
                                            .clicked()
                                        {
                                            let orig_loc =
                                                Locale::parse(&snap.settings.general.language);
                                            if *locale != orig_loc {
                                                *locale = orig_loc;
                                                i18n::set_active_locale(orig_loc);
                                            }
                                            self.open = false;
                                        }
                                    });
                                });
                            });
                    });
            });
    }

    fn reset_active_category_defaults(&mut self, locale: &mut Locale) {
        match self.active_category {
            SettingsCategory::General => {
                self.draft.general = GeneralSettings::default();
                let next_loc = Locale::parse(&self.draft.general.language);
                *locale = next_loc;
                i18n::set_active_locale(next_loc);
            }
            SettingsCategory::AudioMidi => {
                self.draft.audio_midi = AudioMidiSettings::default();
            }
            SettingsCategory::Performance => {
                self.draft.performance = PerformanceSettings::default();
            }
            SettingsCategory::AiPlugins => {
                self.draft.ai_plugins = Default::default();
            }
            SettingsCategory::Export => {
                self.draft.export = ExportSettings::default();
            }
            SettingsCategory::Shortcuts => {
                self.draft.shortcuts.reset_defaults();
            }
            SettingsCategory::About => {}
        }
    }

    fn render_general(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
        locale: &mut Locale,
    ) {
        section_heading(ui, t(I18nKey::SetCatGeneral));

        form_row(ui, t(I18nKey::SetLanguage), |ui| {
            let mut is_zh = self.draft.general.language != "en-US";
            ui.horizontal(|ui| {
                if ui.selectable_label(is_zh, "简体中文").clicked() && !is_zh {
                    is_zh = true;
                    self.draft.general.language = "zh-CN".to_string();
                    *locale = Locale::ZhCn;
                    i18n::set_active_locale(Locale::ZhCn);
                }
                if ui.selectable_label(!is_zh, "English").clicked() && is_zh {
                    self.draft.general.language = "en-US".to_string();
                    *locale = Locale::EnUs;
                    i18n::set_active_locale(Locale::EnUs);
                }
            });
        });

        form_row(ui, t(I18nKey::SetStartupBehavior), |ui| {
            let cur_lbl = match self.draft.general.startup_behavior {
                StartupBehavior::HomeHub => t(I18nKey::SetStartupHome),
                StartupBehavior::ReopenLastProject => t(I18nKey::SetStartupReopen),
            };
            egui::ComboBox::from_id_salt("set_startup_behavior")
                .selected_text(cur_lbl)
                .width(220.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.draft.general.startup_behavior,
                        StartupBehavior::HomeHub,
                        t(I18nKey::SetStartupHome),
                    );
                    ui.selectable_value(
                        &mut self.draft.general.startup_behavior,
                        StartupBehavior::ReopenLastProject,
                        t(I18nKey::SetStartupReopen),
                    );
                });
        });

        hairline_divider(ui);

        form_row(ui, t(I18nKey::SetAutoSave), |ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.draft.general.auto_save_enabled, "");
                if self.draft.general.auto_save_enabled {
                    ui.label(
                        RichText::new(t(I18nKey::SetAutoSaveInterval))
                            .size(LayoutMetrics::CAPTION_SIZE)
                            .color(FluentPalette::TEXT_SECONDARY),
                    );
                    egui::ComboBox::from_id_salt("set_autosave_interval")
                        .selected_text(
                            RichText::new(format!("{} min", self.draft.general.auto_save_interval_minutes))
                                .monospace(),
                        )
                        .width(86.0)
                        .show_ui(ui, |ui| {
                            for mins in [1u32, 3, 5, 10] {
                                ui.selectable_value(
                                    &mut self.draft.general.auto_save_interval_minutes,
                                    mins,
                                    format!("{mins} min"),
                                );
                            }
                        });
                }
            });
        });

        form_row(ui, t(I18nKey::SetAutoBackupDir), |ui| {
            let shown = if self.draft.general.auto_backup_dir.trim().is_empty() {
                &snap.settings_diag.autosave_dir
            } else {
                &self.draft.general.auto_backup_dir
            };
            ui.label(
                RichText::new(shown)
                    .monospace()
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::TEXT_MUTED),
            );
        });

        hairline_divider(ui);

        form_row(ui, t(I18nKey::SetUiDensity), |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.draft.general.ui_density,
                    UiDensity::Compact,
                    t(I18nKey::SetDensityCompact),
                );
                ui.selectable_value(
                    &mut self.draft.general.ui_density,
                    UiDensity::Standard,
                    t(I18nKey::SetDensityStandard),
                );
            });
        });

        form_row(ui, t(I18nKey::SetUiScale), |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Slider::new(&mut self.draft.general.ui_scale_pct, 90..=125).show_value(false));
                ui.label(
                    RichText::new(format!("{}%", self.draft.general.ui_scale_pct))
                        .monospace()
                        .size(LayoutMetrics::BODY_SIZE)
                        .color(FluentPalette::ACCENT_LIGHT),
                );
            });
        });

        form_row(ui, t(I18nKey::SetFontFallback), |ui| {
            ui.label(
                RichText::new(&snap.settings_diag.font_status)
                    .monospace()
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::TEXT_SECONDARY),
            );
        });

        hairline_divider(ui);

        form_row(ui, t(I18nKey::SetRecentMax), |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut self.draft.general.max_recent_projects)
                        .range(5..=30)
                        .speed(0.2),
                );
                ui.add_space(10.0);
                if secondary_button(ui, Some(Icon::Trash), t(I18nKey::SetClearRecent), true)
                    .clicked()
                {
                    let _ = cmd_tx.send(UiCommand::ClearRecentProjects);
                }
            });
        });
    }

    fn render_audio_midi(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
    ) {
        section_heading(ui, t(I18nKey::SetCatAudioMidi));

        form_row(ui, t(I18nKey::SetAudioOutput), |ui| {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("set_audio_out")
                    .selected_text(&self.draft.audio_midi.output_device)
                    .width(210.0)
                    .show_ui(ui, |ui| {
                        let devices: Vec<String> = if snap.settings_diag.audio_output_devices.is_empty()
                        {
                            vec!["System Default".to_string()]
                        } else {
                            snap.settings_diag.audio_output_devices.clone()
                        };
                        for dev in devices {
                            ui.selectable_value(
                                &mut self.draft.audio_midi.output_device,
                                dev.clone(),
                                dev,
                            );
                        }
                    });
                if secondary_button(ui, Some(Icon::Play), t(I18nKey::SetPlayTestTone), true)
                    .clicked()
                {
                    let _ = cmd_tx.send(UiCommand::PlayAudioTestTone);
                }
            });
        });

        form_row(ui, t(I18nKey::SetSampleRate), |ui| {
            egui::ComboBox::from_id_salt("set_sample_rate")
                .selected_text(
                    RichText::new(format!("{} Hz", self.draft.audio_midi.sample_rate_hz)).monospace(),
                )
                .width(140.0)
                .show_ui(ui, |ui| {
                    for sr in [44_100u32, 48_000, 96_000] {
                        ui.selectable_value(
                            &mut self.draft.audio_midi.sample_rate_hz,
                            sr,
                            RichText::new(format!("{sr} Hz")).monospace(),
                        );
                    }
                });
        });

        form_row(ui, t(I18nKey::SetBufferSize), |ui| {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("set_buf_size")
                    .selected_text(
                        RichText::new(format!(
                            "{} samples",
                            self.draft.audio_midi.buffer_size_samples
                        ))
                        .monospace(),
                    )
                    .width(140.0)
                    .show_ui(ui, |ui| {
                        for bs in [128u32, 256, 512, 1024] {
                            ui.selectable_value(
                                &mut self.draft.audio_midi.buffer_size_samples,
                                bs,
                                format!("{bs} samples"),
                            );
                        }
                    });
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "{}: {:.2} ms",
                        t(I18nKey::SetEstLatency),
                        self.draft.audio_midi.estimated_latency_ms()
                    ))
                    .monospace()
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::ACCENT_LIGHT),
                );
            });
        });

        hairline_divider(ui);

        form_row(ui, t(I18nKey::SetMidiInput), |ui| {
            let sel_label = self
                .draft
                .audio_midi
                .midi_input_device
                .and_then(|idx| {
                    snap.midi_devices
                        .iter()
                        .find(|d| d.device_index == idx)
                        .map(|d| d.name.clone())
                })
                .unwrap_or_else(|| t(I18nKey::MidiInNone).to_string());
            egui::ComboBox::from_id_salt("set_midi_in")
                .selected_text(sel_label)
                .width(240.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.draft.audio_midi.midi_input_device,
                        None,
                        t(I18nKey::MidiInNone),
                    );
                    for dev in &snap.midi_devices {
                        ui.selectable_value(
                            &mut self.draft.audio_midi.midi_input_device,
                            Some(dev.device_index),
                            &dev.name,
                        );
                    }
                });
        });

        form_row(ui, t(I18nKey::SetMetronomeVol), |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::Slider::new(&mut self.draft.audio_midi.metronome_default_gain, 0.0..=1.0)
                        .show_value(false),
                );
                ui.label(
                    RichText::new(format!(
                        "{:.0}%",
                        self.draft.audio_midi.metronome_default_gain * 100.0
                    ))
                    .monospace()
                    .size(LayoutMetrics::BODY_SIZE)
                    .color(FluentPalette::TEXT_PRIMARY),
                );
            });
        });

        form_row(ui, t(I18nKey::SetDefaultSf2), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.draft.audio_midi.default_soundfont_path)
                    .hint_text("C:\\SoundFonts\\GeneralUser.sf2")
                    .desired_width(ui.available_width().max(180.0)),
            );
        });

        hairline_divider(ui);

        form_row(ui, t(I18nKey::SetVst3Paths), |ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 90.0).max(140.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.vst3_path_draft)
                            .hint_text(r"C:\Program Files\Common Files\VST3")
                            .desired_width(w),
                    );
                    if secondary_button(ui, Some(Icon::Plus), t(I18nKey::SetAddPath), true).clicked()
                        && !self.vst3_path_draft.trim().is_empty()
                    {
                        let p = self.vst3_path_draft.trim().to_string();
                        if !self.draft.audio_midi.vst3_search_paths.contains(&p) {
                            self.draft.audio_midi.vst3_search_paths.push(p);
                        }
                        self.vst3_path_draft.clear();
                    }
                });
                let mut remove_idx = None;
                for (idx, p) in self.draft.audio_midi.vst3_search_paths.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(p)
                                .monospace()
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::TEXT_SECONDARY),
                        );
                        if ghost_icon_button(ui, Icon::Trash, false, true, t(I18nKey::Remove))
                            .clicked()
                        {
                            remove_idx = Some(idx);
                        }
                    });
                }
                if let Some(i) = remove_idx {
                    self.draft.audio_midi.vst3_search_paths.remove(i);
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if secondary_button(ui, None, t(I18nKey::ScanVst3), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::ScanVst3Plugins);
                    }
                    ui.label(
                        RichText::new(format!(
                            "{}: {}",
                            t(I18nKey::SetVst3Detected),
                            snap.vst3_plugins.len()
                        ))
                        .monospace()
                        .size(LayoutMetrics::CAPTION_SIZE)
                        .color(FluentPalette::CLIP_AUDIO_ACCENT),
                    );
                });
            });
        });
    }

    fn render_performance(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
    ) {
        section_heading(ui, t(I18nKey::SetCatPerformance));

        form_row(ui, t(I18nKey::SetHwDecode), |ui| {
            ui.checkbox(
                &mut self.draft.performance.hardware_decode_enabled,
                "D3D11VA / NVDEC / VideoToolbox / VAAPI",
            );
        });

        form_row(ui, t(I18nKey::SetVramBudget), |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::Slider::new(&mut self.draft.performance.vram_budget_mb, 256..=4096)
                        .step_by(64.0)
                        .show_value(false),
                );
                ui.label(
                    RichText::new(format!("{} MB", self.draft.performance.vram_budget_mb))
                        .monospace()
                        .size(LayoutMetrics::BODY_SIZE)
                        .color(FluentPalette::ACCENT_LIGHT),
                );
            });
        });

        form_row(ui, t(I18nKey::SetDecodeLru), |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut self.draft.performance.decode_lru_frames)
                        .range(16..=512)
                        .speed(2.0),
                );
                ui.label(
                    RichText::new(t(I18nKey::SetFramesUnit))
                        .monospace()
                        .size(LayoutMetrics::CAPTION_SIZE)
                        .color(FluentPalette::TEXT_MUTED),
                );
            });
        });

        hairline_divider(ui);

        form_row(ui, t(I18nKey::SetProxyDefaultRes), |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.draft.performance.default_proxy_resolution,
                    ProxyResolution::Quarter,
                    t(I18nKey::SetProxyQuarter),
                );
                ui.selectable_value(
                    &mut self.draft.performance.default_proxy_resolution,
                    ProxyResolution::Half,
                    t(I18nKey::SetProxyHalf),
                );
            });
        });

        form_row(ui, t(I18nKey::SetProxyAutoPrompt4k), |ui| {
            ui.checkbox(&mut self.draft.performance.auto_prompt_proxy_4k, "");
        });

        hairline_divider(ui);

        form_row(ui, t(I18nKey::SetMediaCacheDir), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.draft.performance.media_cache_dir)
                    .hint_text("Default: <Project>/.media_cache")
                    .desired_width(ui.available_width().max(180.0)),
            );
        });
        form_row(ui, t(I18nKey::SetProxyCacheDir), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.draft.performance.proxy_cache_dir)
                    .hint_text("Default: <Project>/.proxies")
                    .desired_width(ui.available_width().max(180.0)),
            );
        });
        form_row(ui, t(I18nKey::SetGenMediaDir), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.draft.performance.generated_media_dir)
                    .hint_text("Default: <Project>/generated_media")
                    .desired_width(ui.available_width().max(180.0)),
            );
        });
        form_row(ui, t(I18nKey::SetModelsDir), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.draft.performance.local_models_dir)
                    .hint_text("Default: <Project>/.model_cache")
                    .desired_width(ui.available_width().max(180.0)),
            );
        });

        form_row(ui, t(I18nKey::SetCacheUsage), |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format_bytes_compact(snap.settings_diag.cache_size_bytes))
                        .monospace()
                        .size(LayoutMetrics::BODY_SIZE)
                        .color(FluentPalette::TEXT_PRIMARY),
                );
                ui.add_space(10.0);
                if self.confirm_clear_cache {
                    if primary_cta_button(
                        ui,
                        Some(Icon::Trash),
                        t(I18nKey::SetConfirmClearCache),
                        true,
                        false,
                    )
                    .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::ClearMediaCache);
                        self.confirm_clear_cache = false;
                    }
                    if secondary_button(ui, None, t(I18nKey::Cancel), true).clicked() {
                        self.confirm_clear_cache = false;
                    }
                } else if secondary_button(ui, Some(Icon::Trash), t(I18nKey::SetClearCache), true)
                    .clicked()
                {
                    self.confirm_clear_cache = true;
                }
            });
        });
    }

    fn render_ai_plugins(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
    ) {
        section_heading(ui, t(I18nKey::SetCatAiPlugins));

        ui.label(
            RichText::new(t(I18nKey::SetKeyringNotice))
                .size(LayoutMetrics::CAPTION_SIZE)
                .color(FluentPalette::CLIP_AUDIO_ACCENT),
        );
        ui.add_space(4.0);

        let card_w = (ui.available_width() - 12.0).max(340.0);
        let inner_w = (card_w - 20.0).max(300.0);

        for plugin in &snap.plugins {
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER2)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(card_w);
                    ui.set_max_width(card_w);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&plugin.name)
                                .strong()
                                .size(LayoutMetrics::BODY_SIZE)
                                .color(FluentPalette::TEXT_PRIMARY),
                        );
                        inline_pill_badge(
                            ui,
                            if plugin.has_api_key {
                                t(I18nKey::Configured)
                            } else {
                                t(I18nKey::NotSet)
                            },
                            if plugin.has_api_key {
                                FluentPalette::CLIP_AUDIO_ACCENT
                            } else {
                                FluentPalette::CLIP_AI_PENDING_ACCENT
                            },
                        );
                        if let Some((ok, msg)) = snap.settings_diag.plugin_test_results.get(&plugin.id)
                        {
                            let dot_col = if *ok {
                                FluentPalette::CLIP_AUDIO_ACCENT
                            } else {
                                FluentPalette::CLIP_AI_FAILED_ACCENT
                            };
                            let (dot_r, _) =
                                ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot_r.center(), 4.0, dot_col);
                            ui.label(
                                RichText::new(msg)
                                    .size(LayoutMetrics::CAPTION_SIZE)
                                    .color(dot_col),
                            );
                        }
                    });
                    ui.add_space(4.0);

                    // Non-secret base_url override (stored in AppSettings)
                    let base_url = self
                        .draft
                        .ai_plugins
                        .custom_base_urls
                        .entry(plugin.id.clone())
                        .or_default();
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(68.0, 22.0),
                            Layout::right_to_left(Align::Center),
                            |ui| {
                                ui.label(
                                    RichText::new(t(I18nKey::SetBaseUrlLabel))
                                        .size(LayoutMetrics::CAPTION_SIZE)
                                        .color(FluentPalette::TEXT_SECONDARY),
                                );
                            },
                        );
                        ui.add(
                            egui::TextEdit::singleline(base_url)
                                .hint_text(&plugin.default_base_url)
                                .desired_width((inner_w - 76.0).max(160.0)),
                        );
                    });

                    // Transient API key input (sent directly to OS keyring, NEVER stored in AppSettings)
                    let key_draft = self.ai_key_drafts.entry(plugin.id.clone()).or_default();
                    ui.horizontal(|ui| {
                        let edit_w = (inner_w - 236.0).max(120.0);
                        ui.add(
                            egui::TextEdit::singleline(key_draft)
                                .password(true)
                                .hint_text(t(I18nKey::KeyHint))
                                .desired_width(edit_w),
                        );
                        if secondary_button(
                            ui,
                            Some(Icon::Key),
                            t(I18nKey::SaveKey),
                            !key_draft.trim().is_empty(),
                        )
                        .clicked()
                        {
                            let _ = cmd_tx.send(UiCommand::SavePluginApiKey {
                                plugin_id: plugin.id.clone(),
                                api_key: key_draft.trim().to_string(),
                            });
                            key_draft.clear();
                        }
                        if secondary_button(ui, None, t(I18nKey::SetTestConn), true).clicked() {
                            let ov = self
                                .draft
                                .ai_plugins
                                .custom_base_urls
                                .get(&plugin.id)
                                .filter(|s| !s.trim().is_empty())
                                .cloned();
                            let _ = cmd_tx.send(UiCommand::TestPluginConnection {
                                plugin_id: plugin.id.clone(),
                                base_url_override: ov,
                            });
                        }
                        if secondary_button(
                            ui,
                            Some(Icon::Trash),
                            t(I18nKey::DeleteKey),
                            plugin.has_api_key,
                        )
                        .clicked()
                        {
                            let _ = cmd_tx.send(UiCommand::DeletePluginApiKey {
                                plugin_id: plugin.id.clone(),
                            });
                        }
                    });
                });
            ui.add_space(6.0);
        }

        hairline_divider(ui);
        ui.label(
            RichText::new(t(I18nKey::LocalModels))
                .strong()
                .size(LayoutMetrics::BODY_SIZE)
                .color(FluentPalette::TEXT_PRIMARY),
        );
        for m in &snap.models {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{} (~{} MB)", m.name, m.approx_size_mb))
                        .monospace()
                        .size(LayoutMetrics::CAPTION_SIZE)
                        .color(FluentPalette::TEXT_SECONDARY),
                );
                inline_pill_badge(
                    ui,
                    if m.installed {
                        t(I18nKey::Installed)
                    } else {
                        t(I18nKey::NotSet)
                    },
                    if m.installed {
                        FluentPalette::CLIP_AUDIO_ACCENT
                    } else {
                        FluentPalette::TEXT_MUTED
                    },
                );
            });
        }
    }

    fn render_export(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
    ) {
        section_heading(ui, t(I18nKey::SetCatExport));

        form_row(ui, t(I18nKey::SetDefaultExportDir), |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.draft.export.default_export_dir)
                        .hint_text("Default: <Project>/encoder_output")
                        .desired_width((ui.available_width() - 70.0).max(140.0)),
                );
                if secondary_button(
                    ui,
                    Some(Icon::Folder),
                    t(I18nKey::SetOpenDir),
                    !self.draft.export.default_export_dir.trim().is_empty(),
                )
                .clicked()
                {
                    let _ = cmd_tx.send(UiCommand::OpenDirectoryPath(
                        self.draft.export.default_export_dir.trim().into(),
                    ));
                }
            });
        });

        form_row(ui, t(I18nKey::SetNamingPolicy), |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.draft.export.naming_conflict_policy,
                    NamingConflictPolicy::AutoNumber,
                    t(I18nKey::SetNamingAutoNum),
                );
                ui.selectable_value(
                    &mut self.draft.export.naming_conflict_policy,
                    NamingConflictPolicy::AskBeforeOverwrite,
                    t(I18nKey::SetNamingAsk),
                );
            });
        });

        form_row(ui, t(I18nKey::SetMaxConcurrent), |ui| {
            egui::ComboBox::from_id_salt("set_enc_concurrency")
                .selected_text(
                    RichText::new(format!("{}x", self.draft.export.max_concurrent_jobs)).monospace(),
                )
                .width(100.0)
                .show_ui(ui, |ui| {
                    for n in 1..=4u32 {
                        ui.selectable_value(
                            &mut self.draft.export.max_concurrent_jobs,
                            n,
                            format!("{n} {}", t(I18nKey::SetWorkersUnit)),
                        );
                    }
                });
        });

        form_row(ui, t(I18nKey::SetWatchEnableAll), |ui| {
            ui.horizontal(|ui| {
                if ui
                    .checkbox(
                        &mut self.draft.export.watch_folders_enabled,
                        format!("({} {})", snap.encoder_watch_folders.len(), t(I18nKey::SetActiveCount)),
                    )
                    .changed()
                {
                    let _ = cmd_tx.send(UiCommand::ToggleAllWatchFolders(
                        self.draft.export.watch_folders_enabled,
                    ));
                }
                if secondary_button(ui, Some(Icon::Encoder), t(I18nKey::SetManageWatch), true)
                    .clicked()
                {
                    let _ = cmd_tx.send(UiCommand::SwitchWorkspace(WorkspaceMode::Encoder));
                    self.open = false;
                }
            });
        });

        hairline_divider(ui);

        ui.label(
            RichText::new(t(I18nKey::SetEncoderCaps))
                .strong()
                .size(LayoutMetrics::BODY_SIZE)
                .color(FluentPalette::TEXT_PRIMARY),
        );
        ui.label(
            RichText::new(&snap.encoder_hw_summary)
                .monospace()
                .size(LayoutMetrics::CAPTION_SIZE)
                .color(FluentPalette::TEXT_MUTED),
        );
        ui.add_space(4.0);

        ui.horizontal_wrapped(|ui| {
            for cap in snap.settings_diag.encoder_codecs.iter().filter(|c| c.available) {
                let tag = if cap.is_hardware {
                    format!("HW · {}", cap.codec_name)
                } else {
                    format!("SW · {}", cap.codec_name)
                };
                let col = if cap.is_hardware {
                    FluentPalette::CLIP_AUDIO_ACCENT
                } else {
                    FluentPalette::TEXT_SECONDARY
                };
                inline_pill_badge(ui, &tag, col);
            }
        });
    }

    fn render_shortcuts(&mut self, ui: &mut Ui) {
        section_heading(ui, t(I18nKey::SetCatShortcuts));

        ui.horizontal(|ui| {
            let w = (ui.available_width() - 140.0).max(160.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.shortcut_search)
                    .hint_text(t(I18nKey::SetSearchShortcuts))
                    .desired_width(w),
            );
            if secondary_button(ui, None, t(I18nKey::SetResetShortcuts), true).clicked() {
                self.draft.shortcuts.reset_defaults();
                self.recording_shortcut_id = None;
            }
        });

        let conflicts = self.draft.shortcuts.detect_conflicts();
        let conflict_ids: HashSet<String> = conflicts
            .iter()
            .flat_map(|(a, b, _)| [a.clone(), b.clone()])
            .collect();
        if !conflicts.is_empty() {
            inline_pill_badge(
                ui,
                t(I18nKey::SetConflictWarn),
                FluentPalette::CLIP_AI_FAILED_ACCENT,
            );
        }

        let q = self.shortcut_search.trim().to_ascii_lowercase();
        for (cat, cat_key) in [
            (ShortcutCategory::Playback, I18nKey::SetScCatPlayback),
            (ShortcutCategory::Timeline, I18nKey::SetScCatTimeline),
            (ShortcutCategory::AudioMidi, I18nKey::SetScCatAudioMidi),
            (ShortcutCategory::Picture, I18nKey::SetScCatPicture),
            (ShortcutCategory::Global, I18nKey::SetScCatGlobal),
        ] {
            let matching_indices: Vec<usize> = self
                .draft
                .shortcuts
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    if e.category != cat {
                        return false;
                    }
                    if q.is_empty() {
                        return true;
                    }
                    let label = shortcut_action_label(&e.id).to_ascii_lowercase();
                    label.contains(&q)
                        || e.id.to_ascii_lowercase().contains(&q)
                        || e.chord.to_ascii_lowercase().contains(&q)
                })
                .map(|(i, _)| i)
                .collect();
            if matching_indices.is_empty() {
                continue;
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new(t(cat_key))
                    .size(LayoutMetrics::PANEL_TITLE_SIZE)
                    .strong()
                    .color(FluentPalette::TEXT_SECONDARY),
            );
            for idx in matching_indices {
                let entry_id = self.draft.shortcuts.entries[idx].id.clone();
                let chord = self.draft.shortcuts.entries[idx].chord.clone();
                let is_conflict = conflict_ids.contains(&entry_id);
                let is_recording = self.recording_shortcut_id.as_deref() == Some(entry_id.as_str());

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(shortcut_action_label(&entry_id))
                            .size(LayoutMetrics::BODY_SIZE)
                            .color(if is_conflict {
                                FluentPalette::CLIP_AI_FAILED_ACCENT
                            } else {
                                FluentPalette::TEXT_PRIMARY
                            }),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let btn_text = if is_recording {
                            t(I18nKey::SetPressKeys)
                        } else {
                            t(I18nKey::SetRecordKey)
                        };
                        if secondary_button(ui, None, btn_text, true).clicked() {
                            if is_recording {
                                self.recording_shortcut_id = None;
                            } else {
                                self.recording_shortcut_id = Some(entry_id.clone());
                            }
                        }
                        inline_pill_badge(
                            ui,
                            &chord,
                            if is_conflict {
                                FluentPalette::CLIP_AI_FAILED_ACCENT
                            } else {
                                FluentPalette::ACCENT_LIGHT
                            },
                        );
                    });
                });
            }
        }
    }

    fn render_about(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
    ) {
        section_heading(ui, t(I18nKey::SetCatAbout));

        let (maj, min, pat) = snap.engine_version;
        form_row(ui, t(I18nKey::SetAppVersion), |ui| {
            ui.label(
                RichText::new(format!("EditorHub v{maj}.{min}.{pat}"))
                    .monospace()
                    .strong()
                    .color(FluentPalette::TEXT_PRIMARY),
            );
        });
        form_row(ui, t(I18nKey::SetEngineVersion), |ui| {
            ui.label(
                RichText::new(format!("nle_engine C++20 v{maj}.{min}.{pat} (Pure C11 ABI)"))
                    .monospace()
                    .color(FluentPalette::ACCENT_LIGHT),
            );
        });
        form_row(ui, t(I18nKey::SetFeaturesCompiled), |ui| {
            ui.horizontal_wrapped(|ui| {
                for (name, on) in [
                    ("FFmpeg LGPL", snap.ffmpeg_enabled),
                    ("miniaudio", snap.settings_diag.miniaudio_enabled),
                    ("MIDI / TSF", snap.tsf_enabled),
                    ("PocketFFT", snap.pocketfft_enabled),
                    ("ONNX", snap.onnx_enabled),
                    ("Whisper", snap.whisper_enabled),
                    ("VST3", !snap.vst3_plugins.is_empty()),
                ] {
                    inline_pill_badge(
                        ui,
                        if on { name } else { name },
                        if on {
                            FluentPalette::CLIP_AUDIO_ACCENT
                        } else {
                            FluentPalette::TEXT_MUTED
                        },
                    );
                }
            });
        });
        form_row(ui, t(I18nKey::SetBundleBudget), |ui| {
            ui.label(
                RichText::new(&snap.settings_diag.bundle_budget_note)
                    .monospace()
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::CLIP_AUDIO_ACCENT),
            );
        });

        hairline_divider(ui);

        ui.horizontal(|ui| {
            if secondary_button(ui, Some(Icon::Folder), t(I18nKey::SetOpenConfigDir), true)
                .clicked()
            {
                let _ = cmd_tx.send(UiCommand::OpenConfigDirectory);
            }
            if secondary_button(ui, None, t(I18nKey::SetCopyDiag), true).clicked() {
                let diag = format!(
                    "EditorHub v{maj}.{min}.{pat}\nC++20 Engine: v{maj}.{min}.{pat}\nFFmpeg: {}\nminiaudio: {}\nTSF: {}\nPocketFFT: {}\nONNX: {}\nWhisper: {}\nEncoder: {}\nConfigDir: {}\nCacheBytes: {}\n",
                    snap.ffmpeg_enabled,
                    snap.settings_diag.miniaudio_enabled,
                    snap.tsf_enabled,
                    snap.pocketfft_enabled,
                    snap.onnx_enabled,
                    snap.whisper_enabled,
                    snap.encoder_hw_summary,
                    snap.settings_diag.config_dir,
                    snap.settings_diag.cache_size_bytes,
                );
                ctx.copy_text(diag);
                self.copied_diag_feedback = true;
            }
            if self.copied_diag_feedback {
                ui.label(
                    RichText::new(t(I18nKey::SetCopiedDiag))
                        .size(LayoutMetrics::CAPTION_SIZE)
                        .color(FluentPalette::CLIP_AUDIO_ACCENT),
                );
            }
        });
    }
}

fn section_heading(ui: &mut Ui, title: &str) {
    ui.label(
        RichText::new(title)
            .size(15.0)
            .strong()
            .color(FluentPalette::TEXT_PRIMARY),
    );
    ui.add_space(4.0);
}

fn draw_exact_hairline(ui: &mut Ui, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, FluentPalette::STROKE_SUBTLE);
}

/// Strictly aligned form row: right-aligned 136px short label + left-aligned control.
fn form_row(ui: &mut Ui, label: &str, add_control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(LABEL_COL_W, LayoutMetrics::CONTROL_HEIGHT),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.label(
                    RichText::new(label)
                        .size(LayoutMetrics::BODY_SIZE)
                        .color(FluentPalette::TEXT_SECONDARY),
                );
            },
        );
        ui.add_space(8.0);
        ui.vertical(|ui| {
            add_control(ui);
        });
    });
}

fn format_bytes_compact(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GiB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn shortcut_action_label(id: &str) -> &'static str {
    match id {
        "playback.toggle" => t(I18nKey::ScPlay),
        "playback.step_back" => t(I18nKey::StepBack),
        "playback.step_forward" => t(I18nKey::StepForward),
        "timeline.select" => t(I18nKey::ScSelect),
        "timeline.razor" => t(I18nKey::ScRazor),
        "timeline.ripple" => t(I18nKey::ScRipple),
        "timeline.roll" => t(I18nKey::ScRoll),
        "timeline.slip" => t(I18nKey::ScSlip),
        "timeline.slide" => t(I18nKey::ScSlide),
        "timeline.snap" => t(I18nKey::ScSnap),
        "timeline.delete" => t(I18nKey::ScDelete),
        "audio.metronome" => t(I18nKey::Metronome),
        "audio.piano_roll" => t(I18nKey::PianoRoll),
        "picture.brush" => t(I18nKey::Brush),
        "picture.eraser" => t(I18nKey::Eraser),
        "global.undo" => t(I18nKey::Undo),
        "global.redo" => t(I18nKey::Redo),
        "global.save" => t(I18nKey::ScSave),
        "global.settings" => t(I18nKey::SettingsTitle),
        "global.home" => t(I18nKey::ScHome),
        "global.ws_video" => t(I18nKey::Video),
        "global.ws_audio" => t(I18nKey::Audio),
        "global.ws_picture" => t(I18nKey::Picture),
        "global.ws_encoder" => t(I18nKey::Encoder),
        "global.send_encoder" => t(I18nKey::ScSendEncoder),
        _ => "Action",
    }
}

fn capture_pressed_chord(ctx: &egui::Context) -> Option<String> {
    ctx.input(|i| {
        for ev in &i.events {
            if let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = ev
            {
                if *key == Key::Escape {
                    return None;
                }
                let mut parts: Vec<&str> = Vec::new();
                if modifiers.ctrl || modifiers.command {
                    parts.push("Ctrl");
                }
                if modifiers.shift {
                    parts.push("Shift");
                }
                if modifiers.alt {
                    parts.push("Alt");
                }
                let key_name = match key {
                    Key::Space => "Space",
                    Key::ArrowLeft => "Left",
                    Key::ArrowRight => "Right",
                    Key::ArrowUp => "Up",
                    Key::ArrowDown => "Down",
                    Key::Delete => "Delete",
                    Key::Backspace => "Backspace",
                    Key::Comma => ",",
                    Key::Period => ".",
                    _ => key.name(),
                };
                parts.push(key_name);
                return Some(parts.join("+"));
            }
        }
        None
    })
}

/// Ensures `ShortcutMap` default bindings exist without unused-import warnings.
pub fn default_shortcut_count() -> usize {
    ShortcutMap::default_bindings().len()
}
