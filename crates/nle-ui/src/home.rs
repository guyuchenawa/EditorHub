//! Dedicated Home Hub launch screen for EditorHub (Classic Apple HIG Solid Dark).
//!
//! Strictly neutral opaque dark surfaces with 1px hairline borders (zero Liquid Glass / blur).
//! Communicates exclusively via non-blocking `UiCommand`s.

use std::path::PathBuf;

use crossbeam_channel::Sender;
use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2,
};
use nle_core::{route_file_extension, FileDropRoute, WorkspaceMode};

use crate::commands::{UiCommand, UiSnapshot, WorkspacePreset};
use crate::theme::FluentPalette;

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
    pub fn render(&mut self, ctx: &egui::Context, snap: &UiSnapshot, cmd_tx: &Sender<UiCommand>) {
        self.handle_file_drop(ctx, cmd_tx);

        // 1. Top Header Bar
        egui::TopBottomPanel::top("home_hub_top_bar")
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                    .inner_margin(egui::Margin::symmetric(18, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("EditorHub")
                            .strong()
                            .size(16.0)
                            .color(FluentPalette::TEXT_PRIMARY),
                    );
                    let (maj, min, pat) = snap.engine_version;
                    Frame::new()
                        .fill(FluentPalette::SURFACE_LAYER2)
                        .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("v{maj}.{min}.{pat}"))
                                    .monospace()
                                    .size(10.5)
                                    .color(FluentPalette::TEXT_SECONDARY),
                            );
                        });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("AI Plugins & API Key").clicked() {
                            self.show_ai_settings_modal = true;
                        }
                        if ui.button("Open Project (.proj)").clicked() {
                            self.show_open_path_modal = Some(OpenPathKind::Project);
                            self.path_input_draft.clear();
                        }
                    });
                });
            });

        // 2. Central Home Hub Body
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(FluentPalette::CANVAS_BG)
                    .inner_margin(egui::Margin::symmetric(28, 22)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    // Subtitle + Drag & Drop hint
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Choose a Workspace")
                                .strong()
                                .size(18.0)
                                .color(FluentPalette::TEXT_PRIMARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new("Drop .mp4/.wav/.mid/.png/.psd/.proj anywhere to open directly")
                                    .size(11.5)
                                    .color(FluentPalette::TEXT_MUTED),
                            );
                        });
                    });

                    // Hovering files drop indicator (solid, crisp 1px accent border — zero glass)
                    let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
                    if hovering_files {
                        ui.add_space(6.0);
                        Frame::new()
                            .fill(FluentPalette::SURFACE_LAYER2)
                            .stroke(Stroke::new(1.5_f32, FluentPalette::ACCENT_PRIMARY))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("Release to route file automatically into Video / Audio / Picture workspace")
                                        .strong()
                                        .color(FluentPalette::ACCENT_LIGHT),
                                );
                            });
                    }

                    ui.add_space(14.0);

                    // Three equal-width mode entry cards
                    let avail_w = ui.available_width().max(640.0);
                    let gap = 14.0_f32;
                    let card_w = ((avail_w - gap * 2.0) / 3.0).max(200.0);

                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        self.render_video_card(ui, card_w, cmd_tx);
                        self.render_audio_card(ui, card_w, cmd_tx);
                        self.render_picture_card(ui, card_w, cmd_tx);
                    });

                    ui.add_space(22.0);
                    ui.separator();
                    ui.add_space(14.0);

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

    fn render_mode_card(
        ui: &mut Ui,
        id_salt: &str,
        width: f32,
        accent: Color32,
        icon_kind: WorkspaceMode,
        title: &str,
        subtitle: &str,
        body: impl FnOnce(&mut Ui),
        on_card_click: impl FnOnce(),
    ) {
        let card_id = ui.make_persistent_id(id_salt);
        let hovered = ui.ctx().data(|d| d.get_temp::<bool>(card_id).unwrap_or(false));

        let frame = Frame::new()
            .fill(if hovered {
                FluentPalette::SURFACE_HOVER
            } else {
                FluentPalette::SURFACE_LAYER1
            })
            .stroke(Stroke::new(
                1.0_f32,
                if hovered { accent } else { FluentPalette::STROKE_SUBTLE },
            ))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(16));

        let resp = ui
            .allocate_ui_with_layout(
                Vec2::new(width, 232.0),
                Layout::top_down(Align::Min),
                |ui| {
                    frame
                        .show(ui, |ui| {
                            ui.set_min_width(width - 34.0);
                            ui.set_min_height(198.0);

                            // Vector geometric icon + title
                            ui.horizontal(|ui| {
                                let (icon_rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                                draw_workspace_icon(ui.painter(), icon_rect, icon_kind, accent);
                                ui.add_space(6.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(title)
                                            .strong()
                                            .size(16.0)
                                            .color(FluentPalette::TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        RichText::new(icon_kind.label())
                                            .monospace()
                                            .size(10.0)
                                            .color(accent),
                                    );
                                });
                            });

                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(subtitle)
                                    .size(12.0)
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
            FluentPalette::ACCENT_PRIMARY,
            WorkspaceMode::Video,
            "Video",
            "Multi-track NLE timeline, grading, subtitles & AI video generation.",
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Preset:").size(11.5).color(FluentPalette::TEXT_MUTED));
                    let cur_label = preset_label(&presets[idx]);
                    egui::ComboBox::from_id_salt("home_video_preset")
                        .selected_text(cur_label)
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for (i, p) in presets.iter().enumerate() {
                                ui.selectable_value(&mut idx, i, preset_label(p));
                            }
                        });
                });
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("New Video Project").strong())
                                .fill(FluentPalette::ACCENT_PRIMARY),
                        )
                        .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::EnterWorkspace {
                            mode: WorkspaceMode::Video,
                            preset: Some(presets[idx].clone()),
                        });
                    }
                    if ui.button("Import Video").clicked() {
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
            WorkspaceMode::Audio,
            "Audio & MIDI",
            "Spectral repair, LUFS mastering, DSP effects & MIDI Piano Roll.",
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Preset:").size(11.5).color(FluentPalette::TEXT_MUTED));
                    let cur_label = preset_label(&presets[idx]);
                    egui::ComboBox::from_id_salt("home_audio_preset")
                        .selected_text(cur_label)
                        .width(165.0)
                        .show_ui(ui, |ui| {
                            for (i, p) in presets.iter().enumerate() {
                                ui.selectable_value(&mut idx, i, preset_label(p));
                            }
                        });
                });
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("New Audio Project").strong())
                                .fill(FluentPalette::CLIP_AUDIO_BG),
                        )
                        .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::EnterWorkspace {
                            mode: WorkspaceMode::Audio,
                            preset: Some(presets[idx].clone()),
                        });
                    }
                    if ui.button("Import Audio / .mid").clicked() {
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
            WorkspaceMode::Picture,
            "Picture",
            "256x256 sparse tile layers, brush & mask painting, PNG/PSD export.",
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Preset:").size(11.5).color(FluentPalette::TEXT_MUTED));
                    let cur_label = preset_label(&presets[idx]);
                    egui::ComboBox::from_id_salt("home_picture_preset")
                        .selected_text(cur_label)
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for (i, p) in presets.iter().enumerate() {
                                ui.selectable_value(&mut idx, i, preset_label(p));
                            }
                        });
                });
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("New Canvas").strong())
                                .fill(FluentPalette::CLIP_MIDI_BG),
                        )
                        .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::EnterWorkspace {
                            mode: WorkspaceMode::Picture,
                            preset: Some(presets[idx].clone()),
                        });
                    }
                    if ui.button("Open Image").clicked() {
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

    fn render_recent_projects(&self, ui: &mut Ui, snap: &UiSnapshot, cmd_tx: &Sender<UiCommand>) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("RECENT PROJECTS")
                    .strong()
                    .size(12.0)
                    .color(FluentPalette::TEXT_SECONDARY),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(&snap.status_banner)
                        .size(11.0)
                        .color(FluentPalette::TEXT_MUTED),
                );
            });
        });
        ui.add_space(8.0);

        if snap.recent_projects.is_empty() {
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER1)
                .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(18))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("No recent projects yet")
                                    .strong()
                                    .color(FluentPalette::TEXT_PRIMARY),
                            );
                            ui.label(
                                RichText::new(
                                    "Pick Video, Audio, or Picture above, or launch a ready-to-explore demo project.",
                                )
                                .size(11.5)
                                .color(FluentPalette::TEXT_SECONDARY),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Create Demo Project").clicked() {
                                let _ = cmd_tx.send(UiCommand::CreateDemoProject);
                            }
                        });
                    });
                });
            return;
        }

        for entry in &snap.recent_projects {
            let badge_col = match entry.workspace {
                WorkspaceMode::Video => FluentPalette::ACCENT_LIGHT,
                WorkspaceMode::Audio => FluentPalette::CLIP_AUDIO_ACCENT,
                WorkspaceMode::Picture => FluentPalette::CLIP_MIDI_ACCENT,
            };
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER1)
                .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        Frame::new()
                            .fill(FluentPalette::SURFACE_LAYER2)
                            .stroke(Stroke::new(1.0_f32, badge_col))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(egui::Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(entry.workspace.label())
                                        .monospace()
                                        .size(10.5)
                                        .color(badge_col),
                                );
                            });
                        ui.label(RichText::new(&entry.name).strong().color(FluentPalette::TEXT_PRIMARY));
                        ui.label(
                            RichText::new(&entry.path)
                                .monospace()
                                .size(10.5)
                                .color(FluentPalette::TEXT_MUTED),
                        );

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Remove").clicked() {
                                let _ = cmd_tx.send(UiCommand::RemoveRecentProject(PathBuf::from(
                                    &entry.path,
                                )));
                            }
                            if ui.button("Open").clicked() {
                                let _ = cmd_tx.send(UiCommand::OpenRecentProject(PathBuf::from(
                                    &entry.path,
                                )));
                            }
                            if !entry.modified_label.is_empty() {
                                ui.label(
                                    RichText::new(&entry.modified_label)
                                        .monospace()
                                        .size(10.5)
                                        .color(FluentPalette::TEXT_SECONDARY),
                                );
                            }
                        });
                    });
                });
            ui.add_space(5.0);
        }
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
        egui::Window::new("AI Plugins & API Key Settings")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("API keys are stored exclusively in the OS Keyring and never saved in .proj files.")
                        .size(11.5)
                        .color(FluentPalette::TEXT_SECONDARY),
                );
                ui.add_space(8.0);
                if snap.plugins.is_empty() {
                    ui.label("No AI plugin manifests found in plugins/.");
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
                        "Status: API Key configured in OS Keyring"
                    } else {
                        "Status: No API Key stored yet"
                    })
                    .size(11.0)
                    .color(if plugin.has_api_key {
                        FluentPalette::CLIP_AUDIO_ACCENT
                    } else {
                        FluentPalette::CLIP_AI_PENDING_ACCENT
                    }),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.api_key_draft)
                        .password(true)
                        .hint_text("Enter API Key...")
                        .desired_width(280.0),
                );
                ui.horizontal(|ui| {
                    if ui.button("Save to Keyring").clicked() && !self.api_key_draft.trim().is_empty() {
                        let _ = cmd_tx.send(UiCommand::SavePluginApiKey {
                            plugin_id: plugin.id.clone(),
                            api_key: self.api_key_draft.trim().to_string(),
                        });
                        self.api_key_draft.clear();
                    }
                    if ui.button("Delete Key").clicked() {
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
            OpenPathKind::Project => ("Open Project (.proj)", "Path to project.nle.proj"),
            OpenPathKind::Video => ("Import Video into Video Workspace", "Path to .mp4 / .mov / .mkv"),
            OpenPathKind::Audio => ("Import Audio / MIDI into Audio Workspace", "Path to .wav / .mp3 / .mid"),
            OpenPathKind::Picture => ("Open Image / PSD in Picture Workspace", "Path to .png / .jpg / .psd"),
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
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Open").clicked() && !self.path_input_draft.trim().is_empty() {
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
                    if ui.button("Cancel").clicked() {
                        close_now = true;
                    }
                });
            });
        if !open || close_now {
            self.show_open_path_modal = None;
        }
    }
}

