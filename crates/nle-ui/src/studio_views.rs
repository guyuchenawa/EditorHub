//! Dedicated Audio (AU Spectral Repair + EBU R128 LUFS) and Photo (PS 256x256 CoW Sparse Tile)
//! workspaces for the 3-in-1 EditorHub suite (Classic Apple HIG Solid Dark).

use crossbeam_channel::Sender;
use egui::{
    Color32, ColorImage, CornerRadius, FontId, Frame, Pos2, Rect, RichText, Sense, Stroke,
    TextureHandle, TextureOptions, Ui, Vec2,
};

use crate::commands::{PreviewFrame, UiCommand, UiSnapshot};
use crate::piano_roll::PianoRollState;
use crate::theme::FluentPalette;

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

        // Right Panel: EBU R128 Loudness & Mastering Meters
        egui::SidePanel::right("au_mastering_panel")
            .resizable(true)
            .default_width(270.0)
            .min_width(220.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("EBU R128 LOUDNESS & MASTER")
                        .strong()
                        .size(11.5)
                        .color(FluentPalette::CLIP_AUDIO_ACCENT),
                );
                ui.label(
                    RichText::new(if snap.pocketfft_enabled {
                        "Backend: C++20 PocketFFT + BS.1770-4"
                    } else {
                        "Backend: C++20 Radix-2 FFT + BS.1770-4"
                    })
                    .size(10.5)
                    .color(FluentPalette::TEXT_MUTED),
                );
                ui.add_space(6.0);

                let lufs = snap.loudness;
                draw_lufs_row(ui, "Momentary (400ms)", lufs.momentary_lufs, "LUFS", -48.0, 0.0);
                draw_lufs_row(ui, "Short-Term (3s)", lufs.short_term_lufs, "LUFS", -48.0, 0.0);
                draw_lufs_row(ui, "Integrated", lufs.integrated_lufs, "LUFS", -48.0, 0.0);
                draw_lufs_row(ui, "True Peak (4x)", lufs.true_peak_dbtp, "dBTP", -36.0, 0.0);

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                ui.label(
                    RichText::new("SPECTRAL REPAIR CONTROLS")
                        .strong()
                        .size(11.0)
                        .color(FluentPalette::TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                if ui.button("Capture Noise Print").clicked() {
                    let _ = cmd_tx.send(UiCommand::CaptureAudioNoisePrint);
                }
                ui.add(
                    egui::Slider::new(&mut self.denoise_strength, 0.1..=1.0)
                        .text("Denoise Strength"),
                );
                if ui
                    .add_enabled(
                        snap.noise_print_captured,
                        egui::Button::new("Apply Spectral Denoise"),
                    )
                    .clicked()
                {
                    let _ = cmd_tx.send(UiCommand::ApplyAudioSpectralDenoise {
                        strength: self.denoise_strength,
                    });
                }

                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!(
                        "Region: {:.0}%..{:.0}% | {:.0}..{:.0} Hz",
                        self.sel_start_norm * 100.0,
                        self.sel_end_norm * 100.0,
                        self.sel_min_hz,
                        self.sel_max_hz
                    ))
                    .monospace()
                    .size(10.5)
                    .color(FluentPalette::TEXT_SECONDARY),
                );
                ui.add(
                    egui::Slider::new(&mut self.attenuation_db, -48.0..=-6.0)
                        .suffix(" dB")
                        .text("Attenuate"),
                );
                if ui.button("Attenuate Selection").clicked() {
                    let _ = cmd_tx.send(UiCommand::ApplyAudioSpectralRepairRegion {
                        start_norm: self.sel_start_norm,
                        end_norm: self.sel_end_norm,
                        min_freq_hz: self.sel_min_hz,
                        max_freq_hz: self.sel_max_hz,
                        attenuation_db: self.attenuation_db,
                    });
                }
                if ui.button("Reset Spectral Buffer").clicked() {
                    let _ = cmd_tx.send(UiCommand::ResetAudioSpectralBuffer);
                }
            });

        // Bottom Panel: Embedded Piano Roll for seamless Audio + MIDI work
        egui::TopBottomPanel::bottom("au_bottom_piano_roll")
            .resizable(true)
            .default_height(240.0)
            .min_height(160.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ctx, |ui| {
                piano_roll.render(ui, snap, selected_clip, cmd_tx);
            });

        // Center Panel: Interactive STFT Spectrogram Heatmap
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(FluentPalette::CANVAS_BG)
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("SPECTRAL FREQUENCY DISPLAY (STFT)")
                            .strong()
                            .size(11.5)
                            .color(FluentPalette::TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new("Drag a box on the spectrogram to select a time-frequency repair region")
                            .size(10.5)
                            .color(FluentPalette::TEXT_MUTED),
                    );
                });
                ui.add_space(6.0);

                let avail = ui.available_size();
                let spec_size = Vec2::new(avail.x.max(200.0), avail.y.max(140.0));
                let (rect, resp) = ui.allocate_exact_size(spec_size, Sense::click_and_drag());
                let painter = ui.painter_at(rect);

                painter.rect_filled(rect, CornerRadius::same(4), Color32::from_rgb(14, 14, 18));
                if let Some(tex) = &self.spectrogram_tex {
                    painter.image(
                        tex.id(),
                        rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }

                // Frequency ruler labels (0 Hz..24 kHz)
                for &khz in &[2.0_f32, 6.0, 12.0, 18.0] {
                    let norm_y = 1.0 - (khz / 24.0);
                    let y = rect.top() + norm_y * rect.height();
                    painter.line_segment(
                        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                        Stroke::new(0.5_f32, Color32::from_rgb(70, 70, 78)),
                    );
                    painter.text(
                        Pos2::new(rect.left() + 6.0, y - 2.0),
                        egui::Align2::LEFT_BOTTOM,
                        format!("{khz:.0} kHz"),
                        FontId::monospace(9.5),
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

                // Draw active time-frequency selection box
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
                    egui::StrokeKind::Inside,
                );
            });
    }
}

