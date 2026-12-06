use std::path::PathBuf;

use crossbeam_channel::Sender;
use egui::{Align2, Color32, CornerRadius, FontId, Frame, RichText, Stroke, Vec2};
use nle_core::WorkspaceMode;

use crate::commands::{UiCommand, UiSnapshot, WorkspacePreset};
use crate::home::HomeHubState;
use crate::i18n::{t, Key as I18nKey};
use crate::theme::FluentPalette;
use crate::widgets::{primary_cta_button, secondary_button};

pub struct NewProjectDialogState {
    pub open: bool,
    pub name: String,
    pub directory: String,
    pub mode: WorkspaceMode,
    pub preset_idx: usize,
    pub format: String,
    pub last_browsed_seq: u64,
    pub error_msg: Option<String>,
}

impl Default for NewProjectDialogState {
    fn default() -> Self {
        Self {
            open: false,
            name: "Untitled_Video".to_string(),
            directory: String::new(),
            mode: WorkspaceMode::Video,
            preset_idx: 0,
            format: "nle.proj".to_string(),
            last_browsed_seq: 0,
            error_msg: None,
        }
    }
}

impl NewProjectDialogState {
    pub fn open_for(&mut self, mode: WorkspaceMode, preset_idx: usize, default_dir: &str) {
        self.mode = mode;
        self.preset_idx = preset_idx;
        self.name = match mode {
            WorkspaceMode::Video => "Untitled_Video",
            WorkspaceMode::Audio => "Untitled_Audio",
            WorkspaceMode::Picture => "Untitled_Picture",
            WorkspaceMode::Encoder => "Untitled_Project",
        }
        .to_string();
        if self.directory.trim().is_empty() && !default_dir.trim().is_empty() {
            self.directory = default_dir.to_string();
        }
        self.format = Self::default_format_for(mode).to_string();
        self.error_msg = None;
        self.open = true;
    }

