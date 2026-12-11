//! Dedicated Media Encoder Batch Transcoding & Render Queue Workspace (Classic Apple HIG Solid Dark).
//!
//! Strictly opaque neutral surfaces (`#111113` / `#19191C` / `#242428`), `1px` hairlines (`#2A2A30`),
//! unified 1.5px vector icons (zero emojis), and monospaced numeric telemetry (`FPS / Speed / ETA / Size`).

use std::path::PathBuf;

use crossbeam_channel::Sender;
use egui::{
    Align, Color32, CornerRadius, Frame, Layout, RichText, ScrollArea, Stroke, Ui, Vec2,
};
use nle_core::{is_supported_encoder_input_ext, EncoderPreset};

use crate::commands::{UiCommand, UiSnapshot};
use crate::i18n::{t, Key as I18nKey};
use crate::icons::Icon;
use crate::theme::{FluentPalette, LayoutMetrics};
use crate::widgets::{
    ghost_icon_button, hairline_divider, inline_pill_badge, panel_section_header,
    primary_cta_button, secondary_button,
};

pub struct EncoderWorkspaceState {
    preset_search: String,
    selected_preset_id: String,
    selected_job_id: Option<u64>,
    source_path_draft: String,
    output_dir_draft: String,
    watermark_draft: String,
    lut_path_draft: String,
    burn_timecode: bool,

    // Custom preset creator draft
    show_custom_preset_form: bool,
    custom_preset_name: String,
    custom_width: u32,
    custom_height: u32,
    custom_bitrate_kbps: u32,

    // Watch folder creator draft
    watch_dir_draft: String,
    watch_out_draft: String,
    watch_move_source: bool,
    pub show_left_panel: bool,
}