fn draw_lufs_row(ui: &mut Ui, label: &str, value: f32, unit: &str, min_v: f32, max_v: f32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(11.0).color(FluentPalette::TEXT_SECONDARY));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{value:>6.1} {unit}"))
                    .monospace()
                    .strong()
                    .size(11.5)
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
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(2), Color32::from_rgb(24, 24, 26));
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
    ui.add_space(3.0);
}

pub struct PhotoWorkspaceState {
    photo_tex: Option<TextureHandle>,
    last_photo_ptr: usize,
    active_layer: usize,
    brush_radius: f32,
    brush_hardness: f32,
    brush_color: [u8; 4],
    eraser: bool,
    paint_mask: bool,
    last_canvas_pos: Option<Pos2>,
    new_layer_name: String,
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
            eraser: false,
            paint_mask: false,
            last_canvas_pos: None,
            new_layer_name: String::new(),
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

        // Left Panel: Brush & Mask Tools
        egui::SidePanel::left("ps_tools_panel")
            .resizable(true)
            .default_width(225.0)
            .min_width(185.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("PHOTO BRUSH & MASK")
                        .strong()
                        .size(11.5)
                        .color(FluentPalette::ACCENT_LIGHT),
                );
                ui.add_space(6.0);
                ui.add(egui::Slider::new(&mut self.brush_radius, 2.0..=80.0).text("Size px"));
                ui.add(egui::Slider::new(&mut self.brush_hardness, 0.0..=1.0).text("Hardness"));
                ui.checkbox(&mut self.eraser, "Eraser Mode");
                ui.checkbox(&mut self.paint_mask, "Paint Layer Mask");

