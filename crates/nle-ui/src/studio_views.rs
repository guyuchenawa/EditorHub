//! Dedicated Audio (AU Spectral Repair + EBU R128 LUFS) and Picture (PS 256×256 CoW Sparse Tile)
//! workspaces styled with Pro Desktop Solid Dark precision (zero double-borders, unified vector icons).

use crossbeam_channel::Sender;
use egui::{
    Color32, ColorImage, CornerRadius, FontId, Frame, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, Vec2,
};

use crate::commands::{PreviewFrame, UiCommand, UiSnapshot};
use crate::i18n::{t, Key as I18nKey};
use crate::icons::Icon;
use crate::piano_roll::PianoRollState;
use crate::theme::{FluentPalette, LayoutMetrics};
use crate::widgets::{
    ghost_icon_button, ghost_icon_text_button, hairline_divider, inspector_slider,
    panel_section_header, primary_cta_button, secondary_button,
};

pub struct AudioWorkspaceState {
    spectrogram_tex: Option<TextureHandle>,
    last_spec_ptr: usize,
    denoise_strength: f32,
    sel_start_norm: f32,
    sel_end_norm: f32,
    sel_min_hz: f32,
    sel_max_hz: f32,
    attenuation_db: f32,
    drag_origin: Option<Pos2>,
    pub show_right_panel: bool,
    audio_pro: crate::audio_pro_panel::AudioProPanelState,
}

impl Default for AudioWorkspaceState {
    fn default() -> Self {
        Self {
            spectrogram_tex: None,
            last_spec_ptr: 0,
            denoise_strength: 0.85,
            sel_start_norm: 0.15,
            sel_end_norm: 0.85,
            sel_min_hz: 2200.0,
            sel_max_hz: 3800.0,
            attenuation_db: -24.0,
            drag_origin: None,
            show_right_panel: false,
            audio_pro: Default::default(),
        }
    }
}

