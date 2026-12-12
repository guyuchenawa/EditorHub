use crate::commands::{UiCommand, UiSnapshot};
use crate::i18n::{self, Key};
use crate::icons::Icon;
use crate::theme::FluentPalette;
use crate::widgets::ghost_icon_button;
use egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use nle_core::photo::{
    PhotoAdjustmentParams, PhotoAiEditMode, PhotoBlendMode, PhotoFilterKind, PhotoLayerKind,
    PhotoSelectionOp, PhotoToolKind,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureDockTab {
    Color,
    Properties,
    Layers,
    History,
}

pub struct PictureWorkspaceState {
    pub active_tool: PhotoToolKind,
    pub fg_rgba: [u8; 4],
    pub bg_rgba: [u8; 4],
    pub brush_size_px: f32,
    pub brush_hardness: f32,
    pub brush_flow: f32,
    pub brush_opacity: f32,
    pub brush_spacing: f32,
    pub wand_tolerance: u8,
    pub selection_op: PhotoSelectionOp,
    pub paint_mask: bool,
    pub clone_src: Option<[f32; 2]>,
    pub clone_aligned: bool,

    pub zoom: f32,
    pub pan_offset: Vec2,
    pub show_right_dock: bool,
    pub dock_tab: PictureDockTab,
    pub drag_origin_doc: Option<Pos2>,
    pub drag_current_doc: Option<Pos2>,
    pub lasso_pts: Vec<[f32; 2]>,
    pub is_painting: bool,
    pub text_draft: String,
    pub text_font_size: f32,
    pub ai_prompt: String,
    pub ai_mode: PhotoAiEditMode,
    pub adj_draft: PhotoAdjustmentParams,
    pub export_format_idx: usize,
    pub export_quality: u8,
    pub selected_layer: usize,
    pub canvas_texture: Option<egui::TextureHandle>,
    pub canvas_tex_pts: Option<i64>,
    pub last_sampled_rgba: Option<[u8; 4]>,
}

impl Default for PictureWorkspaceState {
    fn default() -> Self {
        Self {
            active_tool: PhotoToolKind::Brush,
            fg_rgba: [56, 132, 255, 255],
            bg_rgba: [255, 255, 255, 255],
            brush_size_px: 18.0,
            brush_hardness: 0.75,
            brush_flow: 1.0,
            brush_opacity: 1.0,
            brush_spacing: 0.18,
            wand_tolerance: 24,
            selection_op: PhotoSelectionOp::Replace,
            paint_mask: false,
            clone_src: None,
            clone_aligned: true,
            zoom: 1.0,
            pan_offset: Vec2::ZERO,
            show_right_dock: true,
            dock_tab: PictureDockTab::Layers,
            drag_origin_doc: None,
            drag_current_doc: None,
            lasso_pts: Vec::new(),
            is_painting: false,
            text_draft: "EditorHub".to_string(),
            text_font_size: 42.0,
            ai_prompt: "clean studio lighting, high detail".to_string(),
            ai_mode: PhotoAiEditMode::Inpaint,
            adj_draft: PhotoAdjustmentParams::default(),
            export_format_idx: 0,
            export_quality: 92,
            selected_layer: 0,
            canvas_texture: None,
            canvas_tex_pts: None,
            last_sampled_rgba: None,
        }
    }
}

impl PictureWorkspaceState {
    pub fn handle_shortcuts(&mut self, ctx: &egui::Context, cmds: &mut Vec<UiCommand>) {
        if ctx.wants_keyboard_input() {
            return;
        }
        ctx.input(|i| {
            if i.key_pressed(egui::Key::V) {
                self.active_tool = PhotoToolKind::Move;
            } else if i.key_pressed(egui::Key::M) {
                self.active_tool = PhotoToolKind::MarqueeRect;
            } else if i.key_pressed(egui::Key::L) {
                self.active_tool = PhotoToolKind::Lasso;
            } else if i.key_pressed(egui::Key::W) {
                self.active_tool = PhotoToolKind::MagicWand;
            } else if i.key_pressed(egui::Key::C) {
                self.active_tool = PhotoToolKind::Crop;
            } else if i.key_pressed(egui::Key::I) {
                self.active_tool = PhotoToolKind::Eyedropper;
            } else if i.key_pressed(egui::Key::J) {
                self.active_tool = PhotoToolKind::SpotHealing;
            } else if i.key_pressed(egui::Key::S) && !i.modifiers.ctrl && !i.modifiers.command {
                self.active_tool = PhotoToolKind::CloneStamp;
            } else if i.key_pressed(egui::Key::B) {
                self.active_tool = PhotoToolKind::Brush;
            } else if i.key_pressed(egui::Key::E) {
                self.active_tool = PhotoToolKind::Eraser;
            } else if i.key_pressed(egui::Key::G) {
                self.active_tool = PhotoToolKind::FloodFill;
            } else if i.key_pressed(egui::Key::T) {
                self.active_tool = PhotoToolKind::Text;
            } else if i.key_pressed(egui::Key::H) {
                self.active_tool = PhotoToolKind::Hand;
            } else if i.key_pressed(egui::Key::Z) && !i.modifiers.ctrl && !i.modifiers.command {
                self.active_tool = PhotoToolKind::Zoom;
            } else if i.key_pressed(egui::Key::X) {
                std::mem::swap(&mut self.fg_rgba, &mut self.bg_rgba);
            } else if i.key_pressed(egui::Key::D) && !i.modifiers.ctrl && !i.modifiers.command {
                self.fg_rgba = [0, 0, 0, 255];
                self.bg_rgba = [255, 255, 255, 255];
            } else if i.key_pressed(egui::Key::OpenBracket) {
                self.brush_size_px = (self.brush_size_px - 4.0).max(1.0);
            } else if i.key_pressed(egui::Key::CloseBracket) {
                self.brush_size_px = (self.brush_size_px + 4.0).min(400.0);
            } else if (i.modifiers.ctrl || i.modifiers.command) && i.key_pressed(egui::Key::D) {
                cmds.push(UiCommand::PhotoSelectionModify {
                    feather_px: 0.0,
                    expand_delta_px: 0,
                    invert: false,
                    clear: true,
                });
            }
        });
    }

    pub fn ui(&mut self, ctx: &egui::Context, snap: &UiSnapshot, cmds: &mut Vec<UiCommand>) {
        self.handle_shortcuts(ctx, cmds);
        if snap.photo_sampled_rgba != self.last_sampled_rgba {
            self.last_sampled_rgba = snap.photo_sampled_rgba;
            if let Some(rgba) = snap.photo_sampled_rgba {
                self.fg_rgba = rgba;
            }
        }
        if self.selected_layer >= snap.photo_layers.len() && !snap.photo_layers.is_empty() {
            self.selected_layer = snap.photo_layers.len() - 1;
        }

        // 1. Top 34px context bar
        egui::TopBottomPanel::top("picture_context_bar")
            .exact_height(34.0)
            .frame(
                egui::Frame::NONE
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE)),
            )
            .show(ctx, |ui| {
                self.render_context_bar(ui, snap, cmds);
            });

        // 2. Left 40px tool strip (always visible)
        egui::SidePanel::left("picture_tool_strip")
            .exact_width(40.0)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::symmetric(4, 6))
                    .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE)),
            )
            .show(ctx, |ui| {
                self.render_tool_strip(ui);
            });

        // 3. Right 280px dock (default visible)
        if self.show_right_dock {
            egui::SidePanel::right("picture_right_dock")
                .default_width(280.0)
                .width_range(240.0..=360.0)
                .frame(
                    egui::Frame::NONE
                        .fill(FluentPalette::SURFACE_LAYER1)
                        .inner_margin(egui::Margin::same(8))
                        .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE)),
                )
                .show(ctx, |ui| {
                    self.render_right_dock(ui, snap, cmds);
                });
        }

        // 4. Central canvas
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(FluentPalette::CANVAS_BG))
            .show(ctx, |ui| {
                self.render_canvas(ui, ctx, snap, cmds);
            });
    }

    fn render_tool_strip(&mut self, ui: &mut egui::Ui) {
        let tools: &[(PhotoToolKind, Icon, &str)] = &[
            (PhotoToolKind::Move, Icon::Move, "Move (V)"),
            (PhotoToolKind::MarqueeRect, Icon::Marquee, "Marquee (M)"),
            (PhotoToolKind::Lasso, Icon::Lasso, "Lasso (L)"),
            (PhotoToolKind::MagicWand, Icon::MagicWand, "Magic Wand (W)"),
            (PhotoToolKind::Crop, Icon::Crop, "Crop (C)"),
            (PhotoToolKind::Eyedropper, Icon::Eyedropper, "Eyedropper (I)"),
            (PhotoToolKind::SpotHealing, Icon::Healing, "Spot Healing (J)"),
            (PhotoToolKind::Brush, Icon::Brush, "Brush (B)"),
            (PhotoToolKind::CloneStamp, Icon::CloneStamp, "Clone Stamp (S)"),
            (PhotoToolKind::Eraser, Icon::Eraser, "Eraser (E)"),
            (PhotoToolKind::FloodFill, Icon::FillBucket, "Fill Bucket (G)"),
            (PhotoToolKind::Gradient, Icon::Gradient, "Gradient"),
            (PhotoToolKind::Text, Icon::TextTool, "Text (T)"),
            (PhotoToolKind::Hand, Icon::Hand, "Hand (H)"),
            (PhotoToolKind::Zoom, Icon::Zoom, "Zoom (Z)"),
        ];

        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for (kind, icon, tip) in tools {
                let active = self.active_tool == *kind;
                let resp = ghost_icon_button(ui, *icon, active, true, tip);
                if resp.clicked() {
                    self.active_tool = *kind;
                }
            }

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);

            // FG / BG swatches
            let (swatch_rect, swatch_resp) =
                ui.allocate_exact_size(Vec2::splat(28.0), egui::Sense::click());
            let bg_rect = Rect::from_min_size(
                swatch_rect.min + Vec2::new(10.0, 10.0),
                Vec2::splat(16.0),
            );
            let fg_rect =
                Rect::from_min_size(swatch_rect.min + Vec2::new(2.0, 2.0), Vec2::splat(16.0));
            ui.painter().rect_filled(
                bg_rect,
                2.0,
                Color32::from_rgba_unmultiplied(
                    self.bg_rgba[0],
                    self.bg_rgba[1],
                    self.bg_rgba[2],
                    self.bg_rgba[3],
                ),
            );
            ui.painter().rect_stroke(
                bg_rect,
                2.0,
                Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE),
                egui::StrokeKind::Inside,
            );
            ui.painter().rect_filled(
                fg_rect,
                2.0,
                Color32::from_rgba_unmultiplied(
                    self.fg_rgba[0],
                    self.fg_rgba[1],
                    self.fg_rgba[2],
                    self.fg_rgba[3],
                ),
            );
            ui.painter().rect_stroke(
                fg_rect,
                2.0,
                Stroke::new(1.0_f32, Color32::WHITE),
                egui::StrokeKind::Inside,
            );
            if swatch_resp.on_hover_text(i18n::t(Key::PsSwapFgBgTip)).clicked() {
                std::mem::swap(&mut self.fg_rgba, &mut self.bg_rgba);
            }
        });
    }

    fn render_context_bar(
        &mut self,
        ui: &mut egui::Ui,
        snap: &UiSnapshot,
        cmds: &mut Vec<UiCommand>,
    ) {
        let doc_w = snap.photo_frame.as_ref().map(|f| f.width).unwrap_or(1280);
        let doc_h = snap.photo_frame.as_ref().map(|f| f.height).unwrap_or(720);

        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let is_zh = i18n::active_locale() == i18n::Locale::ZhCn;
            let tool_label = match self.active_tool {
                PhotoToolKind::Move => i18n::t(Key::Select),
                PhotoToolKind::MarqueeRect => i18n::t(Key::Select),
                PhotoToolKind::MarqueeEllipse => i18n::t(Key::PsEllipseSelect),
                PhotoToolKind::Gradient => if is_zh { "渐变" } else { "Gradient" },
                PhotoToolKind::Lasso => if is_zh { "套索" } else { "Lasso" },
                PhotoToolKind::MagicWand => if is_zh { "魔棒" } else { "Wand" },
                PhotoToolKind::Crop => if is_zh { "裁切" } else { "Crop" },
                PhotoToolKind::Eyedropper => if is_zh { "吸管" } else { "Picker" },
                PhotoToolKind::SpotHealing => if is_zh { "修复" } else { "Heal" },
                PhotoToolKind::Brush => i18n::t(Key::Brush),
                PhotoToolKind::Pencil => i18n::t(Key::Brush),
                PhotoToolKind::CloneStamp => if is_zh { "仿制图章" } else { "Clone" },
                PhotoToolKind::Eraser => i18n::t(Key::Eraser),
                PhotoToolKind::FloodFill => if is_zh { "油漆桶" } else { "Fill" },
                PhotoToolKind::Text => if is_zh { "文字" } else { "Text" },
                PhotoToolKind::Hand => if is_zh { "抓手" } else { "Hand" },
                PhotoToolKind::Zoom => if is_zh { "缩放" } else { "Zoom" },
            };
            ui.label(
                egui::RichText::new(tool_label)
                    .strong()
                    .color(FluentPalette::TEXT_PRIMARY),
            );
            ui.separator();

            match self.active_tool {
                PhotoToolKind::Brush
                | PhotoToolKind::Pencil
                | PhotoToolKind::Eraser
                | PhotoToolKind::SpotHealing
                | PhotoToolKind::CloneStamp => {
                    ui.label(i18n::t(Key::PsSize));
                    ui.add(
                        egui::Slider::new(&mut self.brush_size_px, 1.0..=200.0).show_value(true),
                    );
                    ui.label(i18n::t(Key::PsHardness));
                    ui.add(
                        egui::Slider::new(&mut self.brush_hardness, 0.0..=1.0).show_value(false),
                    );
                    ui.label(i18n::t(Key::PsOpacity));
                    ui.add(
                        egui::Slider::new(&mut self.brush_opacity, 0.05..=1.0).show_value(false),
                    );
                    ui.checkbox(&mut self.paint_mask, i18n::t(Key::PsAddMask));
                }
                PhotoToolKind::MagicWand | PhotoToolKind::FloodFill => {
                    ui.label(i18n::t(Key::PsTolerance));
                    ui.add(egui::Slider::new(&mut self.wand_tolerance, 0..=128));
                }
                PhotoToolKind::MarqueeRect => {
                    ui.label(egui::RichText::new(format!("{doc_w}×{doc_h}")).monospace());
                    if ui.button(i18n::t(Key::PsEllipseSelect)).clicked() {
                        cmds.push(UiCommand::PhotoSelectEllipse {
                            x: doc_w / 4,
                            y: doc_h / 4,
                            w: doc_w / 2,
                            h: doc_h / 2,
                            op: nle_core::PhotoSelectionOp::Replace,
                        });
                    }
                }
                PhotoToolKind::Text => {
                    ui.text_edit_singleline(&mut self.text_draft);
                    ui.add(egui::DragValue::new(&mut self.text_font_size).range(8.0..=240.0));
                }
                _ => {
                    ui.label(egui::RichText::new(format!("{doc_w}×{doc_h}")).monospace());
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let dock_btn =
                    ui.selectable_label(self.show_right_dock, i18n::t(Key::PsTabLayers));
                if dock_btn.clicked() {
                    self.show_right_dock = !self.show_right_dock;
                }
                if ui.button(i18n::t(Key::PsAddToVideoTimeline)).clicked() {
                    cmds.push(UiCommand::PhotoInsertIntoVideoTimeline);
                }
                if ui.button(i18n::t(Key::SaveAsShort)).clicked() {
                    cmds.push(UiCommand::SaveProjectAs { path: None });
                }
                if ui.button(i18n::t(Key::SaveShort)).clicked() {
                    cmds.push(UiCommand::SaveProjectJson);
                }
                if ui.button(i18n::t(Key::Export)).clicked() {
                    cmds.push(UiCommand::PhotoExportImage {
                        format: self.export_format_idx as u32,
                        quality: self.export_quality as i32,
                    });
                }
                if ui.button("100%").clicked() {
                    self.zoom = 1.0;
                    self.pan_offset = Vec2::ZERO;
                }
            });
        });
    }

    fn render_right_dock(
        &mut self,
        ui: &mut egui::Ui,
        snap: &UiSnapshot,
        cmds: &mut Vec<UiCommand>,
    ) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.dock_tab, PictureDockTab::Color, i18n::t(Key::PsTabColor));
            ui.selectable_value(
                &mut self.dock_tab,
                PictureDockTab::Properties,
                i18n::t(Key::PsTabProps),
            );
            ui.selectable_value(
                &mut self.dock_tab,
                PictureDockTab::Layers,
                i18n::t(Key::PsTabLayers),
            );
            ui.selectable_value(
                &mut self.dock_tab,
                PictureDockTab::History,
                i18n::t(Key::PsTabHistory),
            );
        });
        ui.separator();

        egui::ScrollArea::vertical().show(ui, |ui| match self.dock_tab {
            PictureDockTab::Color => self.render_color_tab(ui, snap),
            PictureDockTab::Properties => self.render_properties_tab(ui, cmds),
            PictureDockTab::Layers => self.render_layers_tab(ui, snap, cmds),
            PictureDockTab::History => self.render_history_tab(ui, snap, cmds),
        });
    }

    fn render_color_tab(&mut self, ui: &mut egui::Ui, snap: &UiSnapshot) {
        ui.label(egui::RichText::new(i18n::t(Key::PsTabColor)).strong());
        let mut color = Color32::from_rgba_unmultiplied(
            self.fg_rgba[0],
            self.fg_rgba[1],
            self.fg_rgba[2],
            self.fg_rgba[3],
        );
        if egui::color_picker::color_picker_color32(ui, &mut color, egui::color_picker::Alpha::Opaque)
        {
            self.fg_rgba = [color.r(), color.g(), color.b(), 255];
        }

        ui.add_space(10.0);
        ui.label(egui::RichText::new(i18n::t(Key::PsHistogram)).strong());
        let (hist_rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 80.0), egui::Sense::hover());
        ui.painter()
            .rect_filled(hist_rect, 4.0, FluentPalette::SURFACE_LAYER2);
        let luma_bins = snap
            .photo_histogram
            .as_ref()
            .map(|h| &h[3])
            .unwrap_or(&[0u32; 256]);
        let max_bin = luma_bins.iter().copied().max().unwrap_or(1).max(1) as f32;
        let bar_w = hist_rect.width() / 64.0;
        for i in 0..64 {
            let sum: u32 = luma_bins[i * 4..(i + 1) * 4].iter().sum();
            let h = ((sum as f32 / 4.0) / max_bin).clamp(0.0, 1.0) * (hist_rect.height() - 6.0);
            let x = hist_rect.left() + (i as f32) * bar_w;
            let bar = Rect::from_min_max(
                Pos2::new(x, hist_rect.bottom() - h - 2.0),
                Pos2::new(x + (bar_w - 0.5).max(1.0), hist_rect.bottom() - 2.0),
            );
            ui.painter()
                .rect_filled(bar, 0.0, Color32::from_rgb(168, 168, 176));
        }
    }

    fn render_properties_tab(&mut self, ui: &mut egui::Ui, cmds: &mut Vec<UiCommand>) {
        ui.label(egui::RichText::new(i18n::t(Key::PsTabProps)).strong());
        ui.add(egui::Slider::new(&mut self.adj_draft.brightness, -1.0..=1.0).text("Brightness"));
        ui.add(egui::Slider::new(&mut self.adj_draft.contrast, -1.0..=1.0).text("Contrast"));
        ui.add(egui::Slider::new(&mut self.adj_draft.saturation, -1.0..=1.0).text("Saturation"));
        if ui.button(i18n::t(Key::PsApplyTransform)).clicked() {
            cmds.push(UiCommand::PhotoSetAdjustment {
                layer_index: self.selected_layer,
                params: self.adj_draft.clone(),
            });
        }

        ui.add_space(8.0);
        ui.separator();
        ui.label(egui::RichText::new(i18n::t(Key::PsFilters)).strong());
        ui.horizontal_wrapped(|ui| {
            if ui.button(i18n::t(Key::PsGaussianBlur)).clicked() {
                cmds.push(UiCommand::PhotoApplyFilter {
                    layer_index: self.selected_layer,
                    filter: PhotoFilterKind::GaussianBlur,
                });
            }
            if ui.button(i18n::t(Key::PsUsmSharpen)).clicked() {
                cmds.push(UiCommand::PhotoApplyFilter {
                    layer_index: self.selected_layer,
                    filter: PhotoFilterKind::UsmSharpen,
                });
            }
            if ui.button(i18n::t(Key::PsHighPass)).clicked() {
                cmds.push(UiCommand::PhotoApplyFilter {
                    layer_index: self.selected_layer,
                    filter: PhotoFilterKind::HighPass,
                });
            }
            if ui.button(i18n::t(Key::PsSubjectCutout)).clicked() {
                cmds.push(UiCommand::PhotoAutoSubjectMask {
                    layer_index: self.selected_layer,
                });
            }
        });

        ui.add_space(8.0);
        ui.separator();
        ui.label(egui::RichText::new(i18n::t(Key::PsAiInpaint)).strong());
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.ai_mode, PhotoAiEditMode::Inpaint, "Inpaint");
            ui.selectable_value(&mut self.ai_mode, PhotoAiEditMode::Outpaint, "Outpaint");
        });
        ui.text_edit_singleline(&mut self.ai_prompt);
        if ui.button(i18n::t(Key::PsAiInpaint)).clicked() {
            cmds.push(UiCommand::PhotoTriggerAiEdit {
                mode: self.ai_mode,
                prompt: self.ai_prompt.clone(),
                use_mock: true,
            });
        }
    }

    fn render_layers_tab(
        &mut self,
        ui: &mut egui::Ui,
        snap: &UiSnapshot,
        cmds: &mut Vec<UiCommand>,
    ) {
        ui.horizontal(|ui| {
            if ui.button("+ Raster").clicked() {
                cmds.push(UiCommand::PhotoAddLayerEx {
                    name: format!("Layer {}", snap.photo_layers.len() + 1),
                    kind: PhotoLayerKind::Raster,
                });
            }
            if ui.button(i18n::t(Key::PsAddAdjust)).clicked() {
                cmds.push(UiCommand::PhotoAddLayerEx {
                    name: "Adjustment".to_string(),
                    kind: PhotoLayerKind::Adjustment,
                });
            }
            if ui.button(i18n::t(Key::PsAddMask)).clicked() {
                cmds.push(UiCommand::PhotoAddMask {
                    layer_index: self.selected_layer,
                    default_white: true,
                });
            }
        });
        ui.add_space(4.0);

        for (idx, layer) in snap.photo_layers.iter().enumerate() {
            let selected = idx == self.selected_layer;
            egui::Frame::NONE
                .fill(if selected {
                    FluentPalette::SURFACE_HOVER
                } else {
                    FluentPalette::SURFACE_LAYER2
                })
                .corner_radius(4.0)
                .inner_margin(egui::Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let mut vis = layer.visible;
                        if ui.checkbox(&mut vis, "").changed() {
                            cmds.push(UiCommand::PhotoSetLayerExt {
                                layer_index: idx,
                                visible: vis,
                                opacity: layer.opacity,
                                fill_opacity: layer.fill_opacity,
                                blend_mode: layer.blend_mode,
                                clip_to_below: layer.clip_to_below,
                                lock_transparent: layer.lock_transparent,
                                lock_position: layer.lock_position,
                                lock_all: layer.lock_all,
                            });
                        }
                        if ui.selectable_label(selected, &layer.name).clicked() {
                            self.selected_layer = idx;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(format!("{:.0}%", layer.opacity * 100.0))
                                    .monospace()
                                    .small()
                                    .color(FluentPalette::TEXT_MUTED),
                            );
                        });
                    });
                });
            ui.add_space(2.0);
        }

        if let Some(layer) = snap.photo_layers.get(self.selected_layer) {
            ui.add_space(6.0);
            let mut op = layer.opacity;
            if ui
                .add(egui::Slider::new(&mut op, 0.0..=1.0).text(i18n::t(Key::PsOpacity)))
                .changed()
            {
                cmds.push(UiCommand::PhotoSetLayerExt {
                    layer_index: self.selected_layer,
                    visible: layer.visible,
                    opacity: op,
                    fill_opacity: layer.fill_opacity,
                    blend_mode: layer.blend_mode,
                    clip_to_below: layer.clip_to_below,
                    lock_transparent: layer.lock_transparent,
                    lock_position: layer.lock_position,
                    lock_all: layer.lock_all,
                });
            }
            let mut bm = PhotoBlendMode::from_u32(layer.blend_mode);
            let blend_name = |m: PhotoBlendMode| -> &'static str {
                match m {
                    PhotoBlendMode::Normal => i18n::t(Key::Normal),
                    PhotoBlendMode::Multiply => i18n::t(Key::Multiply),
                    PhotoBlendMode::Screen => i18n::t(Key::Screen),
                    PhotoBlendMode::Overlay => i18n::t(Key::Overlay),
                    PhotoBlendMode::SoftLight => if i18n::active_locale() == i18n::Locale::ZhCn { "柔光" } else { "SoftLight" },
                    PhotoBlendMode::ColorDodge => if i18n::active_locale() == i18n::Locale::ZhCn { "颜色减淡" } else { "ColorDodge" },
                    _ => i18n::t(Key::Normal),
                }
            };
            egui::ComboBox::from_label(i18n::t(Key::PsBlend))
                .selected_text(blend_name(bm))
                .show_ui(ui, |ui| {
                    for mode in [
                        PhotoBlendMode::Normal,
                        PhotoBlendMode::Multiply,
                        PhotoBlendMode::Screen,
                        PhotoBlendMode::Overlay,
                        PhotoBlendMode::SoftLight,
                        PhotoBlendMode::ColorDodge,
                    ] {
                        if ui
                            .selectable_value(&mut bm, mode, blend_name(mode))
                            .clicked()
                        {
                            cmds.push(UiCommand::PhotoSetLayerExt {
                                layer_index: self.selected_layer,
                                visible: layer.visible,
                                opacity: layer.opacity,
                                fill_opacity: layer.fill_opacity,
                                blend_mode: bm as u32,
                                clip_to_below: layer.clip_to_below,
                                lock_transparent: layer.lock_transparent,
                                lock_position: layer.lock_position,
                                lock_all: layer.lock_all,
                            });
                        }
                    }
                });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button(i18n::t(Key::PsTransformLayer)).clicked() {
                    cmds.push(UiCommand::PhotoTransformLayer {
                        layer_index: self.selected_layer,
                        dx: 0.0,
                        dy: 0.0,
                        scale_x: 1.0,
                        scale_y: 1.0,
                        angle_deg: 0.0,
                        flip_h: false,
                        flip_v: false,
                    });
                }
                if ui.button(i18n::t(Key::PsRemoveMask)).clicked() {
                    cmds.push(UiCommand::PhotoRemoveMask {
                        layer_index: self.selected_layer,
                    });
                }
            });
        }
    }

    fn render_history_tab(
        &mut self,
        ui: &mut egui::Ui,
        snap: &UiSnapshot,
        cmds: &mut Vec<UiCommand>,
    ) {
        ui.label(egui::RichText::new(i18n::t(Key::PsTabHistory)).strong());
        for entry in &snap.photo_history {
            if ui
                .selectable_label(entry.is_current, format!("#{} {}", entry.index, entry.label))
                .clicked()
            {
                cmds.push(UiCommand::PhotoJumpHistory(entry.index));
            }
        }
    }

    fn render_canvas(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        snap: &UiSnapshot,
        cmds: &mut Vec<UiCommand>,
    ) {
        let avail = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(avail, egui::Sense::click_and_drag());
        let painter = ui.painter_at(avail);

        painter.rect_filled(avail, 0.0, Color32::from_rgb(24, 24, 27));

        let (doc_w_u32, doc_h_u32) = snap
            .photo_frame
            .as_ref()
            .map(|f| (f.width.max(1), f.height.max(1)))
            .unwrap_or((1280, 720));
        let doc_w = doc_w_u32 as f32;
        let doc_h = doc_h_u32 as f32;
        let fit_scale = ((avail.width() - 40.0) / doc_w)
            .min((avail.height() - 40.0) / doc_h)
            .clamp(0.1, 4.0);
        let scale = fit_scale * self.zoom;
        let disp_size = Vec2::new(doc_w * scale, doc_h * scale);
        let center = avail.center() + self.pan_offset;
        let doc_rect = Rect::from_center_size(center, disp_size);

        if let Some(frame) = &snap.photo_frame {
            if self.canvas_tex_pts != Some(frame.pts_ticks)
                && frame.rgba.len() == (frame.width * frame.height * 4) as usize
            {
                let img = egui::ColorImage::from_rgba_unmultiplied(
                    [frame.width as usize, frame.height as usize],
                    &frame.rgba,
                );
                self.canvas_texture = Some(ctx.load_texture(
                    "picture_canvas_tex",
                    img,
                    egui::TextureOptions::LINEAR,
                ));
                self.canvas_tex_pts = Some(frame.pts_ticks);
            }
        }

        if let Some(tex) = &self.canvas_texture {
            painter.image(
                tex.id(),
                doc_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        painter.rect_stroke(
            doc_rect,
            0.0,
            Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE),
            egui::StrokeKind::Inside,
        );

        if resp.hovered() {
            let scroll_y = ctx.input(|i| i.smooth_scroll_delta.y);
            if scroll_y.abs() > 0.1 {
                self.zoom = (self.zoom * (1.0 + scroll_y * 0.0015)).clamp(0.1, 12.0);
            }
        }

        let to_doc = |p: Pos2| -> (f32, f32) {
            let x = (p.x - doc_rect.left()) / scale;
            let y = (p.y - doc_rect.top()) / scale;
            (x, y)
        };

        if let Some(pointer_pos) = resp.interact_pointer_pos() {
            let (dx, dy) = to_doc(pointer_pos);
            if resp.drag_started() {
                self.drag_origin_doc = Some(Pos2::new(dx, dy));
                match self.active_tool {
                    PhotoToolKind::Brush
                    | PhotoToolKind::Pencil
                    | PhotoToolKind::Eraser
                    | PhotoToolKind::SpotHealing
                    | PhotoToolKind::CloneStamp => {
                        self.is_painting = true;
                        cmds.push(UiCommand::PhotoStrokeBegin {
                            layer_index: self.selected_layer,
                            x: dx,
                            y: dy,
                            tool: self.active_tool as u32,
                            size_px: self.brush_size_px,
                            hardness: self.brush_hardness,
                            flow: self.brush_flow,
                            opacity: self.brush_opacity,
                            spacing: self.brush_spacing,
                            rgba: self.fg_rgba,
                            paint_mask: self.paint_mask,
                            clone_src: self.clone_src.unwrap_or([0.0, 0.0]),
                            clone_aligned: self.clone_aligned,
                        });
                    }
                    PhotoToolKind::Lasso => {
                        self.lasso_pts.clear();
                        self.lasso_pts.push([dx, dy]);
                    }
                    _ => {}
                }
            } else if resp.dragged() {
                self.drag_current_doc = Some(Pos2::new(dx, dy));
                match self.active_tool {
                    PhotoToolKind::Hand => {
                        self.pan_offset += resp.drag_delta();
                    }
                    PhotoToolKind::Brush
                    | PhotoToolKind::Pencil
                    | PhotoToolKind::Eraser
                    | PhotoToolKind::SpotHealing
                    | PhotoToolKind::CloneStamp => {
                        if self.is_painting {
                            cmds.push(UiCommand::PhotoStrokeMove {
                                x: dx,
                                y: dy,
                                pressure: 1.0,
                            });
                        }
                    }
                    PhotoToolKind::Lasso => {
                        self.lasso_pts.push([dx, dy]);
                    }
                    _ => {}
                }
            } else if resp.drag_stopped() {
                if self.is_painting {
                    self.is_painting = false;
                    cmds.push(UiCommand::PhotoStrokeEnd);
                }
                if let Some(origin) = self.drag_origin_doc.take() {
                    let rx = origin.x.min(dx).max(0.0) as u32;
                    let ry = origin.y.min(dy).max(0.0) as u32;
                    let rw = (dx - origin.x).abs().max(1.0) as u32;
                    let rh = (dy - origin.y).abs().max(1.0) as u32;
                    match self.active_tool {
                        PhotoToolKind::MarqueeRect => cmds.push(UiCommand::PhotoSelectRect {
                            x: rx,
                            y: ry,
                            w: rw,
                            h: rh,
                            op: self.selection_op,
                        }),
                        PhotoToolKind::Crop => cmds.push(UiCommand::PhotoCrop {
                            x: rx,
                            y: ry,
                            w: rw,
                            h: rh,
                        }),
                        PhotoToolKind::Lasso if self.lasso_pts.len() >= 3 => {
                            cmds.push(UiCommand::PhotoSelectLasso {
                                pts: std::mem::take(&mut self.lasso_pts),
                                op: self.selection_op,
                            });
                        }
                        PhotoToolKind::Gradient => cmds.push(UiCommand::PhotoApplyGradient {
                            layer_index: self.selected_layer,
                            x0: origin.x,
                            y0: origin.y,
                            x1: dx,
                            y1: dy,
                            c0: self.fg_rgba,
                            c1: self.bg_rgba,
                            radial: false,
                        }),
                        _ => {}
                    }
                }
                self.drag_current_doc = None;
            } else if resp.clicked() {
                match self.active_tool {
                    PhotoToolKind::Eyedropper => cmds.push(UiCommand::PhotoSampleEyedropper {
                        x: dx.max(0.0) as u32,
                        y: dy.max(0.0) as u32,
                        sample_size: 1,
                    }),
                    PhotoToolKind::MagicWand => cmds.push(UiCommand::PhotoSelectMagicWand {
                        x: dx.max(0.0) as u32,
                        y: dy.max(0.0) as u32,
                        tolerance: self.wand_tolerance,
                        contiguous: true,
                        op: self.selection_op,
                    }),
                    PhotoToolKind::FloodFill => cmds.push(UiCommand::PhotoFloodFill {
                        layer_index: self.selected_layer,
                        x: dx.max(0.0) as u32,
                        y: dy.max(0.0) as u32,
                        rgba: self.fg_rgba,
                        tolerance: self.wand_tolerance,
                        contiguous: true,
                    }),
                    PhotoToolKind::Text => cmds.push(UiCommand::PhotoSetTextLayer {
                        layer_index: self.selected_layer,
                        text: self.text_draft.clone(),
                        font_size_px: self.text_font_size,
                        pos_x: dx,
                        pos_y: dy,
                        rgba: self.fg_rgba,
                    }),
                    PhotoToolKind::Zoom => {
                        self.zoom = (self.zoom * 1.25).min(12.0);
                    }
                    _ => {}
                }
            }
        }

        for &[x0, y0, x1, y1] in &snap.photo_selection_contours {
            let p0 = Pos2::new(doc_rect.left() + x0 * scale, doc_rect.top() + y0 * scale);
            let p1 = Pos2::new(doc_rect.left() + x1 * scale, doc_rect.top() + y1 * scale);
            painter.line_segment([p0, p1], Stroke::new(1.0_f32, Color32::WHITE));
        }

        if let Some(hover_pos) = resp.hover_pos() {
            if matches!(
                self.active_tool,
                PhotoToolKind::Brush
                    | PhotoToolKind::Pencil
                    | PhotoToolKind::Eraser
                    | PhotoToolKind::SpotHealing
                    | PhotoToolKind::CloneStamp
            ) {
                painter.circle_stroke(
                    hover_pos,
                    (self.brush_size_px * 0.5 * scale).max(2.0),
                    Stroke::new(1.0_f32, FluentPalette::ACCENT_FILL),
                );
            }
        }

        let status = format!(
            "{doc_w_u32}×{doc_h_u32} · {:.0}% · {:?}",
            self.zoom * 100.0,
            self.active_tool
        );
        painter.text(
            Pos2::new(avail.left() + 12.0, avail.bottom() - 12.0),
            egui::Align2::LEFT_BOTTOM,
            status,
            egui::FontId::monospace(11.0),
            FluentPalette::TEXT_SECONDARY,
        );
    }
}
