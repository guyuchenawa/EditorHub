//! Dedicated Home Hub launch screen for EditorHub (Pro Desktop Solid Dark).
//!
//! Strictly opaque neutral luminance ladder (`#111113` -> `#19191C` -> `#242428`) with
//! restrained 1px hairline borders, unified 1.5px vector icons, and zero double-borders.

use std::path::PathBuf;

use crossbeam_channel::Sender;
use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Layout, RichText, Sense, Stroke, StrokeKind, Ui,
    Vec2,
};
use nle_core::{route_file_extension, FileDropRoute, WorkspaceMode};

use crate::commands::{UiCommand, UiSnapshot, WorkspacePreset};
use crate::i18n::{self, t, Key as I18nKey, Locale};
use crate::icons::{draw_icon, Icon};
use crate::theme::{FluentPalette, LayoutMetrics};
use crate::widgets::{
    ghost_icon_button, ghost_icon_text_button, hairline_divider, handle_frameless_window_chrome,
    inline_pill_badge, panel_section_header, primary_cta_button, secondary_button,
    window_chrome_controls,
};

pub struct HomeHubState {
    video_preset_idx: usize,
    audio_preset_idx: usize,
    picture_preset_idx: usize,

    // Modal state for AI API Key Settings & Path Import/Open
    show_ai_settings_modal: bool,
    selected_plugin_idx: usize,
    api_key_draft: String,

    show_open_path_modal: Option<OpenPathKind>,
    path_input_draft: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenPathKind {
    Project,
    Video,
    Audio,
    Picture,
}

impl Default for HomeHubState {
    fn default() -> Self {
        Self {
            video_preset_idx: 0,
            audio_preset_idx: 0,
            picture_preset_idx: 0,
            show_ai_settings_modal: false,
            selected_plugin_idx: 0,
            api_key_draft: String::new(),
            show_open_path_modal: None,
            path_input_draft: String::new(),
        }
    }
}

impl HomeHubState {
    pub fn video_presets() -> [WorkspacePreset; 4] {
        [
            WorkspacePreset::Video {
                width: 1920,
                height: 1080,
                fps: 30,
                label: "1080p 30fps".into(),
            },
            WorkspacePreset::Video {
                width: 1920,
                height: 1080,
                fps: 60,
                label: "1080p 60fps".into(),
            },
            WorkspacePreset::Video {
                width: 3840,
                height: 2160,
                fps: 30,
                label: "4K 30fps".into(),
            },
            WorkspacePreset::Video {
                width: 1080,
                height: 1920,
                fps: 30,
                label: "Vertical 9:16".into(),
            },
        ]
    }

    pub fn audio_presets() -> [WorkspacePreset; 3] {
        [
            WorkspacePreset::Audio {
                sample_rate: 48_000,
                bpm: 120.0,
                focus_midi: false,
                focus_denoise: false,
                label: "48kHz Stereo · 120 BPM".into(),
            },
            WorkspacePreset::Audio {
                sample_rate: 48_000,
                bpm: 120.0,
                focus_midi: false,
                focus_denoise: true,
                label: "Podcast Voice Denoise".into(),
            },
            WorkspacePreset::Audio {
                sample_rate: 48_000,
                bpm: 128.0,
                focus_midi: true,
                focus_denoise: false,
                label: "MIDI Composition · 128 BPM".into(),
            },
        ]
    }

    pub fn picture_presets() -> [WorkspacePreset; 3] {
        [
            WorkspacePreset::Picture {
                width: 1920,
                height: 1080,
                label: "1920 × 1080".into(),
            },
            WorkspacePreset::Picture {
                width: 3840,
                height: 2160,
                label: "3840 × 2160 (4K)".into(),
            },
            WorkspacePreset::Picture {
                width: 1080,
                height: 1080,
                label: "1080 × 1080 (Square)".into(),
            },
        ]
    }