    pub fn default_format_for(mode: WorkspaceMode) -> &'static str {
        match mode {
            WorkspaceMode::Picture => "psd",
            _ => "nle.proj",
        }
    }

    pub fn formats_for(mode: WorkspaceMode) -> &'static [(&'static str, &'static str)] {
        match mode {
            WorkspaceMode::Video => &[
                ("nle.proj", "EditorHub Project (.nle.proj)"),
                ("xml", "Premiere FCP7 XML (.xml)"),
            ],
            WorkspaceMode::Audio => &[
                ("nle.proj", "EditorHub Project (.nle.proj)"),
                ("sesx", "Audition Session (.sesx)"),
                ("wav", "Master WAV (.wav)"),
            ],
            WorkspaceMode::Picture => &[
                ("psd", "Photoshop Layered (.psd)"),
                ("png", "PNG Image (.png)"),
                ("jpg", "JPEG Image (.jpg)"),
                ("nle.proj", "EditorHub Project (.nle.proj)"),
            ],
            WorkspaceMode::Encoder => &[("nle.proj", "EditorHub Project (.nle.proj)")],
        }
    }

    fn presets_for(mode: WorkspaceMode) -> Vec<WorkspacePreset> {
        match mode {
            WorkspaceMode::Video => HomeHubState::video_presets().to_vec(),
            WorkspaceMode::Audio => HomeHubState::audio_presets().to_vec(),
            WorkspaceMode::Picture => HomeHubState::picture_presets().to_vec(),
            WorkspaceMode::Encoder => vec![],
        }
    }

    pub fn render(&mut self, ctx: &egui::Context, snap: &UiSnapshot, cmd_tx: &Sender<UiCommand>) {
        if !self.open {
            return;
        }
        if snap.browsed_folder_seq != self.last_browsed_seq {
            self.last_browsed_seq = snap.browsed_folder_seq;
            if let Some(ref path) = snap.browsed_folder_path {
                self.directory = path.clone();
            }
        }
        if self.directory.trim().is_empty() && !snap.default_projects_dir.trim().is_empty() {
            self.directory = snap.default_projects_dir.clone();
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.open = false;
            return;
        }

        let mut close_now = false;
        let mut create_now = false;

        egui::Window::new("new_project_modal")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(480.0, 320.0))
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(18)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(t(I18nKey::NewProjectTitle))
                        .font(FontId::proportional(17.0))
                        .strong()
                        .color(FluentPalette::TEXT_PRIMARY),
                );
                ui.add_space(10.0);

                egui::Grid::new("new_project_grid")
                    .num_columns(2)
                    .spacing([12.0, 10.0])
                    .show(ui, |ui| {
                        // Workspace
                        ui.label(
                            RichText::new(t(I18nKey::WorkspaceTypeLabel))
                                .color(FluentPalette::TEXT_SECONDARY),
                        );
                        ui.horizontal(|ui| {
                            for (m, lbl) in [
                                (WorkspaceMode::Video, t(I18nKey::Video)),
                                (WorkspaceMode::Audio, t(I18nKey::Audio)),
                                (WorkspaceMode::Picture, t(I18nKey::Picture)),
                            ] {
                                if ui.selectable_label(self.mode == m, lbl).clicked() {
                                    self.mode = m;
                                    self.preset_idx = 0;
                                    self.format = Self::default_format_for(m).to_string();
                                }
                            }
                        });
                        ui.end_row();

                        // Project / File Name
                        ui.label(
                            RichText::new(t(I18nKey::ProjectNameLabel))
                                .color(FluentPalette::TEXT_SECONDARY),
                        );
                        ui.add_sized(
                            [310.0, 26.0],
                            egui::TextEdit::singleline(&mut self.name),
                        );
                        ui.end_row();

                        // Save Location
                        ui.label(
                            RichText::new(t(I18nKey::SaveLocationLabel))
                                .color(FluentPalette::TEXT_SECONDARY),
                        );
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [230.0, 26.0],
                                egui::TextEdit::singleline(&mut self.directory),
                            );
                            if secondary_button(ui, None, t(I18nKey::BrowseFolder), true).clicked() {
                                let _ = cmd_tx.send(UiCommand::BrowseNewProjectDir);
                            }
                        });
                        ui.end_row();

                        // Preset
                        let presets = Self::presets_for(self.mode);
                        if !presets.is_empty() {
                            if self.preset_idx >= presets.len() {
                                self.preset_idx = 0;
                            }
                            ui.label(
                                RichText::new(t(I18nKey::Preset))
                                    .color(FluentPalette::TEXT_SECONDARY),
                            );
                            let cur_label = crate::home::preset_label(&presets[self.preset_idx]);
                            egui::ComboBox::from_id_salt("new_proj_preset_combo")
                                .selected_text(cur_label)
                                .width(308.0)
                                .show_ui(ui, |ui| {
                                    for (i, p) in presets.iter().enumerate() {
                                        ui.selectable_value(
                                            &mut self.preset_idx,
                                            i,
                                            crate::home::preset_label(p),
                                        );
                                    }
                                });
                            ui.end_row();
                        }

                        // File Format
                        let formats = Self::formats_for(self.mode);
                        if !formats.iter().any(|(ext, _)| *ext == self.format) {
                            self.format = formats[0].0.to_string();
                        }
                        let cur_fmt_label = formats
                            .iter()
                            .find(|(ext, _)| *ext == self.format)
                            .map(|(_, l)| *l)
                            .unwrap_or(formats[0].1);
                        ui.label(
                            RichText::new(t(I18nKey::ProjectFormatLabel))
                                .color(FluentPalette::TEXT_SECONDARY),
                        );
                        egui::ComboBox::from_id_salt("new_proj_format_combo")
                            .selected_text(cur_fmt_label)
                            .width(308.0)
                            .show_ui(ui, |ui| {
                                for (ext, label) in formats {
                                    ui.selectable_value(&mut self.format, (*ext).to_string(), *label);
                                }
                            });
                        ui.end_row();
                    });

                ui.add_space(10.0);
                let safe_name = self.name.trim();
                let preview_path = PathBuf::from(self.directory.trim())
                    .join(format!("{}.{}", if safe_name.is_empty() { "Untitled" } else { safe_name }, self.format));
                ui.label(
                    RichText::new(format!(
                        "{}: {}",
                        t(I18nKey::TargetFilePreview),
                        preview_path.display()
                    ))
                    .monospace()
                    .size(11.5)
                    .color(FluentPalette::TEXT_MUTED),
                );

                if let Some(ref err) = self.error_msg {
                    ui.add_space(4.0);
                    ui.label(RichText::new(err).color(Color32::from_rgb(255, 110, 110)));
                }

                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_cta_button(ui, None, t(I18nKey::CreateProjectBtn), true, false)
                            .clicked()
                        {
                            create_now = true;
                        }
                        if secondary_button(ui, None, t(I18nKey::Cancel), true).clicked() {
                            close_now = true;
                        }
                    });
                });
            });

        if close_now {
            self.open = false;
        } else if create_now {
            let trimmed_name = self.name.trim();
            let trimmed_dir = self.directory.trim();
            if trimmed_name.is_empty() || trimmed_dir.is_empty() {
                self.error_msg = Some("Name and location are required".to_string());
                return;
            }
            let presets = Self::presets_for(self.mode);
            let preset = presets.get(self.preset_idx).cloned();
            let _ = cmd_tx.send(UiCommand::CreateNewProject {
                name: trimmed_name.to_string(),
                directory: PathBuf::from(trimmed_dir),
                format: self.format.clone(),
                mode: self.mode,
                preset,
            });
            self.open = false;
        }
    }
}