fn preset_label(p: &WorkspacePreset) -> &str {
    match p {
        WorkspacePreset::Video { label, .. }
        | WorkspacePreset::Audio { label, .. }
        | WorkspacePreset::Picture { label, .. } => label.as_str(),
    }
}

fn draw_workspace_icon(painter: &egui::Painter, rect: Rect, kind: WorkspaceMode, accent: Color32) {
    painter.rect_filled(rect, CornerRadius::same(6), FluentPalette::SURFACE_LAYER2);
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, accent),
        egui::StrokeKind::Inside,
    );
    let c = rect.center();
    match kind {
        WorkspaceMode::Video => {
            // Crisp play triangle inside frame
            let pts = vec![
                Pos2::new(c.x - 5.0, c.y - 7.0),
                Pos2::new(c.x + 8.0, c.y),
                Pos2::new(c.x - 5.0, c.y + 7.0),
            ];
            painter.add(egui::Shape::convex_polygon(pts, accent, Stroke::NONE));
        }
        WorkspaceMode::Audio => {
            // 5 equalizer / waveform bars
            let heights = [6.0_f32, 13.0, 18.0, 11.0, 7.0];
            for (i, h) in heights.iter().enumerate() {
                let x = c.x - 9.0 + (i as f32) * 4.5;
                let bar = Rect::from_center_size(Pos2::new(x, c.y), Vec2::new(2.5, *h));
                painter.rect_filled(bar, CornerRadius::same(1), accent);
            }
        }
        WorkspaceMode::Picture => {
            // Layered stacked square frames
            let back = Rect::from_center_size(Pos2::new(c.x + 3.0, c.y - 3.0), Vec2::splat(13.0));
            let front = Rect::from_center_size(Pos2::new(c.x - 3.0, c.y + 3.0), Vec2::splat(13.0));
            painter.rect_stroke(back, CornerRadius::same(2), Stroke::new(1.5_f32, accent), egui::StrokeKind::Inside);
            painter.rect_filled(front, CornerRadius::same(2), accent);
        }
    }
}