impl AudioWorkspaceState {
    fn sync_texture(&mut self, ctx: &egui::Context, frame: Option<&PreviewFrame>) {
        let Some(f) = frame else {
            return;
        };
        let ptr = f.rgba.as_ptr() as usize;
        if self.last_spec_ptr == ptr && self.spectrogram_tex.is_some() {
            return;
        }
        let img = ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.rgba);
        match &mut self.spectrogram_tex {
            Some(tex) => tex.set(img, TextureOptions::LINEAR),
            None => {
                self.spectrogram_tex =
                    Some(ctx.load_texture("au_spectrogram_tex", img, TextureOptions::LINEAR));
            }
        }
        self.last_spec_ptr = ptr;
    }

    pub fn render(
        &mut self,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        piano_roll: &mut PianoRollState,
        selected_clip: Option<nle_core::ClipId>,
        cmd_tx: &Sender<UiCommand>,
    ) {
        self.sync_texture(ctx, snap.spectrogram_frame.as_ref());

        // Bottom Panel: Embedded Piano Roll for seamless Audio + MIDI work
        egui::TopBottomPanel::bottom("au_bottom_piano_roll")
            .resizable(true)
            .default_height(248.0)
            .min_height(170.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::same(10)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                piano_roll.render(ui, snap, selected_clip, cmd_tx);
            });

        // Left Panel: Audio/MIDI Tracks, 12-Instrument Library & Presets (220px default)
        let screen_w = ctx.screen_rect().width();
        let left_w = crate::layout::clamp_sidebar_width(screen_w, 220.0, 200.0, 190.0, 280.0);
        egui::SidePanel::left("au_left_sidebar")
            .resizable(true)
            .default_width(left_w)
            .min_width(190.0)
            .max_width(280.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::same(LayoutMetrics::PANEL_PADDING)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                let is_zh = crate::i18n::active_locale() == crate::i18n::Locale::ZhCn;
                panel_section_header(ui, if is_zh { "音轨与音色" } else { "Tracks & Instruments" });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if secondary_button(
                        ui,
                        Some(Icon::Plus),
                        if is_zh { "音频轨" } else { "Audio" },
                        true,
                    )
                    .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::TrackInsertAt {
                            index: snap.sequence.tracks.len(),
                            name: format!("A{}", snap.sequence.tracks.len() + 1),
                            kind: nle_core::TrackKind::Audio,
                        });
                    }
                    if secondary_button(
                        ui,
                        Some(Icon::Plus),
                        if is_zh { "MIDI 轨" } else { "MIDI" },
                        true,
                    )
                    .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::AddMidiTrack);
                    }
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(if is_zh { "内置乐器库 (12 音色)" } else { "Instrument Bank (12)" })
                        .size(LayoutMetrics::CAPTION_SIZE)
                        .color(FluentPalette::TEXT_SECONDARY),
                );
                const PRESET_NAMES: [&str; 12] = [
                    "Grand Piano",
                    "Electric Piano",
                    "Warm Pad",
                    "Pluck Guitar",
                    "Sub Bass",
                    "Synth Brass",
                    "Strings Ensemble",
                    "Bell / Celesta",
                    "Lead Saw",
                    "Drawbar Organ",
                    "Lo-Fi Keys",
                    "808 Drum Kit",
                ];
                let current_name = PRESET_NAMES
                    .get(snap.active_midi_preset as usize)
                    .copied()
                    .unwrap_or("Grand Piano");
                egui::ComboBox::from_id_salt("au_instrument_preset")
                    .selected_text(RichText::new(current_name).size(LayoutMetrics::CAPTION_SIZE))
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for (idx, name) in PRESET_NAMES.iter().enumerate() {
                            if ui
                                .selectable_label(snap.active_midi_preset as usize == idx, *name)
                                .clicked()
                            {
                                let _ = cmd_tx.send(UiCommand::SelectMidiInstrumentPreset {
                                    preset_index: idx as u32,
                                });
                            }
                        }
                    });
                hairline_divider(ui);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for tr in snap.sequence.tracks.iter().filter(|t| {
                        matches!(t.kind, nle_core::TrackKind::Audio | nle_core::TrackKind::Midi)
                    }) {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&tr.name)
                                    .size(LayoutMetrics::CAPTION_SIZE)
                                    .color(FluentPalette::TEXT_PRIMARY),
                            );
                        });
                    }
                });
            });

        // Right Panel: EBU R128 Loudness & Spectral Repair Controls (280px default, closeable)
        if self.show_right_panel {
        egui::SidePanel::right("au_mastering_panel")
            .resizable(true)
            .default_width(280.0)
            .min_width(240.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::same(LayoutMetrics::PANEL_PADDING)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    panel_section_header(ui, t(I18nKey::Loudness));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ghost_icon_button(ui, Icon::Close, false, true, t(I18nKey::ClosePanel))
                            .clicked()
                        {
                            self.show_right_panel = false;
                        }
                    });
                });
                ui.label(
                    RichText::new(if snap.pocketfft_enabled {
                        t(I18nKey::PocketFft)
                    } else {
                        t(I18nKey::RadixFft)
                    })
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::TEXT_MUTED),
                );
                ui.add_space(8.0);

                let lufs = snap.loudness;
                draw_lufs_row(ui, t(I18nKey::Momentary), lufs.momentary_lufs, "LUFS", -48.0, 0.0);
                draw_lufs_row(ui, t(I18nKey::ShortTerm), lufs.short_term_lufs, "LUFS", -48.0, 0.0);
                draw_lufs_row(ui, t(I18nKey::Integrated), lufs.integrated_lufs, "LUFS", -48.0, 0.0);
                draw_lufs_row(ui, t(I18nKey::TruePeak), lufs.true_peak_dbtp, "dBTP", -36.0, 0.0);

                hairline_divider(ui);

                panel_section_header(ui, t(I18nKey::SpectralRepair));
                ui.add_space(6.0);
                if secondary_button(ui, Some(Icon::Audio), t(I18nKey::CaptureNoisePrint), true).clicked() {
                    let _ = cmd_tx.send(UiCommand::CaptureAudioNoisePrint);
                }
                ui.add_space(4.0);
                inspector_slider(
                    ui,
                    "au_denoise",
                    t(I18nKey::Strength),
                    &mut self.denoise_strength,
                    0.1..=1.0,
                    0.85,
                    "",
                    2,
                );
                ui.add_space(4.0);
                // Single primary CTA in Audio workspace
                if primary_cta_button(
                    ui,
                    Some(Icon::Sliders),
                    t(I18nKey::ApplySpectralDenoise),
                    snap.noise_print_captured,
                    true,
                )
                .clicked()
                {
                    let _ = cmd_tx.send(UiCommand::ApplyAudioSpectralDenoise {
                        strength: self.denoise_strength,
                    });
                }

                hairline_divider(ui);
                crate::audio_pro_panel::render_audio_pro_panel(ui, &mut self.audio_pro, snap, cmd_tx);

                hairline_divider(ui);

                ui.label(
                    RichText::new(format!(
                        "{:.0}%–{:.0}%  ·  {:.0}–{:.0} Hz",
                        self.sel_start_norm * 100.0,
                        self.sel_end_norm * 100.0,
                        self.sel_min_hz,
                        self.sel_max_hz
                    ))
                    .monospace()
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                inspector_slider(
                    ui,
                    "au_atten",
                    t(I18nKey::Attenuate),
                    &mut self.attenuation_db,
                    -48.0..=-6.0,
                    -24.0,
                    " dB",
                    1,
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if secondary_button(ui, None, t(I18nKey::Attenuate), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::ApplyAudioSpectralRepairRegion {
                            start_norm: self.sel_start_norm,
                            end_norm: self.sel_end_norm,
                            min_freq_hz: self.sel_min_hz,
                            max_freq_hz: self.sel_max_hz,
                            attenuation_db: self.attenuation_db,
                        });
                    }
                    if secondary_button(ui, None, t(I18nKey::Reset), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::ResetAudioSpectralBuffer);
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if secondary_button(ui, Some(Icon::Import), t(I18nKey::ImportWav), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::ImportAudioWav { path: None });
                    }
                    if secondary_button(ui, Some(Icon::Export), t(I18nKey::ExportWav), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::ExportAudioWav { path: None });
                    }
                });
                ui.add_space(4.0);
                if secondary_button(ui, Some(Icon::Encoder), t(I18nKey::SendEncoderShort), true).clicked() {
                    let _ = cmd_tx.send(UiCommand::EncoderSendAudioBuffer {
                        preset_id: "wav_48k_24bit_master".to_string(),
                    });
                }
            });
        }

        // Center Panel: Interactive STFT Spectrogram Heatmap
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(FluentPalette::CANVAS_BG)
                    .inner_margin(egui::Margin::same(LayoutMetrics::PANEL_PADDING)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    panel_section_header(ui, t(I18nKey::SpectralDisplay));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(t(I18nKey::MarqueeHint))
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::TEXT_MUTED),
                        );
                    });
                });
                ui.add_space(8.0);

                let avail = ui.available_size();
                let spec_size = Vec2::new(avail.x.max(200.0), avail.y.max(140.0));
                let (rect, resp) = ui.allocate_exact_size(spec_size, Sense::click_and_drag());
                let painter = ui.painter_at(rect);

                painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(11, 11, 14));
                if let Some(tex) = &self.spectrogram_tex {
                    painter.image(
                        tex.id(),
                        rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                painter.rect_stroke(
                    rect,
                    CornerRadius::same(6),
                    Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE),
                    StrokeKind::Inside,
                );

                // Frequency ruler lines (0..24 kHz)
                for &khz in &[2.0_f32, 6.0, 12.0, 18.0] {
                    let norm_y = 1.0 - (khz / 24.0);
                    let y = rect.top() + norm_y * rect.height();
                    painter.line_segment(
                        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                        Stroke::new(0.5_f32, Color32::from_rgb(56, 56, 64)),
                    );
                    painter.text(
                        Pos2::new(rect.left() + 8.0, y - 3.0),
                        egui::Align2::LEFT_BOTTOM,
                        format!("{khz:.0} kHz"),
                        FontId::monospace(10.0),
                        FluentPalette::TEXT_SECONDARY,
                    );
                }

                // Interactive marquee selection box
                if resp.drag_started() {
                    self.drag_origin = resp.interact_pointer_pos();
                }
                if resp.dragged() {
                    if let (Some(a), Some(b)) = (self.drag_origin, resp.interact_pointer_pos()) {
                        let x0 = ((a.x.min(b.x) - rect.left()) / rect.width()).clamp(0.0, 1.0);
                        let x1 = ((a.x.max(b.x) - rect.left()) / rect.width()).clamp(0.0, 1.0);
                        let y_top = ((a.y.min(b.y) - rect.top()) / rect.height()).clamp(0.0, 1.0);
                        let y_bot = ((a.y.max(b.y) - rect.top()) / rect.height()).clamp(0.0, 1.0);
                        self.sel_start_norm = x0;
                        self.sel_end_norm = x1.max(x0 + 0.02).min(1.0);
                        self.sel_max_hz = ((1.0 - y_top) * 24000.0).clamp(100.0, 24000.0);
                        self.sel_min_hz = ((1.0 - y_bot) * 24000.0).clamp(0.0, self.sel_max_hz - 50.0);
                    }
                }
                if resp.drag_stopped() {
                    self.drag_origin = None;
                }

                let box_rect = Rect::from_min_max(
                    Pos2::new(
                        rect.left() + self.sel_start_norm * rect.width(),
                        rect.top() + (1.0 - self.sel_max_hz / 24000.0) * rect.height(),
                    ),
                    Pos2::new(
                        rect.left() + self.sel_end_norm * rect.width(),
                        rect.top() + (1.0 - self.sel_min_hz / 24000.0) * rect.height(),
                    ),
                );
                painter.rect_stroke(
                    box_rect,
                    CornerRadius::same(2),
                    Stroke::new(1.5_f32, FluentPalette::CLIP_AI_PENDING_ACCENT),
                    StrokeKind::Inside,
                );
            });
    }
}