                ui.add_space(6.0);
                ui.label(RichText::new("Swatches").size(11.0).color(FluentPalette::TEXT_SECONDARY));
                let swatches: [(&str, [u8; 4]); 6] = [
                    ("Blue", [10, 132, 255, 255]),
                    ("Red", [255, 69, 58, 255]),
                    ("Orange", [255, 159, 10, 255]),
                    ("Green", [48, 209, 88, 255]),
                    ("Purple", [191, 90, 242, 255]),
                    ("White", [245, 245, 247, 255]),
                ];
                ui.horizontal_wrapped(|ui| {
                    for (name, rgba) in swatches {
                        let col = Color32::from_rgb(rgba[0], rgba[1], rgba[2]);
                        let sel = self.brush_color == rgba;
                        if ui
                            .selectable_label(sel, RichText::new(name).color(col).strong())
                            .clicked()
                        {
                            self.brush_color = rgba;
                            self.eraser = false;
                        }
                    }
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    if ui.button("CoW Undo").clicked() {
                        let _ = cmd_tx.send(UiCommand::PhotoUndo);
                    }
                    if ui.button("CoW Redo").clicked() {
                        let _ = cmd_tx.send(UiCommand::PhotoRedo);
                    }
                });
                ui.add_space(4.0);
                let mut linked = snap.photo_overlay_on_video;
                if ui
                    .toggle_value(&mut linked, "Live Link -> Video Timeline")
                    .changed()
                {
                    let _ = cmd_tx.send(UiCommand::TogglePhotoOverlayOnVideo);
                }
                ui.add_space(4.0);
                if ui.button("Export .PNG").clicked() {
                    let _ = cmd_tx.send(UiCommand::PhotoExportPng);
                }
                if ui.button("Export .PSD (8BPS)").clicked() {
                    let _ = cmd_tx.send(UiCommand::PhotoExportPsd);
                }
            });

        // Right Panel: 256x256 Sparse Tile Layer Tree
        egui::SidePanel::right("ps_layers_panel")
            .resizable(true)
            .default_width(265.0)
            .min_width(210.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("SPARSE 256x256 LAYERS")
                        .strong()
                        .size(11.5)
                        .color(FluentPalette::TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new(format!(
                        "CoW Tiles Allocated: {} ({:.2} MiB)",
                        snap.photo_allocated_tiles,
                        (snap.photo_allocated_tiles as f32) * 0.25
                    ))
                    .monospace()
                    .size(10.5)
                    .color(FluentPalette::TEXT_SECONDARY),
                );
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_layer_name)
                            .hint_text("New layer name")
                            .desired_width(120.0),
                    );
                    if ui.button("+ Add Layer").clicked() {
                        let name = if self.new_layer_name.trim().is_empty() {
                            format!("Layer {}", snap.photo_layers.len() + 1)
                        } else {
                            self.new_layer_name.trim().to_string()
                        };
                        self.new_layer_name.clear();
                        let _ = cmd_tx.send(UiCommand::PhotoAddLayer { name });
                    }
                });

                ui.add_space(6.0);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (idx, layer) in snap.photo_layers.iter().enumerate().rev() {
                        let is_sel = self.active_layer == idx;
                        Frame::new()
                            .fill(if is_sel {
                                FluentPalette::SURFACE_HOVER
                            } else {
                                FluentPalette::SURFACE_LAYER2
                            })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if is_sel {
                                    FluentPalette::ACCENT_PRIMARY
                                } else {
                                    FluentPalette::STROKE_SUBTLE
                                },
                            ))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(egui::Margin::same(6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let mut vis = layer.visible;
                                    if ui.checkbox(&mut vis, "").changed() {
                                        let _ = cmd_tx.send(UiCommand::PhotoSetLayerProps {
                                            layer_index: idx,
                                            visible: vis,
                                            opacity: layer.opacity,
                                            blend_mode: layer.blend_mode,
                                        });
                                    }
                                    if ui
                                        .selectable_label(is_sel, RichText::new(&layer.name).strong())
                                        .clicked()
                                    {
                                        self.active_layer = idx;
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if snap.photo_layers.len() > 1 && ui.small_button("X").clicked() {
                                            let _ = cmd_tx.send(UiCommand::PhotoRemoveLayer {
                                                layer_index: idx,
                                            });
                                        }
                                        ui.label(
                                            RichText::new(format!("{}t", layer.allocated_tiles))
                                                .monospace()
                                                .size(10.0)
                                                .color(FluentPalette::TEXT_MUTED),
                                        );
                                    });
                                });

                                if is_sel {
                                    let mut op = layer.opacity;
                                    if ui.add(egui::Slider::new(&mut op, 0.0..=1.0).text("Opacity")).changed() {
                                        let _ = cmd_tx.send(UiCommand::PhotoSetLayerProps {
                                            layer_index: idx,
                                            visible: layer.visible,
                                            opacity: op,
                                            blend_mode: layer.blend_mode,
                                        });
                                    }
                                    let modes = ["Normal", "Multiply", "Screen", "Overlay", "Add"];
                                    let mut bm = (layer.blend_mode as usize).min(4);
                                    egui::ComboBox::from_id_salt(format!("ps_blend_{idx}"))
                                        .selected_text(modes[bm])
                                        .show_ui(ui, |ui| {
                                            for (m_idx, m_lbl) in modes.iter().enumerate() {
                                                if ui.selectable_value(&mut bm, m_idx, *m_lbl).changed() {
                                                    let _ = cmd_tx.send(UiCommand::PhotoSetLayerProps {
                                                        layer_index: idx,
                                                        visible: layer.visible,
                                                        opacity: layer.opacity,
                                                        blend_mode: bm as u32,
                                                    });
                                                }
                                            }
                                        });
                                }
                            });
                        ui.add_space(4.0);
                    }
                });
            });

        // Center Panel: Interactive Sparse Tile Painting Viewport
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(FluentPalette::CANVAS_BG)
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                let Some(frame) = &snap.photo_frame else {
                    ui.label("Photo document initializing...");
                    return;
                };
                let doc_w = frame.width as f32;
                let doc_h = frame.height as f32;
                let avail = ui.available_size();
                let scale = (avail.x / doc_w).min(avail.y / doc_h).clamp(0.25, 2.0);
                let display_size = Vec2::new(doc_w * scale, doc_h * scale);

                ui.centered_and_justified(|ui| {
                    let (rect, resp) = ui.allocate_exact_size(display_size, Sense::click_and_drag());
                    if let Some(tex) = &self.photo_tex {
                        ui.painter().image(
                            tex.id(),
                            rect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    ui.painter().rect_stroke(
                        rect,
                        CornerRadius::ZERO,
                        Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG),
                        egui::StrokeKind::Outside,
                    );

                    if let Some(pos) = resp.interact_pointer_pos() {
                        if rect.contains(pos) && (resp.clicked() || resp.dragged()) {
                            let to_doc = |p: Pos2| -> (f32, f32) {
                                (
                                    ((p.x - rect.left()) / rect.width() * doc_w).clamp(0.0, doc_w - 1.0),
                                    ((p.y - rect.top()) / rect.height() * doc_h).clamp(0.0, doc_h - 1.0),
                                )
                            };
                            let prev = self.last_canvas_pos.unwrap_or(pos);
                            let (x0, y0) = to_doc(prev);
                            let (x1, y1) = to_doc(pos);
                            let _ = cmd_tx.send(UiCommand::PhotoPaintStroke {
                                layer_index: self.active_layer,
                                x0,
                                y0,
                                x1,
                                y1,
                                radius_px: self.brush_radius,
                                hardness: self.brush_hardness,
                                rgba: self.brush_color,
                                eraser: self.eraser,
                                paint_mask: self.paint_mask,
                            });
                            self.last_canvas_pos = Some(pos);
                        }
                    }
                    if !resp.is_pointer_button_down_on() {
                        self.last_canvas_pos = None;
                    }
                });
            });
    }
}