impl Default for EncoderWorkspaceState {
    fn default() -> Self {
        Self {
            preset_search: String::new(),
            selected_preset_id: "h264_1080p_hq".to_string(),
            selected_job_id: None,
            source_path_draft: String::new(),
            output_dir_draft: String::new(),
            watermark_draft: String::new(),
            lut_path_draft: String::new(),
            burn_timecode: false,
            show_custom_preset_form: false,
            custom_preset_name: "My Custom 1080p".to_string(),
            custom_width: 1920,
            custom_height: 1080,
            custom_bitrate_kbps: 10_000,
            watch_dir_draft: String::new(),
            watch_out_draft: String::new(),
            watch_move_source: true,
            show_left_panel: false,
        }
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn format_duration_mmss(sec: f64) -> String {
    if !sec.is_finite() || sec <= 0.0 {
        return "00:00".to_string();
    }
    let total = sec.round() as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

impl EncoderWorkspaceState {
    pub fn render(&mut self, ctx: &egui::Context, snap: &UiSnapshot, cmd_tx: &Sender<UiCommand>) {
        // Ensure selected preset exists
        if !snap.encoder_presets.is_empty()
            && !snap
                .encoder_presets
                .iter()
                .any(|p| p.id == self.selected_preset_id)
        {
            self.selected_preset_id = snap.encoder_presets[0].id.clone();
        }

        // Direct OS drag-and-drop onto Encoder workspace enqueues files with active preset
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            if let Some(path) = file.path {
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                if is_supported_encoder_input_ext(ext) {
                    let _ = cmd_tx.send(UiCommand::EncoderAddFileJob {
                        input_path: path,
                        preset_id: self.selected_preset_id.clone(),
                        output_dir: if self.output_dir_draft.trim().is_empty() {
                            None
                        } else {
                            Some(PathBuf::from(self.output_dir_draft.trim()))
                        },
                        lut_path: if self.lut_path_draft.trim().is_empty() {
                            None
                        } else {
                            Some(self.lut_path_draft.trim().to_string())
                        },
                        watermark_text: if self.watermark_draft.trim().is_empty() {
                            None
                        } else {
                            Some(self.watermark_draft.trim().to_string())
                        },
                        burn_timecode: self.burn_timecode,
                    });
                }
            }
        }

        // Bottom Compact Queue Control Bar (44px)
        egui::TopBottomPanel::bottom("encoder_bottom_bar")
            .exact_height(44.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::symmetric(14, 0)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    // Single Primary CTA in Encoder workspace
                    if primary_cta_button(ui, Some(Icon::Play), t(I18nKey::StartQueue), true, false)
                        .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::EncoderStartQueue);
                    }
                    if secondary_button(ui, Some(Icon::Pause), t(I18nKey::PauseAll), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::EncoderPauseAll);
                    }
                    if secondary_button(ui, Some(Icon::Play), t(I18nKey::ResumeAll), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::EncoderResumeAll);
                    }
                    if secondary_button(ui, Some(Icon::Trash), t(I18nKey::ClearCompleted), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::EncoderClearFinished);
                    }

                    ui.separator();
                    ui.label(
                        RichText::new(t(I18nKey::Concurrency))
                            .size(LayoutMetrics::CAPTION_SIZE)
                            .color(FluentPalette::TEXT_SECONDARY),
                    );
                    let mut conc = snap.encoder_concurrency.clamp(1, 4);
                    egui::ComboBox::from_id_salt("enc_concurrency")
                        .selected_text(RichText::new(format!("{conc}x")).monospace())
                        .width(54.0)
                        .show_ui(ui, |ui| {
                            for n in 1..=4u32 {
                                if ui.selectable_value(&mut conc, n, format!("{n} worker(s)")).changed() {
                                    let _ = cmd_tx.send(UiCommand::EncoderSetConcurrency(n));
                                }
                            }
                        });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(&snap.encoder_hw_summary)
                                .monospace()
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::TEXT_MUTED),
                        );
                    });
                });
            });

        // Left Panel: Preset Browser & Watch Folders (300px default, closeable)
        if self.show_left_panel {
        egui::SidePanel::left("encoder_presets_watch_panel")
            .resizable(true)
            .default_width(300.0)
            .min_width(250.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::same(LayoutMetrics::PANEL_PADDING)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                ScrollArea::vertical().id_salt("enc_left_scroll").show(ui, |ui| {
                    self.render_preset_browser(ui, snap, cmd_tx);
                    hairline_divider(ui);
                    self.render_watch_folders(ui, snap, cmd_tx);
                });
            });
        }

        // Main Area: Queue List & Quick Enqueue Strip
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(FluentPalette::CANVAS_BG)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                self.render_enqueue_strip(ui, snap, cmd_tx);
                ui.add_space(10.0);

                // Hovering files drop cue
                if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
                    Frame::new()
                        .fill(FluentPalette::SURFACE_LAYER2)
                        .stroke(Stroke::new(1.0_f32, FluentPalette::ACCENT_PRIMARY))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(
                                    t(I18nKey::DropToEnqueue)
                                        .replacen("{}", &self.selected_preset_id, 1),
                                )
                                .color(FluentPalette::ACCENT_LIGHT),
                            );
                        });
                    ui.add_space(8.0);
                }

                panel_section_header(
                    ui,
                    &format!(
                        "{} ({} · {} · {})",
                        t(I18nKey::RenderQueue),
                        snap.encoder_summary.total,
                        snap.encoder_summary.active,
                        snap.encoder_summary.completed
                    ),
                );
                ui.add_space(8.0);

                if snap.encoder_jobs.is_empty() {
                    Frame::new()
                        .fill(FluentPalette::SURFACE_LAYER1)
                        .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::same(24))
                        .show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(t(I18nKey::QueueEmpty))
                                        .size(14.0)
                                        .strong()
                                        .color(FluentPalette::TEXT_PRIMARY),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(t(I18nKey::QueueDropHint))
                                        .size(LayoutMetrics::CAPTION_SIZE)
                                        .color(FluentPalette::TEXT_SECONDARY),
                                );
                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    if secondary_button(ui, Some(Icon::Video), t(I18nKey::QueueActiveTimeline), true).clicked() {
                                        let _ = cmd_tx.send(UiCommand::EncoderSendTimeline {
                                            preset_id: self.selected_preset_id.clone(),
                                        });
                                    }
                                    if secondary_button(ui, Some(Icon::Audio), t(I18nKey::QueueAudio), true).clicked() {
                                        let _ = cmd_tx.send(UiCommand::EncoderSendAudioBuffer {
                                            preset_id: "wav_48k_24bit_master".to_string(),
                                        });
                                    }
                                    if secondary_button(ui, Some(Icon::Picture), t(I18nKey::QueuePicture), true).clicked() {
                                        let _ = cmd_tx.send(UiCommand::EncoderSendPictureCanvas {
                                            preset_id: "png_image_sequence".to_string(),
                                        });
                                    }
                                });
                            });
                        });
                } else {
                    ScrollArea::vertical().id_salt("enc_queue_list").show(ui, |ui| {
                        let job_count = snap.encoder_jobs.len();
                        for (idx, job) in snap.encoder_jobs.iter().enumerate() {
                            let is_sel = self.selected_job_id == Some(job.job_id);
                            let fill = if is_sel {
                                FluentPalette::SURFACE_LAYER2
                            } else {
                                FluentPalette::SURFACE_LAYER1
                            };
                            let border = if is_sel {
                                FluentPalette::ACCENT_PRIMARY
                            } else {
                                FluentPalette::STROKE_SUBTLE
                            };
                            Frame::new()
                                .fill(fill)
                                .stroke(Stroke::new(1.0_f32, border))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::same(10))
                                .show(ui, |ui| {
                                    // Row 1: Source + Preset + HW/SW Codec Pill + Status + Actions
                                    ui.horizontal(|ui| {
                                        if ui
                                            .selectable_label(
                                                is_sel,
                                                RichText::new(&job.source_label)
                                                    .strong()
                                                    .color(FluentPalette::TEXT_PRIMARY),
                                            )
                                            .clicked()
                                        {
                                            self.selected_job_id = Some(job.job_id);
                                        }
                                        inline_pill_badge(
                                            ui,
                                            &job.source_kind,
                                            FluentPalette::TEXT_SECONDARY,
                                        );
                                        inline_pill_badge(
                                            ui,
                                            &job.preset_name,
                                            FluentPalette::ACCENT_LIGHT,
                                        );
                                        if !job.selected_encoder.is_empty() {
                                            let hw_tag = if job.is_hardware {
                                                format!("HW · {}", job.selected_encoder)
                                            } else {
                                                format!("SW · {}", job.selected_encoder)
                                            };
                                            let fg = if job.is_hardware {
                                                FluentPalette::CLIP_AUDIO_ACCENT
                                            } else {
                                                FluentPalette::TEXT_SECONDARY
                                            };
                                            inline_pill_badge(ui, &hw_tag, fg);
                                        }

                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if ghost_icon_button(ui, Icon::Folder, false, true, t(I18nKey::OpenFolderTip)).clicked() {
                                                let _ = cmd_tx.send(UiCommand::EncoderOpenOutputFolder(job.output_path.clone()));
                                            }
                                            if idx + 1 < job_count
                                                && secondary_button(ui, None, t(I18nKey::EncMoveDown), true).clicked()
                                            {
                                                let _ = cmd_tx.send(UiCommand::EncoderMoveJob {
                                                    job_id: job.job_id,
                                                    target_index: idx + 1,
                                                });
                                            }
                                            if idx > 0 && secondary_button(ui, None, t(I18nKey::EncMoveUp), true).clicked() {
                                                let _ = cmd_tx.send(UiCommand::EncoderMoveJob {
                                                    job_id: job.job_id,
                                                    target_index: idx - 1,
                                                });
                                            }
                                            if secondary_button(ui, Some(Icon::Plus), t(I18nKey::Output), true)
                                                .on_hover_text(t(I18nKey::FanoutTip))
                                                .clicked()
                                            {
                                                let _ = cmd_tx.send(UiCommand::EncoderAddOutputToJob {
                                                    job_id: job.job_id,
                                                    preset_id: self.selected_preset_id.clone(),
                                                });
                                            }
                                            if job.is_finished {
                                                if secondary_button(ui, None, t(I18nKey::Retry), true).clicked() {
                                                    let _ = cmd_tx.send(UiCommand::EncoderRetryJob(job.job_id));
                                                }
                                            } else {
                                                if secondary_button(ui, None, t(I18nKey::Cancel), true).clicked() {
                                                    let _ = cmd_tx.send(UiCommand::EncoderCancelJob(job.job_id));
                                                }
                                                if job.is_paused {
                                                    if secondary_button(ui, Some(Icon::Play), t(I18nKey::Resume), true).clicked() {
                                                        let _ = cmd_tx.send(UiCommand::EncoderResumeJob(job.job_id));
                                                    }
                                                } else if job.is_running {
                                                    if secondary_button(ui, Some(Icon::Pause), t(I18nKey::EncPause), true).clicked() {
                                                        let _ = cmd_tx.send(UiCommand::EncoderPauseJob(job.job_id));
                                                    }
                                                }
                                            }
                                        });
                                    });

                                    ui.add_space(6.0);

                                    // Row 2: Thin solid progress bar (4px)
                                    let (bar_rect, _) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 5.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        bar_rect,
                                        CornerRadius::same(2),
                                        FluentPalette::SURFACE_LAYER2,
                                    );
                                    let frac = (job.progress_pct / 100.0).clamp(0.0, 1.0);
                                    let fill_w = bar_rect.width() * frac;
                                    if fill_w > 0.5 {
                                        let bar_col = if job.is_failed {
                                            FluentPalette::CLIP_AI_FAILED_ACCENT
                                        } else if job.state_label == "Done" || job.state_label == "Completed" {
                                            FluentPalette::CLIP_AUDIO_ACCENT
                                        } else {
                                            FluentPalette::ACCENT_PRIMARY
                                        };
                                        ui.painter().rect_filled(
                                            egui::Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_rect.height())),
                                            CornerRadius::same(2),
                                            bar_col,
                                        );
                                    }

                                    ui.add_space(5.0);

                                    // Row 3: Monospaced numeric telemetry + output path
                                    ui.horizontal(|ui| {
                                        let status_col = if job.is_failed {
                                            FluentPalette::CLIP_AI_FAILED_ACCENT
                                        } else if job.state_label == "Done" || job.state_label == "Completed" {
                                            FluentPalette::CLIP_AUDIO_ACCENT
                                        } else {
                                            FluentPalette::TEXT_PRIMARY
                                        };
                                        ui.label(
                                            RichText::new(format!(
                                                "{:<9} {:5.1}%  ·  {:5.1} fps ({:.2}x)  ·  {} / ETA {}  ·  {}",
                                                job.state_label,
                                                job.progress_pct,
                                                job.fps,
                                                job.speed_x,
                                                format_duration_mmss(job.elapsed_sec),
                                                format_duration_mmss(job.eta_sec),
                                                format_bytes(job.output_bytes),
                                            ))
                                            .monospace()
                                            .size(LayoutMetrics::CAPTION_SIZE)
                                            .color(status_col),
                                        );
                                    });
                                    ui.label(
                                        RichText::new(&job.output_path)
                                            .monospace()
                                            .size(10.5)
                                            .color(FluentPalette::TEXT_MUTED),
                                    );
                                    if !job.error_message.is_empty() {
                                        ui.label(
                                            RichText::new(&job.error_message)
                                                .size(LayoutMetrics::CAPTION_SIZE)
                                                .color(FluentPalette::CLIP_AI_FAILED_ACCENT),
                                        );
                                    }
                                });
                            ui.add_space(8.0);
                        }
                    });
                }
            });
    }

    fn render_enqueue_strip(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
    ) {
        Frame::new()
            .fill(FluentPalette::SURFACE_LAYER1)
            .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(I18nKey::Source))
                            .size(LayoutMetrics::CAPTION_SIZE)
                            .color(FluentPalette::TEXT_SECONDARY),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.source_path_draft)
                            .hint_text(t(I18nKey::MediaPathHint))
                            .desired_width(240.0),
                    );
                    let active_name = snap
                        .encoder_presets
                        .iter()
                        .find(|p| p.id == self.selected_preset_id)
                        .map(|p| p.name.as_str())
                        .unwrap_or(&self.selected_preset_id);
                    egui::ComboBox::from_id_salt("enc_quick_preset")
                        .selected_text(active_name)
                        .width(175.0)
                        .show_ui(ui, |ui| {
                            for p in &snap.encoder_presets {
                                ui.selectable_value(
                                    &mut self.selected_preset_id,
                                    p.id.clone(),
                                    format!("[{}] {}", p.category, p.name),
                                );
                            }
                        });
                    if secondary_button(ui, Some(Icon::Plus), t(I18nKey::EnqueueFile), true).clicked()
                        && !self.source_path_draft.trim().is_empty()
                    {
                        let _ = cmd_tx.send(UiCommand::EncoderAddFileJob {
                            input_path: PathBuf::from(self.source_path_draft.trim()),
                            preset_id: self.selected_preset_id.clone(),
                            output_dir: if self.output_dir_draft.trim().is_empty() {
                                None
                            } else {
                                Some(PathBuf::from(self.output_dir_draft.trim()))
                            },
                            lut_path: if self.lut_path_draft.trim().is_empty() {
                                None
                            } else {
                                Some(self.lut_path_draft.trim().to_string())
                            },
                            watermark_text: if self.watermark_draft.trim().is_empty() {
                                None
                            } else {
                                Some(self.watermark_draft.trim().to_string())
                            },
                            burn_timecode: self.burn_timecode,
                        });
                        self.source_path_draft.clear();
                    }
                    if secondary_button(ui, Some(Icon::Video), t(I18nKey::AddTimeline), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::EncoderSendTimeline {
                            preset_id: self.selected_preset_id.clone(),
                        });
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t(I18nKey::Watermark))
                            .size(LayoutMetrics::CAPTION_SIZE)
                            .color(FluentPalette::TEXT_SECONDARY),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.watermark_draft)
                            .hint_text(t(I18nKey::WatermarkHint))
                            .desired_width(130.0),
                    );
                    ui.label(
                        RichText::new(t(I18nKey::Lut))
                            .size(LayoutMetrics::CAPTION_SIZE)
                            .color(FluentPalette::TEXT_SECONDARY),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.lut_path_draft)
                            .hint_text(t(I18nKey::CubePathHint))
                            .desired_width(150.0),
                    );
                    ui.checkbox(&mut self.burn_timecode, t(I18nKey::BurnTc));
                });
            });
    }

    fn render_preset_browser(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
    ) {
        ui.horizontal(|ui| {
            panel_section_header(ui, t(I18nKey::PresetBrowser));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ghost_icon_button(ui, Icon::Close, false, true, t(I18nKey::ClosePanel)).clicked()
                {
                    self.show_left_panel = false;
                }
            });
        });
        ui.add_space(6.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.preset_search)
                .hint_text(t(I18nKey::SearchPresets))
                .desired_width(ui.available_width()),
        );
        ui.add_space(6.0);

        let q = self.preset_search.trim().to_ascii_lowercase();
        for cat in ["Video", "Proxy", "Audio", "Custom"] {
            let matching: Vec<&EncoderPreset> = snap
                .encoder_presets
                .iter()
                .filter(|p| {
                    p.category.eq_ignore_ascii_case(cat)
                        && (q.is_empty()
                            || p.name.to_ascii_lowercase().contains(&q)
                            || p.id.to_ascii_lowercase().contains(&q)
                            || p.container.to_ascii_lowercase().contains(&q))
                })
                .collect();
            if matching.is_empty() {
                continue;
            }
            let cat_label = match cat {
                "Video" => t(I18nKey::Video),
                "Proxy" => t(I18nKey::ProxyCat),
                "Audio" => t(I18nKey::Audio),
                _ => t(I18nKey::Custom),
            };
            ui.label(
                RichText::new(cat_label)
                    .size(10.5)
                    .strong()
                    .color(FluentPalette::TEXT_MUTED),
            );
            ui.add_space(2.0);
            for p in matching {
                let is_sel = self.selected_preset_id == p.id;
                let row_fill = if is_sel {
                    FluentPalette::SURFACE_LAYER2
                } else {
                    Color32::TRANSPARENT
                };
                Frame::new()
                    .fill(row_fill)
                    .stroke(Stroke::new(
                        1.0_f32,
                        if is_sel {
                            FluentPalette::ACCENT_PRIMARY
                        } else {
                            Color32::TRANSPARENT
                        },
                    ))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(
                                    is_sel,
                                    RichText::new(&p.name)
                                        .size(LayoutMetrics::BODY_SIZE)
                                        .color(FluentPalette::TEXT_PRIMARY),
                                )
                                .clicked()
                            {
                                self.selected_preset_id = p.id.clone();
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(p.container.to_uppercase())
                                        .monospace()
                                        .size(10.0)
                                        .color(FluentPalette::TEXT_MUTED),
                                );
                            });
                        });
                    });
            }
            ui.add_space(6.0);
        }

        if let Some(sel) = snap
            .encoder_presets
            .iter()
            .find(|p| p.id == self.selected_preset_id)
        {
            Frame::new()
                .fill(FluentPalette::WELL_BG)
                .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(&sel.name)
                            .size(LayoutMetrics::BODY_SIZE)
                            .strong()
                            .color(FluentPalette::TEXT_PRIMARY),
                    );
                    if !sel.description.is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&sel.description)
                                    .size(10.5)
                                    .color(FluentPalette::TEXT_SECONDARY),
                            )
                            .wrap(),
                        );
                    }
                    ui.add_space(4.0);
                    let video_line = if sel.video_codec == "none" {
                        format!(
                            "{} · {} · {} Hz · {}ch · {}k",
                            t(I18nKey::Audio),
                            sel.audio_codec.to_uppercase(),
                            sel.audio_sample_rate,
                            sel.audio_channels,
                            sel.audio_bitrate_kbps
                        )
                    } else {
                        let fps = sel.fps_num as f32 / sel.fps_den.max(1) as f32;
                        format!(
                            "{} · {}x{} @ {:.0}fps · {} {}k",
                            sel.video_codec.to_uppercase(),
                            sel.width,
                            sel.height,
                            fps,
                            sel.rate_control.to_uppercase(),
                            sel.video_bitrate_kbps
                        )
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(video_line)
                                .monospace()
                                .size(10.5)
                                .color(FluentPalette::ACCENT_LIGHT),
                        )
                        .wrap(),
                    );
                    if sel.video_codec != "none" && sel.audio_codec != "none" {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "{}: {} {} Hz {}ch {}k · {}",
                                    t(I18nKey::Audio),
                                    sel.audio_codec.to_uppercase(),
                                    sel.audio_sample_rate,
                                    sel.audio_channels,
                                    sel.audio_bitrate_kbps,
                                    sel.scale_mode
                                ))
                                .monospace()
                                .size(10.0)
                                .color(FluentPalette::TEXT_MUTED),
                            )
                            .wrap(),
                        );
                    }
                });
            ui.add_space(6.0);
        }

        if secondary_button(ui, Some(Icon::Plus), t(I18nKey::SaveCustom), true).clicked() {
            self.show_custom_preset_form = !self.show_custom_preset_form;
        }
        if self.show_custom_preset_form {
            ui.add_space(6.0);
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER2)
                .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.add(
                        egui::TextEdit::singleline(&mut self.custom_preset_name)
                            .hint_text(t(I18nKey::PresetNameHint))
                            .desired_width(ui.available_width()),
                    );
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut self.custom_width).range(160..=3840).prefix("W "));
                        ui.add(egui::DragValue::new(&mut self.custom_height).range(90..=2160).prefix("H "));
                        ui.add(egui::DragValue::new(&mut self.custom_bitrate_kbps).range(500..=100_000).suffix("k"));
                    });
                    if secondary_button(ui, None, t(I18nKey::SavePreset), true).clicked() {
                        let slug: String = self
                            .custom_preset_name
                            .to_ascii_lowercase()
                            .chars()
                            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                            .collect();
                        let preset = EncoderPreset {
                            id: format!("custom_{}", slug.trim_matches('_')),
                            name: self.custom_preset_name.trim().to_string(),
                            category: "Custom".into(),
                            description: "User-defined custom preset".into(),
                            container: "mp4".into(),
                            video_codec: "h264".into(),
                            audio_codec: "aac".into(),
                            width: self.custom_width,
                            height: self.custom_height,
                            fps_num: 30,
                            fps_den: 1,
                            scale_mode: "fit_letterbox".into(),
                            rate_control: "vbr".into(),
                            video_bitrate_kbps: self.custom_bitrate_kbps,
                            crf: 20,
                            audio_sample_rate: 48_000,
                            audio_channels: 2,
                            audio_bitrate_kbps: 192,
                            burn_timecode: self.burn_timecode,
                            watermark_text: self.watermark_draft.clone(),
                            lut_cube_path: self.lut_path_draft.clone(),
                        };
                        let _ = cmd_tx.send(UiCommand::EncoderSaveCustomPreset(preset));
                        self.show_custom_preset_form = false;
                    }
                });
        }
    }

    fn render_watch_folders(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
    ) {
        panel_section_header(ui, t(I18nKey::WatchFolders));
        ui.add_space(6.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.watch_dir_draft)
                .hint_text(t(I18nKey::WatchPath))
                .desired_width(ui.available_width()),
        );
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.watch_out_draft)
                .hint_text(t(I18nKey::OutputFolderOpt))
                .desired_width(ui.available_width()),
        );
        ui.checkbox(&mut self.watch_move_source, t(I18nKey::MoveSource));
        if secondary_button(ui, Some(Icon::Folder), t(I18nKey::AddWatch), true).clicked()
            && !self.watch_dir_draft.trim().is_empty()
        {
            let folder = self.watch_dir_draft.trim().to_string();
            let out_dir = if self.watch_out_draft.trim().is_empty() {
                PathBuf::from(&folder)
                    .join("Output")
                    .to_string_lossy()
                    .into_owned()
            } else {
                self.watch_out_draft.trim().to_string()
            };
            let _ = cmd_tx.send(UiCommand::EncoderAddWatchFolder {
                folder_path: folder,
                output_dir: out_dir,
                preset_id: self.selected_preset_id.clone(),
                move_source_to_subdir: self.watch_move_source,
            });
            self.watch_dir_draft.clear();
            self.watch_out_draft.clear();
        }
        ui.add_space(6.0);

        for wf in &snap.encoder_watch_folders {
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER2)
                .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let mut en = wf.enabled;
                        if ui.checkbox(&mut en, "").changed() {
                            let _ = cmd_tx.send(UiCommand::EncoderToggleWatchFolder(wf.id));
                        }
                        ui.label(
                            RichText::new(&wf.folder_path)
                                .monospace()
                                .size(10.5)
                                .color(FluentPalette::TEXT_PRIMARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ghost_icon_button(ui, Icon::Trash, false, true, t(I18nKey::RemoveWatch)).clicked() {
                                let _ = cmd_tx.send(UiCommand::EncoderRemoveWatchFolder(wf.id));
                            }
                        });
                    });
                    ui.label(
                        RichText::new(format!(
                            "Presets: {} · Out: {}",
                            wf.preset_ids.join(", "),
                            wf.output_dir
                        ))
                        .size(10.0)
                        .color(FluentPalette::TEXT_MUTED),
                    );
                });
            ui.add_space(4.0);
        }
    }
}
