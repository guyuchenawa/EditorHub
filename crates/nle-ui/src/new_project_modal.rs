use std::path::PathBuf;

use crossbeam_channel::Sender;
use egui::{Align, Align2, CornerRadius, FontId, Frame, Layout, RichText, Stroke, Vec2};
use nle_core::WorkspaceMode;

use crate::commands::{UiCommand, UiSnapshot, WorkspacePreset};
use crate::home::HomeHubState;
use crate::i18n::{self, t, Key as I18nKey, Locale};
use crate::layout;
use crate::theme::FluentPalette;
use crate::widgets::{hairline_divider, primary_cta_button, secondary_button, segmented_control};

pub struct NewProjectDialogState {
    pub open: bool,
    pub name: String,
    pub directory: String,
    pub mode: WorkspaceMode,
    pub preset_idx: usize,
    pub format: String,
    pub last_browsed_seq: u64,
    pub error_msg: Option<String>,

    // Video (PR) parameters
    pub video_width: u32,
    pub video_height: u32,
    pub video_fps: u32,
    pub video_color_space: usize,
    pub video_renderer: usize,
    pub video_audio_rate: u32,

    // Audio (AU) parameters
    pub audio_template: usize,
    pub audio_sample_rate: u32,
    pub audio_bit_depth: u32,
    pub audio_channels: usize,
    pub audio_bpm: f64,
    pub audio_time_sig: usize,

    // Picture (PS) parameters
    pub pic_width: u32,
    pub pic_height: u32,
    pub pic_unit: usize,
    pub pic_ppi: u32,
    pub pic_color_mode: usize,
    pub pic_bit_depth: u32,
    pub pic_bg: usize,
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
            video_width: 1920,
            video_height: 1080,
            video_fps: 30,
            video_color_space: 0,
            video_renderer: 0,
            video_audio_rate: 48_000,
            audio_template: 0,
            audio_sample_rate: 48_000,
            audio_bit_depth: 24,
            audio_channels: 1,
            audio_bpm: 120.0,
            audio_time_sig: 0,
            pic_width: 1920,
            pic_height: 1080,
            pic_unit: 0,
            pic_ppi: 72,
            pic_color_mode: 0,
            pic_bit_depth: 8,
            pic_bg: 0,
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
        self.apply_preset_index(mode, preset_idx);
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

    fn apply_preset_index(&mut self, mode: WorkspaceMode, idx: usize) {
        match mode {
            WorkspaceMode::Video => match idx {
                0 => {
                    self.video_width = 1920;
                    self.video_height = 1080;
                    self.video_fps = 30;
                }
                1 => {
                    self.video_width = 1920;
                    self.video_height = 1080;
                    self.video_fps = 60;
                }
                2 => {
                    self.video_width = 3840;
                    self.video_height = 2160;
                    self.video_fps = 30;
                }
                3 => {
                    self.video_width = 4096;
                    self.video_height = 2160;
                    self.video_fps = 24;
                }
                4 => {
                    self.video_width = 1080;
                    self.video_height = 1920;
                    self.video_fps = 30;
                }
                _ => {
                    self.video_width = 1080;
                    self.video_height = 1080;
                    self.video_fps = 30;
                }
            },
            WorkspaceMode::Audio => match idx {
                0 => {
                    self.audio_sample_rate = 48_000;
                    self.audio_bit_depth = 24;
                    self.audio_channels = 1;
                    self.audio_bpm = 120.0;
                    self.audio_template = 0;
                }
                1 => {
                    self.audio_sample_rate = 48_000;
                    self.audio_bit_depth = 24;
                    self.audio_channels = 1;
                    self.audio_bpm = 120.0;
                    self.audio_template = 1;
                }
                2 => {
                    self.audio_sample_rate = 48_000;
                    self.audio_bit_depth = 32;
                    self.audio_channels = 1;
                    self.audio_bpm = 128.0;
                    self.audio_template = 2;
                }
                3 => {
                    self.audio_sample_rate = 96_000;
                    self.audio_bit_depth = 32;
                    self.audio_channels = 1;
                    self.audio_bpm = 120.0;
                    self.audio_template = 3;
                }
                _ => {
                    self.audio_sample_rate = 44_100;
                    self.audio_bit_depth = 16;
                    self.audio_channels = 1;
                    self.audio_bpm = 120.0;
                    self.audio_template = 0;
                }
            },
            WorkspaceMode::Picture => match idx {
                0 => {
                    self.pic_width = 1920;
                    self.pic_height = 1080;
                    self.pic_ppi = 72;
                }
                1 => {
                    self.pic_width = 3840;
                    self.pic_height = 2160;
                    self.pic_ppi = 72;
                }
                2 => {
                    self.pic_width = 2480;
                    self.pic_height = 3508;
                    self.pic_ppi = 300;
                }
                3 => {
                    self.pic_width = 1080;
                    self.pic_height = 1080;
                    self.pic_ppi = 72;
                }
                4 => {
                    self.pic_width = 1080;
                    self.pic_height = 1920;
                    self.pic_ppi = 72;
                }
                _ => {
                    self.pic_width = 512;
                    self.pic_height = 512;
                    self.pic_ppi = 72;
                }
            },
            WorkspaceMode::Encoder => {}
        }
    }