fn draw_lufs_row(ui: &mut Ui, label: &str, value: f32, unit: &str, min_v: f32, max_v: f32) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(label)
                .size(LayoutMetrics::PANEL_TITLE_SIZE)
                .color(FluentPalette::TEXT_SECONDARY),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{value:>6.1} {unit}"))
                    .monospace()
                    .size(LayoutMetrics::MONO_SIZE)
                    .color(if value > -1.0 {
                        FluentPalette::CLIP_AI_FAILED_ACCENT
                    } else if value > -14.0 {
                        FluentPalette::CLIP_AI_PENDING_ACCENT
                    } else {
                        FluentPalette::CLIP_AUDIO_ACCENT
                    }),
            );
        });
    });
    let norm = ((value - min_v) / (max_v - min_v)).clamp(0.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(2), FluentPalette::WELL_BG);
    let fill_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width() * norm, rect.height()));
    ui.painter().rect_filled(
        fill_rect,
        CornerRadius::same(2),
        if norm > 0.92 {
            FluentPalette::CLIP_AI_FAILED_ACCENT
        } else {
            FluentPalette::CLIP_AUDIO_ACCENT
        },
    );
    ui.add_space(6.0);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoTool {
    Brush,
    Eraser,
    Select,
}

pub struct PhotoWorkspaceState {
    photo_tex: Option<TextureHandle>,
    last_photo_ptr: usize,
    active_layer: usize,
    brush_radius: f32,
    brush_hardness: f32,
    brush_color: [u8; 4],
    tool: PhotoTool,
    paint_mask: bool,
    last_canvas_pos: Option<Pos2>,
    selection_rect: Option<(u32, u32, u32, u32)>,
    selection_anchor: Option<Pos2>,
    new_layer_name: String,
    adj_brightness: f32,
    adj_contrast: f32,
    adj_saturation: f32,
    pub show_left_panel: bool,
    pub show_right_panel: bool,
}