    fn selected_video_preset(&self) -> WorkspacePreset {
        let all = Self::video_presets();
        all[self.video_preset_idx.min(all.len() - 1)].clone()
    }

    fn selected_audio_preset(&self) -> WorkspacePreset {
        let all = Self::audio_presets();
        all[self.audio_preset_idx.min(all.len() - 1)].clone()
    }

    fn selected_picture_preset(&self) -> WorkspacePreset {
        let all = Self::picture_presets();
        all[self.picture_preset_idx.min(all.len() - 1)].clone()
    }

    /// Renders the full Home Hub screen (`< 8ms/frame`, zero I/O).
    pub fn render(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
        locale: &mut Locale,
        open_settings_requested: &mut bool,
    ) {
        self.handle_file_drop(ctx, cmd_tx);

        // 1. Fixed-height Unified Frameless Top Header Bar (42px, single hairline bottom edge)
        let top_bar_resp = egui::TopBottomPanel::top("home_hub_top_bar")
            .exact_height(42.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin {
                        left: 16,
                        right: 6,
                        top: 0,
                        bottom: 0,
                    }),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new("EditorHub")
                            .strong()
                            .size(15.5)
                            .color(FluentPalette::TEXT_PRIMARY),
                    );
                    let (maj, min, pat) = snap.engine_version;
                    inline_pill_badge(
                        ui,
                        &format!("v{maj}.{min}.{pat}"),
                        FluentPalette::TEXT_SECONDARY,
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        window_chrome_controls(ui);
                        ui.add_space(6.0);
                        if ghost_icon_button(
                            ui,
                            Icon::Settings,
                            false,
                            true,
                            t(I18nKey::SettingsTip),
                        )
                        .clicked()
                        {
                            *open_settings_requested = true;
                        }
                        ui.add_space(4.0);
                        let _ = i18n::locale_toggle(ui, locale);
                        ui.add_space(8.0);
                        if ghost_icon_text_button(
                            ui,
                            Icon::Key,
                            t(I18nKey::AiPlugins),
                            self.show_ai_settings_modal,
                            t(I18nKey::AiKeyTip),
                        )
                        .clicked()
                        {
                            self.show_ai_settings_modal = true;
                        }
                        if ghost_icon_text_button(
                            ui,
                            Icon::Folder,
                            t(I18nKey::OpenProject),
                            false,
                            t(I18nKey::OpenProjectTip),
                        )
                        .clicked()
                        {
                            self.show_open_path_modal = Some(OpenPathKind::Project);
                            self.path_input_draft.clear();
                        }
                    });
                });
            });
        handle_frameless_window_chrome(ctx, top_bar_resp.response.rect);

        // 2. Central Home Hub Body
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(FluentPalette::CANVAS_BG)
                    .inner_margin(egui::Margin::symmetric(28, 24)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    // Page Title + Drag & Drop hint
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(t(I18nKey::ChooseWorkspace))
                                .font(FontId::proportional(LayoutMetrics::PAGE_TITLE_SIZE))
                                .strong()
                                .color(FluentPalette::TEXT_PRIMARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(t(I18nKey::DropAnywhere))
                                    .size(LayoutMetrics::CAPTION_SIZE)
                                    .color(FluentPalette::TEXT_MUTED),
                            );
                        });
                    });

                    // Hovering files drop banner (crisp 1px accent outline, zero glass)
                    let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
                    if hovering_files {
                        ui.add_space(8.0);
                        Frame::new()
                            .fill(FluentPalette::SURFACE_LAYER2)
                            .stroke(Stroke::new(1.0_f32, FluentPalette::ACCENT_PRIMARY))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(t(I18nKey::ReleaseRoute))
                                        .size(LayoutMetrics::BODY_SIZE)
                                        .color(FluentPalette::ACCENT_LIGHT),
                                );
                            });
                    }

                    ui.add_space(16.0);

                    // Four equal-width mode entry cards (Video / Audio / Picture / Encoder)
                    let avail_w = ui.available_width().max(760.0);
                    let gap = 14.0_f32;
                    let card_w = ((avail_w - gap * 3.0) / 4.0).max(175.0);

                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        self.render_video_card(ui, card_w, cmd_tx);
                        self.render_audio_card(ui, card_w, cmd_tx);
                        self.render_picture_card(ui, card_w, cmd_tx);
                        self.render_encoder_card(ui, card_w, snap, cmd_tx);
                    });

                    ui.add_space(20.0);
                    hairline_divider(ui);
                    ui.add_space(12.0);

                    // 3. Bottom Recent Projects section
                    self.render_recent_projects(ui, snap, cmd_tx);
                });
            });

        self.render_ai_settings_modal(ctx, snap, cmd_tx);
        self.render_open_path_modal(ctx, cmd_tx);
    }

    fn handle_file_drop(&self, ctx: &egui::Context, cmd_tx: &Sender<UiCommand>) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            if let Some(path) = file.path {
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                match route_file_extension(ext) {
                    Some(FileDropRoute::Project) => {
                        let _ = cmd_tx.send(UiCommand::OpenProjectFile(path));
                    }
                    Some(FileDropRoute::Workspace(_)) => {
                        let _ = cmd_tx.send(UiCommand::OpenFileInWorkspace(path));
                    }
                    None => {}
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_mode_card(
        ui: &mut Ui,
        id_salt: &str,
        width: f32,
        accent: Color32,
        icon: Icon,
        badge: &str,
        title: &str,
        subtitle: &str,
        body: impl FnOnce(&mut Ui),
        on_card_click: impl FnOnce(),
    ) {
        let card_id = ui.make_persistent_id(id_salt);
        let hovered = ui.ctx().data(|d| d.get_temp::<bool>(card_id).unwrap_or(false));

        let frame = Frame::new()
            .fill(if hovered {
                Color32::from_rgb(30, 30, 35)
            } else {
                FluentPalette::SURFACE_LAYER1
            })
            .stroke(Stroke::new(
                1.0_f32,
                if hovered {
                    FluentPalette::STROKE_STRONG
                } else {
                    FluentPalette::STROKE_SUBTLE
                },
            ))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(16));

        let resp = ui
            .allocate_ui_with_layout(
                Vec2::new(width, 224.0),
                Layout::top_down(Align::Min),
                |ui| {
                    frame
                        .show(ui, |ui| {
                            ui.set_min_width(width - 34.0);
                            ui.set_min_height(190.0);

                            // Unified 1.5px vector icon inside borderless neutral tile + title
                            ui.horizontal(|ui| {
                                let (icon_rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                                ui.painter().rect_filled(
                                    icon_rect,
                                    CornerRadius::same(6),
                                    FluentPalette::SURFACE_LAYER2,
                                );
                                draw_icon(ui.painter(), icon_rect.shrink(8.0), icon, accent);

                                ui.add_space(4.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.label(
                                        RichText::new(title)
                                            .strong()
                                            .size(15.5)
                                            .color(FluentPalette::TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        RichText::new(badge)
                                            .monospace()
                                            .size(10.5)
                                            .color(accent),
                                    );
                                });
                            });

                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(subtitle)
                                    .size(LayoutMetrics::BODY_SIZE)
                                    .color(FluentPalette::TEXT_SECONDARY),
                            );
                            ui.add_space(12.0);
                            body(ui);
                        })
                        .response
                },
            )
            .inner;

        let click_resp = ui.interact(resp.rect, card_id, Sense::click());
        let is_hov = resp.hovered() || click_resp.hovered();
        ui.ctx().data_mut(|d| d.insert_temp(card_id, is_hov));
        if click_resp.clicked() {
            on_card_click();
        }
    }

    fn render_video_card(&mut self, ui: &mut Ui, width: f32, cmd_tx: &Sender<UiCommand>) {
        let presets = Self::video_presets();
        let mut idx = self.video_preset_idx.min(presets.len() - 1);
        let preset_now = self.selected_video_preset();
        let mut open_import = false;

        Self::render_mode_card(
            ui,
            "home_card_video",
            width,
            FluentPalette::ACCENT_LIGHT,
            Icon::Video,
            t(I18nKey::TimelineNle),
            t(I18nKey::Video),
            t(I18nKey::VideoBlurb),
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(I18nKey::Preset))
                            .size(LayoutMetrics::PANEL_TITLE_SIZE)
                            .color(FluentPalette::TEXT_MUTED),
                    );
                    let cur_label = preset_label(&presets[idx]);
                    egui::ComboBox::from_id_salt("home_video_preset")
                        .selected_text(cur_label)
                        .width(208.0)
                        .show_ui(ui, |ui| {
                            for (i, p) in presets.iter().enumerate() {
                                ui.selectable_value(&mut idx, i, preset_label(p));
                            }
                        });
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    // Single primary accent CTA on Home Hub
                    if primary_cta_button(ui, None, t(I18nKey::NewVideoProject), true, false).clicked() {
                        let _ = cmd_tx.send(UiCommand::EnterWorkspace {
                            mode: WorkspaceMode::Video,
                            preset: Some(presets[idx].clone()),
                        });
                    }
                    if secondary_button(ui, Some(Icon::Import), t(I18nKey::Import), true).clicked() {
                        open_import = true;
                    }
                });
            },
            || {
                let _ = cmd_tx.send(UiCommand::EnterWorkspace {
                    mode: WorkspaceMode::Video,
                    preset: Some(preset_now),
                });
            },
        );
        self.video_preset_idx = idx;
        if open_import {
            self.show_open_path_modal = Some(OpenPathKind::Video);
            self.path_input_draft.clear();
        }
    }

    fn render_audio_card(&mut self, ui: &mut Ui, width: f32, cmd_tx: &Sender<UiCommand>) {
        let presets = Self::audio_presets();
        let mut idx = self.audio_preset_idx.min(presets.len() - 1);
        let preset_now = self.selected_audio_preset();
        let mut open_import = false;

        Self::render_mode_card(
            ui,
            "home_card_audio",
            width,
            FluentPalette::CLIP_AUDIO_ACCENT,
            Icon::Audio,
            t(I18nKey::DawSpectral),
            t(I18nKey::AudioMidiTitle),
            t(I18nKey::AudioBlurb),
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(I18nKey::Preset))
                            .size(LayoutMetrics::PANEL_TITLE_SIZE)
                            .color(FluentPalette::TEXT_MUTED),
                    );
                    let cur_label = preset_label(&presets[idx]);
                    egui::ComboBox::from_id_salt("home_audio_preset")
                        .selected_text(cur_label)
                        .width(248.0)
                        .show_ui(ui, |ui| {
                            for (i, p) in presets.iter().enumerate() {
                                ui.selectable_value(&mut idx, i, preset_label(p));
                            }
                        });
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if secondary_button(ui, None, t(I18nKey::NewAudioProject), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::EnterWorkspace {
                            mode: WorkspaceMode::Audio,
                            preset: Some(presets[idx].clone()),
                        });
                    }
                    if secondary_button(ui, Some(Icon::Import), t(I18nKey::Import), true).clicked() {
                        open_import = true;
                    }
                });
            },
            || {
                let _ = cmd_tx.send(UiCommand::EnterWorkspace {
                    mode: WorkspaceMode::Audio,
                    preset: Some(preset_now),
                });
            },
        );
        self.audio_preset_idx = idx;
        if open_import {
            self.show_open_path_modal = Some(OpenPathKind::Audio);
            self.path_input_draft.clear();
        }
    }

    fn render_picture_card(&mut self, ui: &mut Ui, width: f32, cmd_tx: &Sender<UiCommand>) {
        let presets = Self::picture_presets();
        let mut idx = self.picture_preset_idx.min(presets.len() - 1);
        let preset_now = self.selected_picture_preset();
        let mut open_import = false;

        Self::render_mode_card(
            ui,
            "home_card_picture",
            width,
            FluentPalette::CLIP_MIDI_ACCENT,
            Icon::Picture,
            t(I18nKey::SparseRaster),
            t(I18nKey::Picture),
            t(I18nKey::PictureBlurb),
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(I18nKey::Preset))
                            .size(LayoutMetrics::PANEL_TITLE_SIZE)
                            .color(FluentPalette::TEXT_MUTED),
                    );
                    let cur_label = preset_label(&presets[idx]);
                    egui::ComboBox::from_id_salt("home_picture_preset")
                        .selected_text(cur_label)
                        .width(208.0)
                        .show_ui(ui, |ui| {
                            for (i, p) in presets.iter().enumerate() {
                                ui.selectable_value(&mut idx, i, preset_label(p));
                            }
                        });
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if secondary_button(ui, None, t(I18nKey::NewCanvas), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::EnterWorkspace {
                            mode: WorkspaceMode::Picture,
                            preset: Some(presets[idx].clone()),
                        });
                    }
                    if secondary_button(ui, Some(Icon::Import), t(I18nKey::Open), true).clicked() {
                        open_import = true;
                    }
                });
            },
            || {
                let _ = cmd_tx.send(UiCommand::EnterWorkspace {
                    mode: WorkspaceMode::Picture,
                    preset: Some(preset_now),
                });
            },
        );
        self.picture_preset_idx = idx;
        if open_import {
            self.show_open_path_modal = Some(OpenPathKind::Picture);
            self.path_input_draft.clear();
        }
    }

    fn render_encoder_card(
        &mut self,
        ui: &mut Ui,
        width: f32,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
    ) {
        let queue_line = if snap.encoder_summary.total == 0 {
            t(I18nKey::QueueIdleHw).to_string()
        } else {
            format!(
                "{} {}/{} · {:.0}% ({} {})",
                t(I18nKey::QueueWord),
                snap.encoder_summary.completed,
                snap.encoder_summary.total,
                snap.encoder_summary.overall_progress_pct,
                snap.encoder_presets.len(),
                t(I18nKey::Preset)
            )
        };
        Self::render_mode_card(
            ui,
            "home_card_encoder",
            width,
            Color32::from_rgb(255, 159, 10),
            Icon::Encoder,
            t(I18nKey::MediaEncoder),
            t(I18nKey::Encoder),
            t(I18nKey::EncoderBlurb),
            |ui| {
                ui.label(
                    RichText::new(queue_line)
                        .monospace()
                        .size(LayoutMetrics::CAPTION_SIZE)
                        .color(FluentPalette::TEXT_SECONDARY),
                );
                ui.add_space(12.0);
                if secondary_button(ui, Some(Icon::Encoder), t(I18nKey::OpenQueue), true).clicked() {
                    let _ = cmd_tx.send(UiCommand::EnterWorkspace {
                        mode: WorkspaceMode::Encoder,
                        preset: None,
                    });
                }
            },
            || {
                let _ = cmd_tx.send(UiCommand::EnterWorkspace {
                    mode: WorkspaceMode::Encoder,
                    preset: None,
                });
            },
        );
    }

    fn render_recent_projects(&self, ui: &mut Ui, snap: &UiSnapshot, cmd_tx: &Sender<UiCommand>) {
        ui.horizontal(|ui| {
            panel_section_header(ui, t(I18nKey::Recent));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(&snap.status_banner)
                        .size(LayoutMetrics::CAPTION_SIZE)
                        .color(FluentPalette::TEXT_MUTED),
                );
            });
        });
        ui.add_space(8.0);

        if snap.recent_projects.is_empty() {
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER1)
                .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(16, 14))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.label(
                                RichText::new(t(I18nKey::NoRecent))
                                    .strong()
                                    .size(LayoutMetrics::BODY_SIZE)
                                    .color(FluentPalette::TEXT_PRIMARY),
                            );
                            ui.label(
                                RichText::new(
                                    t(I18nKey::RecentHint),
                                )
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::TEXT_SECONDARY),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if secondary_button(ui, Some(Icon::Plus), t(I18nKey::CreateDemo), true)
                                .clicked()
                            {
                                let _ = cmd_tx.send(UiCommand::CreateDemoProject);
                            }
                        });
                    });
                });
            return;
        }

        // Single clean container holding separated rows (zero double-nested boxes)
        Frame::new()
            .fill(FluentPalette::SURFACE_LAYER1)
            .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(12, 6))
            .show(ui, |ui| {
                for (row_idx, entry) in snap.recent_projects.iter().enumerate() {
                    if row_idx > 0 {
                        let (r, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 1.0),
                            Sense::hover(),
                        );
                        ui.painter()
                            .rect_filled(r, CornerRadius::ZERO, FluentPalette::STROKE_SUBTLE);
                    }
                    let badge_col = match entry.workspace {
                        WorkspaceMode::Video => FluentPalette::ACCENT_LIGHT,
                        WorkspaceMode::Audio => FluentPalette::CLIP_AUDIO_ACCENT,
                        WorkspaceMode::Picture => FluentPalette::CLIP_MIDI_ACCENT,
                        WorkspaceMode::Encoder => FluentPalette::TEXT_PRIMARY,
                    };
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        inline_pill_badge(ui, entry.workspace.label(), badge_col);
                        ui.label(
                            RichText::new(&entry.name)
                                .strong()
                                .size(LayoutMetrics::BODY_SIZE)
                                .color(FluentPalette::TEXT_PRIMARY),
                        );
                        ui.label(
                            RichText::new(&entry.path)
                                .monospace()
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::TEXT_MUTED),
                        );

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ghost_icon_button(
                                ui,
                                Icon::Trash,
                                false,
                                true,
                                t(I18nKey::RemoveRecent),
                            )
                            .clicked()
                            {
                                let _ = cmd_tx.send(UiCommand::RemoveRecentProject(PathBuf::from(
                                    &entry.path,
                                )));
                            }
                            if secondary_button(ui, None, t(I18nKey::Open), true).clicked() {
                                let _ = cmd_tx.send(UiCommand::OpenRecentProject(PathBuf::from(
                                    &entry.path,
                                )));
                            }
                            if !entry.modified_label.is_empty() {
                                ui.label(
                                    RichText::new(&entry.modified_label)
                                        .monospace()
                                        .size(LayoutMetrics::CAPTION_SIZE)
                                        .color(FluentPalette::TEXT_SECONDARY),
                                );
                            }
                        });
                    });
                    ui.add_space(4.0);
                }
            });
    }

    fn render_ai_settings_modal(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
    ) {
        if !self.show_ai_settings_modal {
            return;
        }
        let mut open = self.show_ai_settings_modal;
        egui::Window::new(t(I18nKey::AiSettingsTitle))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(t(I18nKey::AiKeyTip))
                        .size(LayoutMetrics::CAPTION_SIZE)
                        .color(FluentPalette::TEXT_SECONDARY),
                );
                ui.add_space(8.0);
                if snap.plugins.is_empty() {
                    ui.label(t(I18nKey::NoAiManifests));
                    return;
                }
                self.selected_plugin_idx = self.selected_plugin_idx.min(snap.plugins.len() - 1);
                let plugin = &snap.plugins[self.selected_plugin_idx];
                egui::ComboBox::from_id_salt("home_ai_plugin_sel")
                    .selected_text(&plugin.name)
                    .show_ui(ui, |ui| {
                        for (i, p) in snap.plugins.iter().enumerate() {
                            ui.selectable_value(&mut self.selected_plugin_idx, i, &p.name);
                        }
                    });
                ui.label(
                    RichText::new(if plugin.has_api_key {
                        t(I18nKey::StatusConfigured)
                    } else {
                        t(I18nKey::StatusMissing)
                    })
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(if plugin.has_api_key {
                        FluentPalette::CLIP_AUDIO_ACCENT
                    } else {
                        FluentPalette::CLIP_AI_PENDING_ACCENT
                    }),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.api_key_draft)
                        .password(true)
                        .hint_text(t(I18nKey::EnterApiKey))
                        .desired_width(300.0),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let can_save = !self.api_key_draft.trim().is_empty();
                    if primary_cta_button(ui, Some(Icon::Key), t(I18nKey::SaveKeyring), can_save, false)
                        .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::SavePluginApiKey {
                            plugin_id: plugin.id.clone(),
                            api_key: self.api_key_draft.trim().to_string(),
                        });
                        self.api_key_draft.clear();
                    }
                    if secondary_button(ui, Some(Icon::Trash), t(I18nKey::DeleteKey), plugin.has_api_key)
                        .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::DeletePluginApiKey {
                            plugin_id: plugin.id.clone(),
                        });
                    }
                });
            });
        self.show_ai_settings_modal = open;
    }

    fn render_open_path_modal(&mut self, ctx: &egui::Context, cmd_tx: &Sender<UiCommand>) {
        let Some(kind) = self.show_open_path_modal else {
            return;
        };
        let (title, hint) = match kind {
            OpenPathKind::Project => (t(I18nKey::OpenProjectTitle), t(I18nKey::PathProject)),
            OpenPathKind::Video => (t(I18nKey::ImportVideoTitle), t(I18nKey::PathVideo)),
            OpenPathKind::Audio => (t(I18nKey::ImportAudioTitle), t(I18nKey::PathAudio)),
            OpenPathKind::Picture => (t(I18nKey::OpenImageTitle), t(I18nKey::PathImage)),
        };
        let mut open = true;
        let mut close_now = false;
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.path_input_draft)
                        .hint_text(hint)
                        .desired_width(340.0),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let can_open = !self.path_input_draft.trim().is_empty();
                    if primary_cta_button(ui, None, t(I18nKey::Open), can_open, false).clicked() {
                        let p = PathBuf::from(self.path_input_draft.trim());
                        match kind {
                            OpenPathKind::Project => {
                                let _ = cmd_tx.send(UiCommand::OpenProjectFile(p));
                            }
                            OpenPathKind::Video | OpenPathKind::Audio | OpenPathKind::Picture => {
                                let _ = cmd_tx.send(UiCommand::OpenFileInWorkspace(p));
                            }
                        }
                        close_now = true;
                    }
                    if secondary_button(ui, None, t(I18nKey::Cancel), true).clicked() {
                        close_now = true;
                    }
                });
            });
        if !open || close_now {
            self.show_open_path_modal = None;
        }
    }
}

fn preset_label(p: &WorkspacePreset) -> String {
    let raw = match p {
        WorkspacePreset::Video { label, .. }
        | WorkspacePreset::Audio { label, .. }
        | WorkspacePreset::Picture { label, .. } => label.as_str(),
    };
    match raw {
        "Vertical 9:16" => t(I18nKey::PresetVertical).to_string(),
        "Podcast Voice Denoise" => t(I18nKey::PresetPodcast).to_string(),
        "MIDI Composition · 128 BPM" => t(I18nKey::PresetMidiComp).to_string(),
        "1080 × 1080 (Square)" => t(I18nKey::PresetSquare).to_string(),
        other => other.to_string(),
    }
}

#[allow(dead_code)]
fn _stroke_kind_unused_guard() -> StrokeKind {
    StrokeKind::Inside
}