    fn build_custom_preset(&self) -> Option<WorkspacePreset> {
        match self.mode {
            WorkspaceMode::Video => Some(WorkspacePreset::Video {
                width: self.video_width.clamp(64, 7680),
                height: self.video_height.clamp(64, 4320),
                fps: self.video_fps.clamp(1, 240),
                label: format!("{}×{} {}fps", self.video_width, self.video_height, self.video_fps),
            }),
            WorkspaceMode::Audio => Some(WorkspacePreset::Audio {
                sample_rate: self.audio_sample_rate,
                bpm: self.audio_bpm.clamp(20.0, 300.0),
                focus_midi: self.audio_template == 2,
                focus_denoise: self.audio_template == 1,
                label: format!("{}Hz {}-bit · {:.0} BPM", self.audio_sample_rate, self.audio_bit_depth, self.audio_bpm),
            }),
            WorkspaceMode::Picture => Some(WorkspacePreset::Picture {
                width: self.pic_width.clamp(16, 8192),
                height: self.pic_height.clamp(16, 8192),
                label: format!("{}×{} @ {} PPI", self.pic_width, self.pic_height, self.pic_ppi),
            }),
            WorkspaceMode::Encoder => {
                let _ = HomeHubState::video_presets();
                None
            }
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

        let is_zh = i18n::active_locale() == Locale::ZhCn;
        let screen = ctx.screen_rect();
        let modal_w = (screen.width() * 0.62).clamp(620.0, 720.0);
        let modal_h = (screen.height() * 0.72).clamp(420.0, 470.0);

        let mut close_now = false;
        let mut create_now = false;

        egui::Window::new("new_project_modal")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(modal_w, modal_h))
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                // Header: Title + PR/AU/PS Mode Segmented Switcher
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(I18nKey::NewProjectTitle))
                            .font(FontId::proportional(16.0))
                            .strong()
                            .color(FluentPalette::TEXT_PRIMARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let prev_mode = self.mode;
                        let mut active_mode = if self.mode == WorkspaceMode::Encoder {
                            WorkspaceMode::Video
                        } else {
                            self.mode
                        };
                        segmented_control(
                            ui,
                            "new_proj_mode_tabs",
                            &mut active_mode,
                            &[
                                (WorkspaceMode::Video, None, if is_zh { "视频 (PR)" } else { "Video (PR)" }),
                                (WorkspaceMode::Audio, None, if is_zh { "音频 (AU)" } else { "Audio (AU)" }),
                                (WorkspaceMode::Picture, None, if is_zh { "图像 (PS)" } else { "Picture (PS)" }),
                            ],
                        );
                        if active_mode != prev_mode {
                            self.mode = active_mode;
                            self.preset_idx = 0;
                            self.format = Self::default_format_for(active_mode).to_string();
                            self.name = match active_mode {
                                WorkspaceMode::Video => "Untitled_Video",
                                WorkspaceMode::Audio => "Untitled_Audio",
                                WorkspaceMode::Picture => "Untitled_Picture",
                                WorkspaceMode::Encoder => "Untitled_Project",
                            }
                            .to_string();
                            self.apply_preset_index(active_mode, 0);
                        }
                    });
                });

                hairline_divider(ui);

                // Two-Column Body: Left Preset List (220px) + Right PR/AU/PS Details
                let body_h = (modal_h - 118.0).max(240.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), body_h),
                    Layout::left_to_right(Align::Min),
                    |ui| {
                        // Left Column: Preset Cards
                        let left_w = 216.0;
                        ui.allocate_ui_with_layout(
                            Vec2::new(left_w, body_h),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.label(
                                    RichText::new(if is_zh { "预设模板" } else { "Presets" })
                                        .size(layout::CAPTION_FONT)
                                        .color(FluentPalette::TEXT_MUTED),
                                );
                                ui.add_space(4.0);
                                let preset_cards: &[(&str, &str)] = match self.mode {
                                    WorkspaceMode::Video | WorkspaceMode::Encoder => &[
                                        ("1080p HD", "1920 × 1080 · 30 fps"),
                                        ("1080p 60fps", "1920 × 1080 · 60 fps"),
                                        ("4K UHD", "3840 × 2160 · 30 fps"),
                                        ("4K DCI", "4096 × 2160 · 24 fps"),
                                        ("9:16 竖屏", "1080 × 1920 · 30 fps"),
                                        ("1:1 方形", "1080 × 1080 · 30 fps"),
                                    ],
                                    WorkspaceMode::Audio => &[
                                        ("标准多轨", "48 kHz · 24-bit · 立体声"),
                                        ("播客 / 配音", "48 kHz · 24-bit · 降噪"),
                                        ("MIDI 编曲", "48 kHz · 32-bit · 128 BPM"),
                                        ("母带处理", "96 kHz · 32-bit · 立体声"),
                                        ("CD 标准", "44.1 kHz · 16-bit · 立体声"),
                                    ],
                                    WorkspaceMode::Picture => &[
                                        ("1080p 画布", "1920 × 1080 · 72 PPI"),
                                        ("4K 壁纸", "3840 × 2160 · 72 PPI"),
                                        ("A4 打印", "2480 × 3508 · 300 PPI"),
                                        ("1:1 海报", "1080 × 1080 · 72 PPI"),
                                        ("竖屏封面", "1080 × 1920 · 72 PPI"),
                                        ("图标画布", "512 × 512 · 72 PPI"),
                                    ],
                                };
                                egui::ScrollArea::vertical()
                                    .id_salt("new_proj_presets_scroll")
                                    .max_height(body_h - 22.0)
                                    .show(ui, |ui| {
                                        for (idx, (title, sub)) in preset_cards.iter().enumerate() {
                                            let selected = self.preset_idx == idx;
                                            let fill = if selected {
                                                egui::Color32::from_rgb(0x2E, 0x2E, 0x33)
                                            } else {
                                                FluentPalette::SURFACE_LAYER2
                                            };
                                            let stroke = if selected {
                                                Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG)
                                            } else {
                                                Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE)
                                            };
                                            let resp = Frame::new()
                                                .fill(fill)
                                                .stroke(stroke)
                                                .corner_radius(CornerRadius::same(5))
                                                .inner_margin(egui::Margin::symmetric(10, 7))
                                                .show(ui, |ui| {
                                                    ui.set_min_width(left_w - 28.0);
                                                    ui.label(
                                                        RichText::new(*title)
                                                            .size(layout::BODY_FONT)
                                                            .strong()
                                                            .color(FluentPalette::TEXT_PRIMARY),
                                                    );
                                                    ui.label(
                                                        RichText::new(*sub)
                                                            .monospace()
                                                            .size(11.0)
                                                            .color(FluentPalette::TEXT_MUTED),
                                                    );
                                                })
                                                .response
                                                .interact(egui::Sense::click());
                                            if resp.clicked() {
                                                self.preset_idx = idx;
                                                self.apply_preset_index(self.mode, idx);
                                            }
                                            ui.add_space(4.0);
                                        }
                                    });
                            },
                        );

                        ui.add_space(12.0);

                        // Right Column: Common + Mode-Specific Parameters
                        ui.allocate_ui_with_layout(
                            Vec2::new(ui.available_width(), body_h),
                            Layout::top_down(Align::Min),
                            |ui| {
                                let label_w = 82.0;
                                let field_w = (ui.available_width() - label_w - 16.0).max(160.0);

                                layout::aligned_form_row(ui, label_w, t(I18nKey::ProjectNameLabel), |ui| {
                                    ui.add_sized([field_w, 24.0], egui::TextEdit::singleline(&mut self.name));
                                });
                                layout::aligned_form_row(ui, label_w, t(I18nKey::SaveLocationLabel), |ui| {
                                    ui.add_sized(
                                        [(field_w - 72.0).max(100.0), 24.0],
                                        egui::TextEdit::singleline(&mut self.directory),
                                    );
                                    if secondary_button(ui, None, t(I18nKey::BrowseFolder), true).clicked() {
                                        let _ = cmd_tx.send(UiCommand::BrowseNewProjectDir);
                                    }
                                });

                                let formats = Self::formats_for(self.mode);
                                if !formats.iter().any(|(ext, _)| *ext == self.format) {
                                    self.format = formats[0].0.to_string();
                                }
                                let cur_fmt_label = formats
                                    .iter()
                                    .find(|(ext, _)| *ext == self.format)
                                    .map(|(_, l)| *l)
                                    .unwrap_or(formats[0].1);
                                layout::aligned_form_row(ui, label_w, t(I18nKey::ProjectFormatLabel), |ui| {
                                    egui::ComboBox::from_id_salt("new_proj_format_combo")
                                        .selected_text(cur_fmt_label)
                                        .width(field_w)
                                        .show_ui(ui, |ui| {
                                            for (ext, label) in formats {
                                                ui.selectable_value(&mut self.format, (*ext).to_string(), *label);
                                            }
                                        });
                                });

                                hairline_divider(ui);

                                match self.mode {
                                    WorkspaceMode::Video | WorkspaceMode::Encoder => {
                                        layout::aligned_form_row(ui, label_w, if is_zh { "分辨率" } else { "Dimensions" }, |ui| {
                                            ui.add(egui::DragValue::new(&mut self.video_width).range(64..=7680).suffix(" px"));
                                            ui.label("×");
                                            ui.add(egui::DragValue::new(&mut self.video_height).range(64..=4320).suffix(" px"));
                                            if secondary_button(ui, None, if is_zh { "横/竖" } else { "Swap" }, true).clicked() {
                                                std::mem::swap(&mut self.video_width, &mut self.video_height);
                                            }
                                        });
                                        layout::aligned_form_row(ui, label_w, if is_zh { "帧率" } else { "Frame Rate" }, |ui| {
                                            egui::ComboBox::from_id_salt("pr_fps")
                                                .selected_text(format!("{} fps", self.video_fps))
                                                .width(120.0)
                                                .show_ui(ui, |ui| {
                                                    for fps in [24u32, 25, 30, 50, 60] {
                                                        ui.selectable_value(&mut self.video_fps, fps, format!("{fps} fps"));
                                                    }
                                                });
                                        });
                                        layout::aligned_form_row(ui, label_w, if is_zh { "色彩空间" } else { "Color Space" }, |ui| {
                                            const CS: [&str; 3] = ["Rec.709 (SDR)", "sRGB", "Rec.2020 (HDR)"];
                                            egui::ComboBox::from_id_salt("pr_cs")
                                                .selected_text(CS[self.video_color_space.min(2)])
                                                .width(field_w)
                                                .show_ui(ui, |ui| {
                                                    for (i, lbl) in CS.iter().enumerate() {
                                                        ui.selectable_value(&mut self.video_color_space, i, *lbl);
                                                    }
                                                });
                                        });
                                        layout::aligned_form_row(ui, label_w, if is_zh { "渲染器" } else { "Renderer" }, |ui| {
                                            let r_opts = if is_zh {
                                                ["GPU 硬件加速", "仅软件回退"]
                                            } else {
                                                ["GPU Hardware Acceleration", "Software Only"]
                                            };
                                            egui::ComboBox::from_id_salt("pr_ren")
                                                .selected_text(r_opts[self.video_renderer.min(1)])
                                                .width(field_w)
                                                .show_ui(ui, |ui| {
                                                    for (i, lbl) in r_opts.iter().enumerate() {
                                                        ui.selectable_value(&mut self.video_renderer, i, *lbl);
                                                    }
                                                });
                                        });
                                    }
                                    WorkspaceMode::Audio => {
                                        layout::aligned_form_row(ui, label_w, if is_zh { "会话模板" } else { "Template" }, |ui| {
                                            let tmpls = if is_zh {
                                                ["空白多轨会话", "播客 / 人声配音", "MIDI 编曲混音", "母带处理"]
                                            } else {
                                                ["Empty Multitrack", "Podcast / Voice", "MIDI Composition", "Mastering"]
                                            };
                                            egui::ComboBox::from_id_salt("au_tmpl")
                                                .selected_text(tmpls[self.audio_template.min(3)])
                                                .width(field_w)
                                                .show_ui(ui, |ui| {
                                                    for (i, lbl) in tmpls.iter().enumerate() {
                                                        ui.selectable_value(&mut self.audio_template, i, *lbl);
                                                    }
                                                });
                                        });
                                        layout::aligned_form_row(ui, label_w, if is_zh { "采样率" } else { "Sample Rate" }, |ui| {
                                            egui::ComboBox::from_id_salt("au_sr")
                                                .selected_text(format!("{} Hz", self.audio_sample_rate))
                                                .width(140.0)
                                                .show_ui(ui, |ui| {
                                                    for sr in [44_100u32, 48_000, 88_200, 96_000] {
                                                        ui.selectable_value(&mut self.audio_sample_rate, sr, format!("{sr} Hz"));
                                                    }
                                                });
                                        });
                                        layout::aligned_form_row(ui, label_w, if is_zh { "位深度" } else { "Bit Depth" }, |ui| {
                                            egui::ComboBox::from_id_salt("au_bd")
                                                .selected_text(format!("{}-bit", self.audio_bit_depth))
                                                .width(140.0)
                                                .show_ui(ui, |ui| {
                                                    for bd in [16u32, 24, 32] {
                                                        let lbl = if bd == 32 { "32-bit (Float)".to_string() } else { format!("{bd}-bit") };
                                                        ui.selectable_value(&mut self.audio_bit_depth, bd, lbl);
                                                    }
                                                });
                                        });
                                        layout::aligned_form_row(ui, label_w, if is_zh { "主声道" } else { "Master Bus" }, |ui| {
                                            let chs = if is_zh { ["单声道 (Mono)", "立体声 (Stereo)", "5.1 环绕"] } else { ["Mono", "Stereo", "5.1 Surround"] };
                                            egui::ComboBox::from_id_salt("au_ch")
                                                .selected_text(chs[self.audio_channels.min(2)])
                                                .width(140.0)
                                                .show_ui(ui, |ui| {
                                                    for (i, lbl) in chs.iter().enumerate() {
                                                        ui.selectable_value(&mut self.audio_channels, i, *lbl);
                                                    }
                                                });
                                        });
                                        layout::aligned_form_row(ui, label_w, if is_zh { "速度 (BPM)" } else { "Tempo (BPM)" }, |ui| {
                                            ui.add(egui::DragValue::new(&mut self.audio_bpm).range(20.0..=300.0).speed(0.5).fixed_decimals(1).suffix(" BPM"));
                                            const TS: [&str; 4] = ["4/4", "3/4", "6/8", "2/4"];
                                            egui::ComboBox::from_id_salt("au_ts")
                                                .selected_text(TS[self.audio_time_sig.min(3)])
                                                .width(64.0)
                                                .show_ui(ui, |ui| {
                                                    for (i, lbl) in TS.iter().enumerate() {
                                                        ui.selectable_value(&mut self.audio_time_sig, i, *lbl);
                                                    }
                                                });
                                        });
                                    }
                                    WorkspaceMode::Picture => {
                                        layout::aligned_form_row(ui, label_w, if is_zh { "画布尺寸" } else { "Dimensions" }, |ui| {
                                            ui.add(egui::DragValue::new(&mut self.pic_width).range(16..=8192));
                                            ui.label("×");
                                            ui.add(egui::DragValue::new(&mut self.pic_height).range(16..=8192));
                                            const UNITS: [&str; 3] = ["px", "cm", "in"];
                                            egui::ComboBox::from_id_salt("ps_unit")
                                                .selected_text(UNITS[self.pic_unit.min(2)])
                                                .width(56.0)
                                                .show_ui(ui, |ui| {
                                                    for (i, u) in UNITS.iter().enumerate() {
                                                        ui.selectable_value(&mut self.pic_unit, i, *u);
                                                    }
                                                });
                                            if secondary_button(ui, None, if is_zh { "横/竖" } else { "Swap" }, true).clicked() {
                                                std::mem::swap(&mut self.pic_width, &mut self.pic_height);
                                            }
                                        });
                                        layout::aligned_form_row(ui, label_w, if is_zh { "分辨率" } else { "Resolution" }, |ui| {
                                            ui.add(egui::DragValue::new(&mut self.pic_ppi).range(36..=1200).suffix(" PPI"));
                                        });
                                        layout::aligned_form_row(ui, label_w, if is_zh { "颜色模式" } else { "Color Mode" }, |ui| {
                                            let cms = if is_zh { ["RGB 颜色", "灰度", "CMYK"] } else { ["RGB Color", "Grayscale", "CMYK"] };
                                            egui::ComboBox::from_id_salt("ps_cm")
                                                .selected_text(cms[self.pic_color_mode.min(2)])
                                                .width(120.0)
                                                .show_ui(ui, |ui| {
                                                    for (i, lbl) in cms.iter().enumerate() {
                                                        ui.selectable_value(&mut self.pic_color_mode, i, *lbl);
                                                    }
                                                });
                                            egui::ComboBox::from_id_salt("ps_bd")
                                                .selected_text(format!("{} bit", self.pic_bit_depth))
                                                .width(74.0)
                                                .show_ui(ui, |ui| {
                                                    for bd in [8u32, 16, 32] {
                                                        ui.selectable_value(&mut self.pic_bit_depth, bd, format!("{bd} bit"));
                                                    }
                                                });
                                        });
                                        layout::aligned_form_row(ui, label_w, if is_zh { "背景内容" } else { "Background" }, |ui| {
                                            let bgs = if is_zh { ["透明", "白色", "黑色", "深灰"] } else { ["Transparent", "White", "Black", "Dark Gray"] };
                                            egui::ComboBox::from_id_salt("ps_bg")
                                                .selected_text(bgs[self.pic_bg.min(3)])
                                                .width(field_w)
                                                .show_ui(ui, |ui| {
                                                    for (i, lbl) in bgs.iter().enumerate() {
                                                        ui.selectable_value(&mut self.pic_bg, i, *lbl);
                                                    }
                                                });
                                        });
                                    }
                                }
                            },
                        );
                    },
                );

                hairline_divider(ui);

                // Footer: Target Path Preview + Create / Cancel
                let safe_name = self.name.trim();
                let preview_path = PathBuf::from(self.directory.trim()).join(format!(
                    "{}.{}",
                    if safe_name.is_empty() { "Untitled" } else { safe_name },
                    self.format
                ));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("{}: {}", t(I18nKey::TargetFilePreview), preview_path.display()))
                                .monospace()
                                .size(11.0)
                                .color(FluentPalette::TEXT_MUTED),
                        )
                        .truncate(),
                    )
                    .on_hover_text(preview_path.display().to_string());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary_cta_button(ui, None, t(I18nKey::CreateProjectBtn), true, false).clicked() {
                            create_now = true;
                        }
                        if secondary_button(ui, None, t(I18nKey::Cancel), true).clicked() {
                            close_now = true;
                        }
                    });
                });
                if let Some(ref err) = self.error_msg {
                    ui.label(RichText::new(err).size(11.5).color(FluentPalette::TEXT_PRIMARY));
                }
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
            let preset = self.build_custom_preset();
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