impl Default for PhotoWorkspaceState {
    fn default() -> Self {
        Self {
            photo_tex: None,
            last_photo_ptr: 0,
            active_layer: 1,
            brush_radius: 14.0,
            brush_hardness: 0.75,
            brush_color: [10, 132, 255, 255],
            tool: PhotoTool::Brush,
            paint_mask: false,
            last_canvas_pos: None,
            selection_rect: None,
            selection_anchor: None,
            new_layer_name: String::new(),
            adj_brightness: 0.0,
            adj_contrast: 0.0,
            adj_saturation: 1.0,
            show_left_panel: false,
            show_right_panel: false,
        }
    }
}

impl PhotoWorkspaceState {
    fn sync_texture(&mut self, ctx: &egui::Context, frame: Option<&PreviewFrame>) {
        let Some(f) = frame else {
            return;
        };
        let ptr = f.rgba.as_ptr() as usize;
        if self.last_photo_ptr == ptr && self.photo_tex.is_some() {
            return;
        }
        let img = ColorImage::from_rgba_unmultiplied([f.width as usize, f.height as usize], &f.rgba);
        match &mut self.photo_tex {
            Some(tex) => tex.set(img, TextureOptions::LINEAR),
            None => {
                self.photo_tex =
                    Some(ctx.load_texture("ps_sparse_canvas_tex", img, TextureOptions::LINEAR));
            }
        }
        self.last_photo_ptr = ptr;
    }

    pub fn render(&mut self, ctx: &egui::Context, snap: &UiSnapshot, cmd_tx: &Sender<UiCommand>) {
        self.sync_texture(ctx, snap.photo_frame.as_ref());
        if !snap.photo_layers.is_empty() && self.active_layer >= snap.photo_layers.len() {
            self.active_layer = snap.photo_layers.len() - 1;
        }

        // Left Panel: Brush, Mask & Export Controls (240px default, closeable)
        if self.show_left_panel {
        egui::SidePanel::left("ps_tools_panel")
            .resizable(true)
            .default_width(240.0)
            .min_width(210.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::same(LayoutMetrics::PANEL_PADDING)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    panel_section_header(ui, t(I18nKey::BrushMask));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ghost_icon_button(ui, Icon::Close, false, true, t(I18nKey::ClosePanel))
                            .clicked()
                        {
                            self.show_left_panel = false;
                        }
                    });
                });
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    if ghost_icon_text_button(
                        ui,
                        Icon::Brush,
                        t(I18nKey::Brush),
                        self.tool == PhotoTool::Brush,
                        t(I18nKey::PaintStroke),
                    )
                    .clicked()
                    {
                        self.tool = PhotoTool::Brush;
                    }
                    if ghost_icon_text_button(
                        ui,
                        Icon::Eraser,
                        t(I18nKey::Eraser),
                        self.tool == PhotoTool::Eraser,
                        t(I18nKey::ErasePixels),
                    )
                    .clicked()
                    {
                        self.tool = PhotoTool::Eraser;
                    }
                    if ghost_icon_text_button(
                        ui,
                        Icon::Select,
                        t(I18nKey::Select),
                        self.tool == PhotoTool::Select,
                        t(I18nKey::MarqueeSelect),
                    )
                    .clicked()
                    {
                        self.tool = PhotoTool::Select;
                    }
                });
                if let Some((sx, sy, sw, sh)) = self.selection_rect {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("Selection {sw}×{sh} @ ({sx},{sy})"))
                            .monospace()
                            .size(LayoutMetrics::CAPTION_SIZE)
                            .color(FluentPalette::TEXT_SECONDARY),
                    );
                    ui.horizontal(|ui| {
                        if secondary_button(ui, None, t(I18nKey::FillSel), true).clicked() {
                            let _ = cmd_tx.send(UiCommand::PhotoFillRect {
                                layer_index: self.active_layer,
                                x: sx,
                                y: sy,
                                width: sw,
                                height: sh,
                                rgba: self.brush_color,
                            });
                        }
                        if secondary_button(ui, None, t(I18nKey::ClearSel), true).clicked() {
                            let _ = cmd_tx.send(UiCommand::PhotoFillRect {
                                layer_index: self.active_layer,
                                x: sx,
                                y: sy,
                                width: sw,
                                height: sh,
                                rgba: [0, 0, 0, 0],
                            });
                        }
                    });
                }
                ui.add_space(4.0);

                inspector_slider(
                    ui,
                    "ps_size",
                    t(I18nKey::Size),
                    &mut self.brush_radius,
                    2.0..=80.0,
                    14.0,
                    " px",
                    0,
                );
                inspector_slider(
                    ui,
                    "ps_hard",
                    t(I18nKey::Hardness),
                    &mut self.brush_hardness,
                    0.0..=1.0,
                    0.75,
                    "",
                    2,
                );
                ui.checkbox(&mut self.paint_mask, t(I18nKey::PaintMask));

                ui.add_space(6.0);
                ui.label(
                    RichText::new(t(I18nKey::Swatches))
                        .size(LayoutMetrics::CAPTION_SIZE)
                        .color(FluentPalette::TEXT_MUTED),
                );
                let swatches: [(&str, [u8; 4]); 6] = [
                    (t(I18nKey::Blue), [10, 132, 255, 255]),
                    (t(I18nKey::Red), [242, 78, 68, 255]),
                    (t(I18nKey::Amber), [245, 166, 35, 255]),
                    (t(I18nKey::Green), [48, 209, 88, 255]),
                    (t(I18nKey::Violet), [175, 108, 238, 255]),
                    (t(I18nKey::White), [235, 235, 240, 255]),
                ];
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (name, rgba) in swatches {
                        let col = Color32::from_rgb(rgba[0], rgba[1], rgba[2]);
                        let sel = self.brush_color == rgba && self.tool == PhotoTool::Brush;
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                        ui.painter().rect_filled(r.shrink(2.0), CornerRadius::same(4), col);
                        if sel {
                            ui.painter().rect_stroke(
                                r,
                                CornerRadius::same(5),
                                Stroke::new(1.5_f32, Color32::WHITE),
                                StrokeKind::Inside,
                            );
                        }
                        if resp.on_hover_text(name).clicked() {
                            self.brush_color = rgba;
                            if self.tool == PhotoTool::Eraser {
                                self.tool = PhotoTool::Brush;
                            }
                        }
                    }
                });

                hairline_divider(ui);

                ui.horizontal(|ui| {
                    if ghost_icon_text_button(ui, Icon::Undo, t(I18nKey::Undo), false, t(I18nKey::UndoTip))
                        .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::PhotoUndo);
                    }
                    if ghost_icon_text_button(ui, Icon::Redo, t(I18nKey::Redo), false, t(I18nKey::RedoTip))
                        .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::PhotoRedo);
                    }
                });
                hairline_divider(ui);

                panel_section_header(ui, t(I18nKey::LayerAdjustHdr));
                ui.add_space(4.0);
                inspector_slider(
                    ui,
                    "ps_adj_br",
                    t(I18nKey::Brightness),
                    &mut self.adj_brightness,
                    -0.8..=0.8,
                    0.0,
                    "",
                    2,
                );
                inspector_slider(
                    ui,
                    "ps_adj_ct",
                    t(I18nKey::Contrast),
                    &mut self.adj_contrast,
                    -0.8..=0.8,
                    0.0,
                    "",
                    2,
                );
                inspector_slider(
                    ui,
                    "ps_adj_sat",
                    t(I18nKey::Saturation),
                    &mut self.adj_saturation,
                    0.0..=2.0,
                    1.0,
                    "",
                    2,
                );
                ui.add_space(4.0);
                if secondary_button(ui, Some(Icon::Sliders), t(I18nKey::ApplyLayerAdjust), true).clicked() {
                    let _ = cmd_tx.send(UiCommand::PhotoAdjustLayerColor {
                        layer_index: self.active_layer,
                        brightness: self.adj_brightness,
                        contrast: self.adj_contrast,
                        saturation: self.adj_saturation,
                    });
                }

                hairline_divider(ui);

                if secondary_button(ui, Some(Icon::Import), t(I18nKey::ImportImage), true).clicked() {
                    let _ = cmd_tx.send(UiCommand::PhotoImportImage { path: None });
                }
                ui.add_space(4.0);
                if secondary_button(ui, Some(Icon::Export), t(I18nKey::ExportPng), true).clicked() {
                    let _ = cmd_tx.send(UiCommand::PhotoExportPng);
                }
                ui.add_space(4.0);
                // Single primary CTA in Picture workspace
                if primary_cta_button(ui, Some(Icon::Export), t(I18nKey::ExportPsd), true, true)
                    .clicked()
                {
                    let _ = cmd_tx.send(UiCommand::PhotoExportPsd);
                }
                ui.add_space(4.0);
                if secondary_button(ui, Some(Icon::Encoder), t(I18nKey::SendEncoderShort), true).clicked() {
                    let _ = cmd_tx.send(UiCommand::EncoderSendPictureCanvas {
                        preset_id: "png_image_sequence".to_string(),
                    });
                }
            });
        }

        // Right Panel: 256×256 Sparse Tile Layer Tree (280px default, closeable)
        if self.show_right_panel {
        egui::SidePanel::right("ps_layers_panel")
            .resizable(true)
            .default_width(280.0)
            .min_width(230.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::same(LayoutMetrics::PANEL_PADDING)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    panel_section_header(ui, t(I18nKey::SparseLayers));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ghost_icon_button(ui, Icon::Close, false, true, t(I18nKey::ClosePanel))
                            .clicked()
                        {
                            self.show_right_panel = false;
                        }
                    });
                });
                ui.label(
                    RichText::new(format!(
                        "{} tiles allocated · {:.2} MiB",
                        snap.photo_allocated_tiles,
                        (snap.photo_allocated_tiles as f32) * 0.25
                    ))
                    .monospace()
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::TEXT_MUTED),
                );
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    let input_w = (ui.available_width() - 68.0).max(80.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_layer_name)
                            .hint_text(t(I18nKey::NewLayerName))
                            .desired_width(input_w),
                    );
                    if secondary_button(ui, Some(Icon::Plus), t(I18nKey::AddLayer), true).clicked() {
                        let name = if self.new_layer_name.trim().is_empty() {
                            format!("Layer {}", snap.photo_layers.len() + 1)
                        } else {
                            self.new_layer_name.trim().to_string()
                        };
                        self.new_layer_name.clear();
                        let _ = cmd_tx.send(UiCommand::PhotoAddLayer { name });
                    }
                });

                ui.add_space(8.0);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (idx, layer) in snap.photo_layers.iter().enumerate().rev() {
                        let is_sel = self.active_layer == idx;
                        // Single clean surface per layer row (no redundant nested strokes)
                        Frame::new()
                            .fill(if is_sel {
                                FluentPalette::SURFACE_LAYER2
                            } else {
                                Color32::from_rgb(30, 30, 34)
                            })
                            .stroke(if is_sel {
                                Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG)
                            } else {
                                Stroke::NONE
                            })
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::same(8))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    if ghost_icon_button(
                                        ui,
                                        if layer.visible { Icon::Eye } else { Icon::EyeOff },
                                        false,
                                        true,
                                        t(I18nKey::ToggleVisible),
                                    )
                                    .clicked()
                                    {
                                        let _ = cmd_tx.send(UiCommand::PhotoSetLayerProps {
                                            layer_index: idx,
                                            visible: !layer.visible,
                                            opacity: layer.opacity,
                                            blend_mode: layer.blend_mode,
                                        });
                                    }
                                    if ui
                                        .selectable_label(
                                            is_sel,
                                            RichText::new(&layer.name)
                                                .size(LayoutMetrics::BODY_SIZE)
                                                .color(FluentPalette::TEXT_PRIMARY),
                                        )
                                        .clicked()
                                    {
                                        self.active_layer = idx;
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if snap.photo_layers.len() > 1
                                                && ghost_icon_button(
                                                    ui,
                                                    Icon::Trash,
                                                    false,
                                                    true,
                                                    t(I18nKey::DeleteLayer),
                                                )
                                                .clicked()
                                            {
                                                let _ = cmd_tx.send(UiCommand::PhotoRemoveLayer {
                                                    layer_index: idx,
                                                });
                                            }
                                            ui.label(
                                                RichText::new(format!("{}t", layer.allocated_tiles))
                                                    .monospace()
                                                    .size(LayoutMetrics::CAPTION_SIZE)
                                                    .color(FluentPalette::TEXT_MUTED),
                                            );
                                        },
                                    );
                                });

                                if is_sel {
                                    ui.add_space(4.0);
                                    let mut op = layer.opacity;
                                    if inspector_slider(
                                        ui,
                                        &format!("ps_op_{idx}"),
                                        t(I18nKey::Opacity),
                                        &mut op,
                                        0.0..=1.0,
                                        1.0,
                                        "",
                                        2,
                                    ) {
                                        let _ = cmd_tx.send(UiCommand::PhotoSetLayerProps {
                                            layer_index: idx,
                                            visible: layer.visible,
                                            opacity: op,
                                            blend_mode: layer.blend_mode,
                                        });
                                    }
                                    ui.horizontal(|ui| {
                                        if secondary_button(ui, None, t(I18nKey::Dup), true).clicked() {
                                            let _ = cmd_tx.send(UiCommand::PhotoDuplicateLayer {
                                                layer_index: idx,
                                            });
                                        }
                                        if idx + 1 < snap.photo_layers.len()
                                            && secondary_button(ui, None, t(I18nKey::Up), true).clicked()
                                        {
                                            let _ = cmd_tx.send(UiCommand::PhotoMoveLayer {
                                                from_index: idx,
                                                to_index: idx + 1,
                                            });
                                        }
                                        if idx > 0
                                            && secondary_button(ui, None, t(I18nKey::Down), true).clicked()
                                        {
                                            let _ = cmd_tx.send(UiCommand::PhotoMoveLayer {
                                                from_index: idx,
                                                to_index: idx - 1,
                                            });
                                        }
                                    });
                                    ui.add_space(4.0);
                                    let modes = [
                                        t(I18nKey::Normal),
                                        t(I18nKey::Multiply),
                                        t(I18nKey::Screen),
                                        t(I18nKey::Overlay),
                                        t(I18nKey::Add),
                                    ];
                                    let mut bm = (layer.blend_mode as usize).min(4);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(t(I18nKey::Blend))
                                                .size(LayoutMetrics::PANEL_TITLE_SIZE)
                                                .color(FluentPalette::TEXT_SECONDARY),
                                        );
                                        egui::ComboBox::from_id_salt(format!("ps_blend_{idx}"))
                                            .selected_text(modes[bm])
                                            .width(148.0)
                                            .show_ui(ui, |ui| {
                                                for (m_idx, m_lbl) in modes.iter().enumerate() {
                                                    if ui
                                                        .selectable_value(&mut bm, m_idx, *m_lbl)
                                                        .changed()
                                                    {
                                                        let _ = cmd_tx.send(
                                                            UiCommand::PhotoSetLayerProps {
                                                                layer_index: idx,
                                                                visible: layer.visible,
                                                                opacity: layer.opacity,
                                                                blend_mode: bm as u32,
                                                            },
                                                        );
                                                    }
                                                }
                                            });
                                    });
                                }
                            });
                        ui.add_space(6.0);
                    }
                });
            });
        }

        // Center Panel: Interactive Sparse Tile Painting Viewport
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(FluentPalette::CANVAS_BG)
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                let Some(frame) = &snap.photo_frame else {
                    ui.label(t(I18nKey::PictureInit));
                    return;
                };
                let doc_w = frame.width as f32;
                let doc_h = frame.height as f32;
                let avail = ui.available_size();
                let scale = (avail.x / doc_w).min(avail.y / doc_h).clamp(0.25, 2.0);
                let display_size = Vec2::new(doc_w * scale, doc_h * scale);

                ui.centered_and_justified(|ui| {
                    let (rect, resp) = ui.allocate_exact_size(display_size, Sense::click_and_drag());
                    let painter = ui.painter_at(rect);

                    // Subtle dark studio checkerboard behind transparent pixels
                    painter.rect_filled(rect, CornerRadius::same(4), Color32::from_rgb(20, 20, 24));
                    if let Some(tex) = &self.photo_tex {
                        painter.image(
                            tex.id(),
                            rect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    painter.rect_stroke(
                        rect,
                        CornerRadius::same(4),
                        Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE),
                        StrokeKind::Inside,
                    );

                    if let Some((sx, sy, sw, sh)) = self.selection_rect {
                        let s_min = Pos2::new(
                            rect.left() + (sx as f32 / doc_w) * rect.width(),
                            rect.top() + (sy as f32 / doc_h) * rect.height(),
                        );
                        let s_max = Pos2::new(
                            rect.left() + ((sx + sw) as f32 / doc_w) * rect.width(),
                            rect.top() + ((sy + sh) as f32 / doc_h) * rect.height(),
                        );
                        let srect = Rect::from_min_max(s_min, s_max);
                        painter.rect_filled(
                            srect,
                            CornerRadius::ZERO,
                            Color32::from_rgba_unmultiplied(200, 200, 210, 32),
                        );
                        painter.rect_stroke(
                            srect,
                            CornerRadius::ZERO,
                            Stroke::new(1.5_f32, FluentPalette::ACCENT_LIGHT),
                            StrokeKind::Inside,
                        );
                    }

                    if self.tool == PhotoTool::Select {
                        if resp.drag_started() {
                            if let Some(pos) = resp.interact_pointer_pos() {
                                let cx = (((pos.x - rect.left()) / rect.width()) * doc_w)
                                    .clamp(0.0, doc_w);
                                let cy = (((pos.y - rect.top()) / rect.height()) * doc_h)
                                    .clamp(0.0, doc_h);
                                self.selection_anchor = Some(Pos2::new(cx, cy));
                            }
                        } else if resp.dragged() {
                            if let (Some(anchor), Some(pos)) =
                                (self.selection_anchor, resp.interact_pointer_pos())
                            {
                                let cx = (((pos.x - rect.left()) / rect.width()) * doc_w)
                                    .clamp(0.0, doc_w);
                                let cy = (((pos.y - rect.top()) / rect.height()) * doc_h)
                                    .clamp(0.0, doc_h);
                                let x0 = anchor.x.min(cx).round() as u32;
                                let y0 = anchor.y.min(cy).round() as u32;
                                let x1 = anchor.x.max(cx).round() as u32;
                                let y1 = anchor.y.max(cy).round() as u32;
                                if x1 > x0 && y1 > y0 {
                                    self.selection_rect = Some((x0, y0, x1 - x0, y1 - y0));
                                }
                            }
                        }
                    } else if resp.drag_started() || resp.clicked() {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            let cx = ((pos.x - rect.left()) / rect.width()) * doc_w;
                            let cy = ((pos.y - rect.top()) / rect.height()) * doc_h;
                            self.last_canvas_pos = Some(Pos2::new(cx, cy));
                            let _ = cmd_tx.send(UiCommand::PhotoPaintStroke {
                                layer_index: self.active_layer,
                                x0: cx,
                                y0: cy,
                                x1: cx,
                                y1: cy,
                                radius_px: self.brush_radius,
                                hardness: self.brush_hardness,
                                rgba: self.brush_color,
                                eraser: self.tool == PhotoTool::Eraser,
                                paint_mask: self.paint_mask,
                            });
                        }
                    } else if resp.dragged() {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            let cx = ((pos.x - rect.left()) / rect.width()) * doc_w;
                            let cy = ((pos.y - rect.top()) / rect.height()) * doc_h;
                            let prev = self.last_canvas_pos.unwrap_or(Pos2::new(cx, cy));
                            self.last_canvas_pos = Some(Pos2::new(cx, cy));
                            let _ = cmd_tx.send(UiCommand::PhotoPaintStroke {
                                layer_index: self.active_layer,
                                x0: prev.x,
                                y0: prev.y,
                                x1: cx,
                                y1: cy,
                                radius_px: self.brush_radius,
                                hardness: self.brush_hardness,
                                rgba: self.brush_color,
                                eraser: self.tool == PhotoTool::Eraser,
                                paint_mask: self.paint_mask,
                            });
                        }
                    } else if resp.drag_stopped() {
                        self.last_canvas_pos = None;
                    }
                });
            });
    }
}
