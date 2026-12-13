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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioMainView {
    Arrangement,
    SpectralRepair,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioBottomTab {
    PianoRoll,
    Mixer,
    FxEq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioTool {
    Select,
    Razor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioTimeFormat {
    MinSecMs,
    BarsBeatsTicks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpectralTool {
    Marquee,
    BrushAttenuate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AudioClipDragKind {
    Move,
    TrimLeft,
    TrimRight,
}

#[derive(Debug, Clone)]
struct AudioClipDrag {
    clip_id: nle_core::ClipId,
    orig_track_id: nle_core::TrackId,
    kind: AudioClipDragKind,
    start_pointer: Pos2,
    orig_start_ticks: nle_core::TimeTicks,
    #[allow(dead_code)]
    orig_duration_ticks: nle_core::TimeTicks,
}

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
    pub main_view: AudioMainView,
    pub bottom_tab: AudioBottomTab,
    pub show_bottom_dock: bool,
    pub tool: AudioTool,
    pub snap_enabled: bool,
    pub loop_enabled: bool,
    pub loop_start_secs: f32,
    pub loop_end_secs: f32,
    pub time_format: AudioTimeFormat,
    pub pixels_per_second: f32,
    pub tracks_collapsed: bool,
    pub selected_track_id: Option<nle_core::TrackId>,
    pub selected_clip_id: Option<nle_core::ClipId>,
    pub renaming_track: Option<(nle_core::TrackId, String)>,
    pub master_gain_db: f32,
    pub spectral_tool: SpectralTool,
    clip_drag: Option<AudioClipDrag>,
    audio_pro: crate::audio_pro_panel::AudioProPanelState,
    #[cfg(test)]
    pub last_transport_rect: Rect,
    #[cfg(test)]
    pub last_track_row_rects: Vec<(String, Rect, Rect)>,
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
            main_view: AudioMainView::Arrangement,
            bottom_tab: AudioBottomTab::PianoRoll,
            show_bottom_dock: true,
            tool: AudioTool::Select,
            snap_enabled: true,
            loop_enabled: false,
            loop_start_secs: 0.0,
            loop_end_secs: 8.0,
            time_format: AudioTimeFormat::MinSecMs,
            pixels_per_second: 64.0,
            tracks_collapsed: false,
            selected_track_id: None,
            selected_clip_id: None,
            renaming_track: None,
            master_gain_db: 0.0,
            spectral_tool: SpectralTool::Marquee,
            clip_drag: None,
            audio_pro: Default::default(),
            #[cfg(test)]
            last_transport_rect: Rect::NOTHING,
            #[cfg(test)]
            last_track_row_rects: Vec::new(),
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
        let is_zh = crate::i18n::active_locale() == crate::i18n::Locale::ZhCn;

        // Keyboard shortcuts for Audio DAW
        if !ctx.wants_keyboard_input() {
            ctx.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::V) {
                    self.tool = AudioTool::Select;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::C) {
                    self.tool = AudioTool::Razor;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::Delete) {
                    if let Some(cid) = self.selected_clip_id {
                        let _ = cmd_tx.send(UiCommand::DeleteClip { clip_id: cid });
                        self.selected_clip_id = None;
                    }
                }
            });
        }

        // 1. Dedicated 38px Audio Transport & Tool Bar (strictly single-row, left/center/right)
        let tb_resp = egui::TopBottomPanel::top("au_transport_bar")
            .exact_height(38.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::symmetric(10, 0)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;

                    // Left Zone: Tools + Import + Add Tracks
                    for (tool, icon, tip) in [
                        (AudioTool::Select, Icon::Select, if is_zh { "选择 (V)" } else { "Select (V)" }),
                        (AudioTool::Razor, Icon::Razor, if is_zh { "剃刀切割 (C)" } else { "Razor (C)" }),
                    ] {
                        if ghost_icon_button(ui, icon, self.tool == tool, true, tip).clicked() {
                            self.tool = tool;
                        }
                    }
                    if ghost_icon_button(
                        ui,
                        Icon::Snap,
                        self.snap_enabled,
                        true,
                        if is_zh { "磁力吸附" } else { "Snap" },
                    )
                    .clicked()
                    {
                        self.snap_enabled = !self.snap_enabled;
                    }
                    if secondary_button(
                        ui,
                        Some(Icon::Import),
                        if is_zh { "导入音频" } else { "Import" },
                        true,
                    )
                    .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::ImportAudioWav { path: None });
                    }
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

                    ui.separator();

                    // Center Zone: Transport + Timecode + BPM + Metronome
                    if ghost_icon_button(ui, Icon::StepBack, false, true, if is_zh { "回到开头" } else { "Rewind" })
                        .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::Seek(0));
                    }
                    if ghost_icon_button(
                        ui,
                        if snap.is_playing { Icon::Pause } else { Icon::Play },
                        snap.is_playing,
                        true,
                        if is_zh { "播放/暂停 (Space)" } else { "Play/Pause (Space)" },
                    )
                    .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::TogglePlayback);
                    }
                    if ui
                        .add(egui::Button::new(RichText::new("■").size(11.0).color(FluentPalette::TEXT_SECONDARY)).fill(FluentPalette::SURFACE_LAYER2))
                        .on_hover_text(if is_zh { "停止" } else { "Stop" })
                        .clicked()
                    {
                        if snap.is_playing {
                            let _ = cmd_tx.send(UiCommand::TogglePlayback);
                        }
                        let _ = cmd_tx.send(UiCommand::Seek(0));
                    }
                    // Record button with red dot indicator when active
                    let rec_lbl = if snap.mic_capture_running { "● Rec" } else { "○ Rec" };
                    let rec_col = if snap.mic_capture_running {
                        Color32::from_rgb(0xE5, 0x48, 0x4D)
                    } else {
                        FluentPalette::TEXT_SECONDARY
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(rec_lbl).monospace().size(11.5).color(rec_col))
                                .fill(if snap.mic_capture_running {
                                    Color32::from_rgb(0x3A, 0x1A, 0x1C)
                                } else {
                                    FluentPalette::SURFACE_LAYER2
                                }),
                        )
                        .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::ToggleMicCapture {
                            start: !snap.mic_capture_running,
                        });
                    }
                    if ui
                        .selectable_label(
                            self.loop_enabled,
                            RichText::new(if is_zh { "循环" } else { "Loop" }).size(11.5),
                        )
                        .clicked()
                    {
                        self.loop_enabled = !self.loop_enabled;
                    }

                    // Clickable monospace timecode (MM:SS.mmm <-> Bar:Beat:Tick)
                    let sec = snap.sequence.playhead as f64 / nle_core::TICKS_PER_SECOND as f64;
                    let bpm = snap.sequence.tempo_map.primary_bpm().max(20.0);
                    let tc_str = match self.time_format {
                        AudioTimeFormat::MinSecMs => {
                            let m = (sec / 60.0).floor() as u32;
                            let s = sec % 60.0;
                            format!("{m:02}:{s:06.3}")
                        }
                        AudioTimeFormat::BarsBeatsTicks => {
                            let total_beats = sec * (bpm / 60.0);
                            let (num, _) = snap.sequence.tempo_map.primary_time_signature();
                            let bpb = num.max(1) as f64;
                            let bar = (total_beats / bpb).floor() as u32 + 1;
                            let beat = (total_beats % bpb).floor() as u32 + 1;
                            let tick = ((total_beats.fract()) * 960.0).round() as u32;
                            format!("{bar:03}:{beat}:{tick:03}")
                        }
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(tc_str)
                                    .monospace()
                                    .size(12.0)
                                    .color(FluentPalette::TEXT_PRIMARY),
                            )
                            .fill(FluentPalette::WELL_BG),
                        )
                        .on_hover_text(if is_zh { "点击切换 分:秒.毫秒 / 小节:拍:Tick" } else { "Toggle Min:Sec / Bar:Beat" })
                        .clicked()
                    {
                        self.time_format = match self.time_format {
                            AudioTimeFormat::MinSecMs => AudioTimeFormat::BarsBeatsTicks,
                            AudioTimeFormat::BarsBeatsTicks => AudioTimeFormat::MinSecMs,
                        };
                    }

                    let mut bpm_val = bpm;
                    let (ts_num, ts_den) = snap.sequence.tempo_map.primary_time_signature();
                    if ui
                        .add(
                            egui::DragValue::new(&mut bpm_val)
                                .range(20.0..=300.0)
                                .speed(0.5)
                                .fixed_decimals(1)
                                .suffix(" BPM"),
                        )
                        .changed()
                    {
                        let _ = cmd_tx.send(UiCommand::SetTempo {
                            bpm: bpm_val,
                            numerator: ts_num,
                            denominator: ts_den,
                        });
                    }
                    if ghost_icon_button(
                        ui,
                        Icon::Metronome,
                        snap.sequence.tempo_map.metronome_enabled,
                        true,
                        if is_zh { "节拍器" } else { "Metronome" },
                    )
                    .clicked()
                    {
                        let _ = cmd_tx.send(UiCommand::ToggleMetronome);
                    }

                    // Right Zone: [多轨编曲 | 频谱修复] + Master Level
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        // Stereo L/R live peak meter
                        let (m_rect, _) = ui.allocate_exact_size(Vec2::new(42.0, 14.0), Sense::hover());
                        let mp = ui.painter_at(m_rect);
                        mp.rect_filled(m_rect, CornerRadius::same(2), FluentPalette::WELL_BG);
                        for (ch, lvl) in [(0, snap.audio_meters.peak_l), (1, snap.audio_meters.peak_r)] {
                            let y = m_rect.top() + 2.0 + (ch as f32) * 6.0;
                            let norm = lvl.clamp(0.0, 1.0);
                            let col = if norm > 0.9 {
                                Color32::from_rgb(0xE5, 0x48, 0x4D)
                            } else if norm > 0.7 {
                                Color32::from_rgb(0xD9, 0xB7, 0x3B)
                            } else {
                                Color32::from_rgb(0x46, 0xA7, 0x58)
                            };
                            mp.rect_filled(
                                Rect::from_min_size(Pos2::new(m_rect.left() + 1.0, y), Vec2::new((m_rect.width() - 2.0) * norm, 4.0)),
                                CornerRadius::same(1),
                                col,
                            );
                        }

                        ui.spacing_mut().slider_width = 58.0;
                        ui.add(egui::Slider::new(&mut self.master_gain_db, -48.0..=12.0).show_value(false));

                        crate::widgets::segmented_control(
                            ui,
                            "au_main_view_tabs",
                            &mut self.main_view,
                            &[
                                (AudioMainView::Arrangement, None, if is_zh { "多轨编曲" } else { "Arrange" }),
                                (AudioMainView::SpectralRepair, None, if is_zh { "频谱修复" } else { "Spectral" }),
                            ],
                        );
                    });
                });
            });
        #[cfg(test)]
        {
            self.last_transport_rect = tb_resp.response.rect;
        }
        let _ = tb_resp;

        // 2. Resizable 3-Tab Bottom Workspace (Piano Roll | Mixer | FX & EQ)
        let screen_h = ctx.screen_rect().height();
        let bottom_default_h = (screen_h * 0.36).clamp(210.0, 320.0);
        if self.show_bottom_dock {
            egui::TopBottomPanel::bottom("au_bottom_dock")
                .resizable(true)
                .default_height(bottom_default_h)
                .min_height(185.0)
                .max_height((screen_h * 0.55).max(240.0))
                .frame(
                    Frame::new()
                        .fill(FluentPalette::SURFACE_LAYER1)
                        .inner_margin(egui::Margin::symmetric(10, 6)),
                )
                .show_separator_line(true)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        crate::widgets::segmented_control(
                            ui,
                            "au_bottom_tabs",
                            &mut self.bottom_tab,
                            &[
                                (AudioBottomTab::PianoRoll, None, if is_zh { "钢琴卷帘窗" } else { "Piano Roll" }),
                                (AudioBottomTab::Mixer, None, if is_zh { "调音台" } else { "Mixer" }),
                                (AudioBottomTab::FxEq, None, if is_zh { "效果器与 EQ" } else { "FX & EQ" }),
                            ],
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_button(ui, None, if is_zh { "收起" } else { "Hide" }, true).clicked() {
                                self.show_bottom_dock = false;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    match self.bottom_tab {
                        AudioBottomTab::PianoRoll => {
                            piano_roll.render(ui, snap, selected_clip.or(self.selected_clip_id), cmd_tx);
                        }
                        AudioBottomTab::Mixer => {
                            self.render_mixer_tab(ui, snap, cmd_tx, is_zh);
                        }
                        AudioBottomTab::FxEq => {
                            self.render_fx_eq_tab(ui, snap, cmd_tx, is_zh);
                        }
                    }
                });
        } else {
            egui::TopBottomPanel::bottom("au_bottom_dock_collapsed")
                .exact_height(28.0)
                .frame(
                    Frame::new()
                        .fill(FluentPalette::SURFACE_LAYER1)
                        .inner_margin(egui::Margin::symmetric(10, 2)),
                )
                .show_separator_line(true)
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.label(
                            RichText::new(if is_zh { "底部面板已折叠" } else { "Bottom Dock Collapsed" })
                                .size(11.5)
                                .color(FluentPalette::TEXT_MUTED),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_button(ui, None, if is_zh { "展开底部面板" } else { "Expand Dock" }, true).clicked() {
                                self.show_bottom_dock = true;
                            }
                        });
                    });
                });
        }

        // 3. Central Main Area: Multi-Track Arrangement (Default) OR Spectral Repair
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(FluentPalette::CANVAS_BG)
                    .inner_margin(egui::Margin::same(6)),
            )
            .show(ctx, |ui| match self.main_view {
                AudioMainView::Arrangement => self.render_arrangement_view(ui, snap, cmd_tx, is_zh),
                AudioMainView::SpectralRepair => self.render_spectral_view(ui, snap, cmd_tx, is_zh),
            });
    }

    fn render_arrangement_view(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
        is_zh: bool,
    ) {
        #[cfg(test)]
        self.last_track_row_rects.clear();

        let header_w = 230.0_f32;
        let ruler_h = 26.0_f32;
        let track_h = if self.tracks_collapsed { 44.0_f32 } else { 76.0_f32 };

        // Direct Mouse-Wheel horizontal zoom (matching Video timeline; Shift+Wheel scrolls)
        let area_rect = ui.available_rect_before_wrap();
        if ui.ctx().input(|i| !i.modifiers.shift && i.pointer.hover_pos().is_some_and(|p| area_rect.contains(p)))
            && !ui.ctx().wants_keyboard_input()
        {
            let dy = ui.ctx().input_mut(|i| {
                let d = if i.smooth_scroll_delta.y.abs() > 0.01 { i.smooth_scroll_delta.y } else { i.raw_scroll_delta.y };
                if d.abs() > 0.01 {
                    i.smooth_scroll_delta.y = 0.0;
                    i.raw_scroll_delta.y = 0.0;
                }
                d
            });
            if dy.abs() > 0.01 {
                let factor = 1.12_f32.powf((dy / 40.0).clamp(-3.0, 3.0));
                self.pixels_per_second = (self.pixels_per_second * factor).clamp(12.0, 260.0);
            }
        }

        // Top 26px Alignment Header + Ruler Bar
        let total_secs = (snap.sequence.duration_ticks() as f32 / nle_core::TICKS_PER_SECOND as f32 + 6.0).max(16.0);
        let lanes_w = (total_secs * self.pixels_per_second).max((ui.available_width() - header_w - 8.0).max(200.0));

        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(header_w, ruler_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if secondary_button(
                        ui,
                        None,
                        if self.tracks_collapsed {
                            if is_zh { "展开轨道" } else { "Expand" }
                        } else if is_zh {
                            "折叠轨道"
                        } else {
                            "Collapse"
                        },
                        true,
                    )
                    .clicked()
                    {
                        self.tracks_collapsed = !self.tracks_collapsed;
                    }
                    ui.menu_button(if is_zh { "+ 轨道" } else { "+ Track" }, |ui| {
                        if ui.button(if is_zh { "+ 音频轨" } else { "+ Audio Track" }).clicked() {
                            let _ = cmd_tx.send(UiCommand::TrackInsertAt {
                                index: snap.sequence.tracks.len(),
                                name: format!("A{}", snap.sequence.tracks.len() + 1),
                                kind: nle_core::TrackKind::Audio,
                            });
                            ui.close_menu();
                        }
                        if ui.button(if is_zh { "+ MIDI 轨" } else { "+ MIDI Track" }).clicked() {
                            let _ = cmd_tx.send(UiCommand::AddMidiTrack);
                            ui.close_menu();
                        }
                    });
                },
            );

            let (ruler_rect, ruler_resp) = ui.allocate_exact_size(
                Vec2::new((ui.available_width()).max(120.0), ruler_h),
                Sense::click_and_drag(),
            );
            if ruler_resp.clicked() || ruler_resp.dragged() {
                if let Some(pos) = ruler_resp.interact_pointer_pos() {
                    let s = ((pos.x - ruler_rect.left()) / self.pixels_per_second).max(0.0);
                    let _ = cmd_tx.send(UiCommand::Seek(nle_core::ticks_from_seconds(f64::from(s))));
                }
            }
            let rp = ui.painter_at(ruler_rect);
            rp.rect_filled(ruler_rect, CornerRadius::ZERO, FluentPalette::WELL_BG);
            if self.loop_enabled {
                let lx0 = ruler_rect.left() + self.loop_start_secs * self.pixels_per_second;
                let lx1 = ruler_rect.left() + self.loop_end_secs * self.pixels_per_second;
                rp.rect_filled(
                    Rect::from_min_max(Pos2::new(lx0, ruler_rect.top()), Pos2::new(lx1, ruler_rect.bottom())),
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(180, 180, 195, 36),
                );
            }
            let visible_secs = ((ruler_rect.width() / self.pixels_per_second.max(8.0)).ceil() as i32).max(16);
            let step = if self.pixels_per_second >= 44.0 { 1 } else if self.pixels_per_second >= 22.0 { 2 } else { 5 };
            for s in (0..=visible_secs).step_by(step) {
                let x = ruler_rect.left() + (s as f32) * self.pixels_per_second;
                rp.line_segment(
                    [Pos2::new(x, ruler_rect.bottom() - 8.0), Pos2::new(x, ruler_rect.bottom())],
                    Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG),
                );
                rp.text(
                    Pos2::new(x + 3.0, ruler_rect.top() + 4.0),
                    egui::Align2::LEFT_TOP,
                    format!("{s:02}s"),
                    FontId::monospace(10.0),
                    FluentPalette::TEXT_SECONDARY,
                );
            }
            let ph_x = ruler_rect.left()
                + (snap.sequence.playhead as f32 / nle_core::TICKS_PER_SECOND as f32) * self.pixels_per_second;
            rp.line_segment(
                [Pos2::new(ph_x, ruler_rect.top()), Pos2::new(ph_x, ruler_rect.bottom())],
                Stroke::new(1.5_f32, Color32::WHITE),
            );
        });

        // Synchronized Vertical Scroll Area for Aligned Track Headers (230px) + Multi-Track Lanes
        let audio_tracks: Vec<&nle_core::Track> = snap
            .sequence
            .tracks
            .iter()
            .filter(|t| matches!(t.kind, nle_core::TrackKind::Audio | nle_core::TrackKind::Midi))
            .collect();

        egui::ScrollArea::vertical()
            .id_salt("au_multitrack_vscroll")
            .show(ui, |ui| {
                let total_h = (audio_tracks.len() as f32) * track_h + 12.0;
                let (full_rect, _) = ui.allocate_exact_size(
                    Vec2::new(header_w + lanes_w.min(ui.available_width() - header_w).max(240.0), total_h.max(120.0)),
                    Sense::hover(),
                );
                let lane_left = full_rect.left() + header_w;
                let lane_vis_w = (full_rect.right() - lane_left).max(160.0);
                let painter = ui.painter().clone();

                for (t_idx, track) in audio_tracks.iter().enumerate() {
                    let y0 = full_rect.top() + (t_idx as f32) * track_h;
                    let header_rect = Rect::from_min_size(Pos2::new(full_rect.left(), y0), Vec2::new(header_w - 4.0, track_h - 3.0));
                    let lane_rect = Rect::from_min_size(Pos2::new(lane_left, y0), Vec2::new(lane_vis_w, track_h - 3.0));

                    #[cfg(test)]
                    self.last_track_row_rects.push((track.name.clone(), header_rect, lane_rect));

                    let is_sel = self.selected_track_id == Some(track.id);
                    painter.rect_filled(header_rect, CornerRadius::same(4), FluentPalette::SURFACE_LAYER2);
                    painter.rect_stroke(
                        header_rect,
                        CornerRadius::same(4),
                        Stroke::new(
                            1.0_f32,
                            if is_sel { FluentPalette::TEXT_PRIMARY } else { FluentPalette::STROKE_SUBTLE },
                        ),
                        StrokeKind::Inside,
                    );
                    // 3px left type color bar (teal for Audio, indigo for MIDI)
                    let accent = if track.kind == nle_core::TrackKind::Midi {
                        Color32::from_rgb(0x8B, 0x7C, 0xE8)
                    } else {
                        Color32::from_rgb(0x3C, 0xAE, 0xA3)
                    };
                    painter.rect_filled(
                        Rect::from_min_size(header_rect.min, Vec2::new(3.0, header_rect.height())),
                        CornerRadius::same(2),
                        accent,
                    );

                    // Track Header UI Controls
                    let mut h_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(header_rect.shrink2(Vec2::new(8.0, 4.0)))
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    h_ui.spacing_mut().item_spacing.y = 2.0;
                    h_ui.horizontal(|ui| {
                        let is_renaming = self
                            .renaming_track
                            .as_ref()
                            .is_some_and(|(tid, _)| *tid == track.id);
                        if is_renaming {
                            if let Some((_, ref mut draft)) = self.renaming_track {
                                let resp = ui.add(
                                    egui::TextEdit::singleline(draft).desired_width(82.0),
                                );
                                if resp.lost_focus()
                                    || ui.input(|i| i.key_pressed(egui::Key::Enter))
                                {
                                    let new_name = draft.trim().to_string();
                                    if !new_name.is_empty() {
                                        let _ = cmd_tx.send(UiCommand::TrackRename {
                                            track_id: track.id,
                                            new_name,
                                        });
                                    }
                                    self.renaming_track = None;
                                } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                    self.renaming_track = None;
                                }
                            }
                        } else {
                            let name_resp = ui.add(
                                egui::Label::new(
                                    RichText::new(&track.name)
                                        .strong()
                                        .size(12.0)
                                        .color(FluentPalette::TEXT_PRIMARY),
                                )
                                .truncate()
                                .sense(Sense::click()),
                            );
                            if name_resp.clicked() {
                                self.selected_track_id = Some(track.id);
                            }
                            if name_resp.double_clicked() {
                                self.renaming_track = Some((track.id, track.name.clone()));
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            for (lbl, active, active_bg, cmd) in [
                                ("FX", false, FluentPalette::SURFACE_LAYER1, None),
                                ("R", track.record_armed, Color32::from_rgb(0xC9, 0x3B, 0x41), Some(UiCommand::ToggleTrackRecordArm { track_id: track.id })),
                                ("S", track.mixer.solo, Color32::from_rgb(0xB8, 0x94, 0x24), Some(UiCommand::TrackSetState { track_id: track.id, visible: None, muted: None, solo: Some(!track.mixer.solo), locked: None, sync_locked: None, patch_target: None, height_px: None })),
                                ("M", track.muted, Color32::from_rgb(0xC8, 0x6E, 0x1E), Some(UiCommand::ToggleTrackMute(track.id))),
                            ] {
                                let btn = egui::Button::new(RichText::new(lbl).monospace().size(10.5).color(if active { Color32::WHITE } else { FluentPalette::TEXT_SECONDARY }))
                                    .fill(if active { active_bg } else { FluentPalette::WELL_BG })
                                    .min_size(Vec2::new(20.0, 18.0));
                                if ui.add(btn).clicked() {
                                    self.selected_track_id = Some(track.id);
                                    if let Some(c) = cmd {
                                        let _ = cmd_tx.send(c);
                                    } else {
                                        self.bottom_tab = AudioBottomTab::FxEq;
                                        self.show_bottom_dock = true;
                                    }
                                }
                            }
                        });
                    });

                    if !self.tracks_collapsed {
                        h_ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let mut gain = track.mixer.gain_db;
                            ui.spacing_mut().slider_width = 76.0;
                            let g_resp = ui.add(egui::Slider::new(&mut gain, -48.0..=12.0).show_value(false));
                            if g_resp.double_clicked() {
                                gain = 0.0;
                            }
                            if g_resp.changed() || g_resp.double_clicked() {
                                let mut m = track.mixer.clone();
                                m.gain_db = gain;
                                let _ = cmd_tx.send(UiCommand::SetTrackAudioMixer { track_id: track.id, mixer: m });
                            }
                            ui.label(RichText::new(format!("{gain:+.0}dB")).monospace().size(10.0).color(FluentPalette::TEXT_MUTED));
                            if track.kind == nle_core::TrackKind::Midi {
                                const PRESET_SHORT: [&str; 12] = [
                                    "Piano", "EP", "Pad", "Guitar", "Bass", "Brass", "Strings", "Bell", "Lead", "Organ", "LoFi", "808",
                                ];
                                let p_lbl = PRESET_SHORT.get(snap.active_midi_preset as usize).copied().unwrap_or("Piano");
                                egui::ComboBox::from_id_salt(("au_hdr_preset", track.id))
                                    .selected_text(RichText::new(p_lbl).size(10.0))
                                    .width(56.0)
                                    .show_ui(ui, |ui| {
                                        for (idx, pname) in PRESET_SHORT.iter().enumerate() {
                                            if ui.selectable_label(snap.active_midi_preset as usize == idx, *pname).clicked() {
                                                let _ = cmd_tx.send(UiCommand::SelectMidiInstrumentPreset { preset_index: idx as u32 });
                                            }
                                        }
                                    });
                            }
                        });
                    }

                    // Track header right-click context menu (matching Video timeline)
                    let hdr_ctx_resp = ui.interact(header_rect, ui.id().with(("au_hdr_ctx", track.id)), Sense::click());
                    let track_count = snap.sequence.tracks.len();
                    let seq_idx = snap.sequence.tracks.iter().position(|t| t.id == track.id).unwrap_or(0);
                    hdr_ctx_resp.context_menu(|ui| {
                        if ui.button(if is_zh { "上方插入音频轨" } else { "Insert Audio Above" }).clicked() {
                            let _ = cmd_tx.send(UiCommand::TrackInsertAt {
                                index: seq_idx,
                                name: format!("A{}", track_count + 1),
                                kind: nle_core::TrackKind::Audio,
                            });
                            ui.close_menu();
                        }
                        if ui.button(if is_zh { "下方插入 MIDI 轨" } else { "Insert MIDI Below" }).clicked() {
                            let _ = cmd_tx.send(UiCommand::TrackInsertAt {
                                index: seq_idx + 1,
                                name: format!("M{}", track_count + 1),
                                kind: nle_core::TrackKind::Midi,
                            });
                            ui.close_menu();
                        }
                        if ui.button(if is_zh { "重命名轨道" } else { "Rename Track" }).clicked() {
                            self.renaming_track = Some((track.id, track.name.clone()));
                            ui.close_menu();
                        }
                        if seq_idx > 0 && ui.button(if is_zh { "上移轨道" } else { "Move Up" }).clicked() {
                            let _ = cmd_tx.send(UiCommand::TrackReorder {
                                from_index: seq_idx,
                                to_index: seq_idx - 1,
                            });
                            ui.close_menu();
                        }
                        if seq_idx + 1 < track_count && ui.button(if is_zh { "下移轨道" } else { "Move Down" }).clicked() {
                            let _ = cmd_tx.send(UiCommand::TrackReorder {
                                from_index: seq_idx,
                                to_index: seq_idx + 1,
                            });
                            ui.close_menu();
                        }
                        if track_count > 1 && ui.button(if is_zh { "删除轨道" } else { "Delete Track" }).clicked() {
                            let _ = cmd_tx.send(UiCommand::TrackDelete { track_id: track.id, force: true });
                            ui.close_menu();
                        }
                    });

                    // Track Lane Background & Grid
                    painter.rect_filled(
                        lane_rect,
                        CornerRadius::same(4),
                        if t_idx % 2 == 0 { Color32::from_rgb(19, 19, 22) } else { Color32::from_rgb(23, 23, 27) },
                    );
                    for clip in &track.clips {
                        let x0 = lane_rect.left() + (clip.timeline_start as f32 / nle_core::TICKS_PER_SECOND as f32) * self.pixels_per_second;
                        let cw = ((clip.duration as f32 / nle_core::TICKS_PER_SECOND as f32) * self.pixels_per_second).max(16.0);
                        let c_rect = Rect::from_min_size(Pos2::new(x0, lane_rect.top() + 3.0), Vec2::new(cw, lane_rect.height() - 6.0));
                        let c_sel = self.selected_clip_id == Some(clip.id);
                        let c_fill = if matches!(clip.kind, nle_core::ClipKind::Midi(_)) {
                            Color32::from_rgb(44, 40, 68)
                        } else {
                            Color32::from_rgb(32, 54, 54)
                        };
                        painter.rect_filled(c_rect, CornerRadius::same(4), c_fill);
                        painter.rect_stroke(
                            c_rect,
                            CornerRadius::same(4),
                            Stroke::new(if c_sel { 1.5_f32 } else { 1.0_f32 }, if c_sel { Color32::WHITE } else { accent }),
                            StrokeKind::Inside,
                        );
                        painter.text(
                            Pos2::new(c_rect.left() + 6.0, c_rect.top() + 3.0),
                            egui::Align2::LEFT_TOP,
                            &clip.name,
                            FontId::proportional(11.0),
                            FluentPalette::TEXT_PRIMARY,
                        );

                        // Clip interactions (click select, razor split, drag move, double-click open)
                        let c_resp = ui.interact(c_rect, ui.id().with(("au_clip", clip.id)), Sense::click_and_drag());
                        if c_resp.clicked() {
                            self.selected_clip_id = Some(clip.id);
                            self.selected_track_id = Some(track.id);
                            if self.tool == AudioTool::Razor {
                                if let Some(pos) = c_resp.interact_pointer_pos() {
                                    let rel_s = ((pos.x - lane_rect.left()) / self.pixels_per_second).max(0.0);
                                    let _ = cmd_tx.send(UiCommand::SplitClip {
                                        clip_id: clip.id,
                                        split_pts: nle_core::ticks_from_seconds(f64::from(rel_s)),
                                    });
                                }
                            }
                        }
                        if c_resp.double_clicked() {
                            self.selected_clip_id = Some(clip.id);
                            if matches!(clip.kind, nle_core::ClipKind::Midi(_)) {
                                self.bottom_tab = AudioBottomTab::PianoRoll;
                                self.show_bottom_dock = true;
                            } else {
                                self.main_view = AudioMainView::SpectralRepair;
                            }
                        }
                        if c_resp.drag_started() && self.tool == AudioTool::Select {
                            if let Some(pos) = c_resp.interact_pointer_pos() {
                                let kind = if (pos.x - c_rect.left()).abs() <= 7.0 {
                                    AudioClipDragKind::TrimLeft
                                } else if (c_rect.right() - pos.x).abs() <= 7.0 {
                                    AudioClipDragKind::TrimRight
                                } else {
                                    AudioClipDragKind::Move
                                };
                                self.clip_drag = Some(AudioClipDrag {
                                    clip_id: clip.id,
                                    orig_track_id: track.id,
                                    kind,
                                    start_pointer: pos,
                                    orig_start_ticks: clip.timeline_start,
                                    orig_duration_ticks: clip.duration,
                                });
                            }
                        }
                        if c_resp.drag_stopped() {
                            if let Some(drag) = self.clip_drag.take() {
                                if let Some(pos) = c_resp.interact_pointer_pos() {
                                    let dt_s = (pos.x - drag.start_pointer.x) / self.pixels_per_second;
                                    let dt_ticks = nle_core::ticks_from_seconds(f64::from(dt_s));
                                    match drag.kind {
                                        AudioClipDragKind::Move => {
                                            let new_start = (drag.orig_start_ticks + dt_ticks).max(0);
                                            let _ = cmd_tx.send(UiCommand::MoveClip {
                                                clip_id: drag.clip_id,
                                                target_track_id: drag.orig_track_id,
                                                new_start,
                                            });
                                        }
                                        AudioClipDragKind::TrimLeft => {
                                            let _ = cmd_tx.send(UiCommand::RippleTrim {
                                                clip_id: drag.clip_id,
                                                edge: nle_core::TrimEdge::In,
                                                delta: dt_ticks,
                                                ripple_all_unlocked_tracks: false,
                                            });
                                        }
                                        AudioClipDragKind::TrimRight => {
                                            let _ = cmd_tx.send(UiCommand::RippleTrim {
                                                clip_id: drag.clip_id,
                                                edge: nle_core::TrimEdge::Out,
                                                delta: dt_ticks,
                                                ripple_all_unlocked_tracks: false,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                        let is_midi_clip = matches!(clip.kind, nle_core::ClipKind::Midi(_));
                        c_resp.context_menu(|ui| {
                            if ui.button(if is_zh { "在播放头切割" } else { "Split at Playhead" }).clicked() {
                                let _ = cmd_tx.send(UiCommand::SplitClip {
                                    clip_id: clip.id,
                                    split_pts: snap.sequence.playhead,
                                });
                                ui.close_menu();
                            }
                            if ui.button(if is_zh { "删除片段" } else { "Delete Clip" }).clicked() {
                                let _ = cmd_tx.send(UiCommand::DeleteClip { clip_id: clip.id });
                                ui.close_menu();
                            }
                            if is_midi_clip {
                                if ui.button(if is_zh { "在钢琴卷帘窗编辑" } else { "Edit in Piano Roll" }).clicked() {
                                    self.selected_clip_id = Some(clip.id);
                                    self.bottom_tab = AudioBottomTab::PianoRoll;
                                    self.show_bottom_dock = true;
                                    ui.close_menu();
                                }
                            } else if ui.button(if is_zh { "在频谱中修复" } else { "Repair in Spectral" }).clicked() {
                                self.selected_clip_id = Some(clip.id);
                                self.main_view = AudioMainView::SpectralRepair;
                                ui.close_menu();
                            }
                        });
                    }
                }

                // Playhead vertical line spanning all tracks
                let ph_x = lane_left + (snap.sequence.playhead as f32 / nle_core::TICKS_PER_SECOND as f32) * self.pixels_per_second;
                if ph_x >= lane_left && ph_x <= full_rect.right() {
                    painter.line_segment(
                        [Pos2::new(ph_x, full_rect.top()), Pos2::new(ph_x, full_rect.bottom())],
                        Stroke::new(1.5_f32, Color32::WHITE),
                    );
                }
            });
    }

    fn render_spectral_view(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
        is_zh: bool,
    ) {
        // Dedicated 34px Spectral Action Bar
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            panel_section_header(ui, t(I18nKey::SpectralDisplay));
            for (tool, lbl) in [
                (SpectralTool::Marquee, if is_zh { "矩形框选" } else { "Marquee" }),
                (SpectralTool::BrushAttenuate, if is_zh { "画笔衰减" } else { "Brush" }),
            ] {
                if ui.selectable_label(self.spectral_tool == tool, lbl).clicked() {
                    self.spectral_tool = tool;
                }
            }
            if secondary_button(ui, Some(Icon::Audio), t(I18nKey::CaptureNoisePrint), true).clicked() {
                let _ = cmd_tx.send(UiCommand::CaptureAudioNoisePrint);
            }
            if primary_cta_button(ui, Some(Icon::Sliders), t(I18nKey::ApplySpectralDenoise), snap.noise_print_captured, true).clicked() {
                let _ = cmd_tx.send(UiCommand::ApplyAudioSpectralDenoise { strength: self.denoise_strength });
            }
            ui.spacing_mut().slider_width = 72.0;
            ui.add(egui::Slider::new(&mut self.attenuation_db, -48.0..=-6.0).suffix(" dB"));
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

        let avail = ui.available_size();
        let spec_size = Vec2::new(avail.x.max(200.0), avail.y.max(140.0));
        let (rect, resp) = ui.allocate_exact_size(spec_size, Sense::click_and_drag());
        let painter = ui.painter_at(rect);

        painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(11, 11, 14));
        if let Some(tex) = &self.spectrogram_tex {
            painter.image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        painter.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE), StrokeKind::Inside);

        for &khz in &[2.0_f32, 6.0, 12.0, 18.0] {
            let y = rect.top() + (1.0 - khz / 24.0) * rect.height();
            painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(0.5_f32, Color32::from_rgb(56, 56, 64)));
            painter.text(Pos2::new(rect.left() + 8.0, y - 3.0), egui::Align2::LEFT_BOTTOM, format!("{khz:.0} kHz"), FontId::monospace(10.0), FluentPalette::TEXT_SECONDARY);
        }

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
            Pos2::new(rect.left() + self.sel_start_norm * rect.width(), rect.top() + (1.0 - self.sel_max_hz / 24000.0) * rect.height()),
            Pos2::new(rect.left() + self.sel_end_norm * rect.width(), rect.top() + (1.0 - self.sel_min_hz / 24000.0) * rect.height()),
        );
        painter.rect_stroke(box_rect, CornerRadius::same(2), Stroke::new(1.5_f32, FluentPalette::CLIP_AI_PENDING_ACCENT), StrokeKind::Inside);
    }

    fn render_mixer_tab(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
        is_zh: bool,
    ) {
        ui.horizontal(|ui| {
            let tracks: Vec<&nle_core::Track> = snap
                .sequence
                .tracks
                .iter()
                .filter(|t| matches!(t.kind, nle_core::TrackKind::Audio | nle_core::TrackKind::Midi))
                .collect();
            let avail_w = (ui.available_width() - 188.0).max(200.0);
            ui.allocate_ui_with_layout(
                Vec2::new(avail_w, ui.available_height()),
                egui::Layout::left_to_right(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::horizontal().id_salt("au_mixer_hscroll").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for track in tracks {
                                Frame::new()
                                    .fill(FluentPalette::SURFACE_LAYER2)
                                    .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(egui::Margin::same(6))
                                    .show(ui, |ui| {
                                        ui.set_width(88.0);
                                        ui.label(RichText::new(&track.name).strong().size(11.5).color(FluentPalette::TEXT_PRIMARY));
                                        let mut gain = track.mixer.gain_db;
                                        ui.add(egui::Slider::new(&mut gain, -48.0..=12.0).vertical().show_value(false));
                                        if gain != track.mixer.gain_db {
                                            let mut m = track.mixer.clone();
                                            m.gain_db = gain;
                                            let _ = cmd_tx.send(UiCommand::SetTrackAudioMixer { track_id: track.id, mixer: m });
                                        }
                                        ui.label(RichText::new(format!("{gain:+.1} dB")).monospace().size(10.0).color(FluentPalette::TEXT_SECONDARY));
                                    });
                            }
                        });
                    });
                },
            );

            // Pinned Master & EBU R128 Loudness Strip
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER2)
                .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(164.0);
                    panel_section_header(ui, if is_zh { "Master · 响度" } else { "Master · LUFS" });
                    let lufs = snap.loudness;
                    draw_lufs_row(ui, t(I18nKey::Integrated), lufs.integrated_lufs, "LUFS", -48.0, 0.0);
                    draw_lufs_row(ui, t(I18nKey::ShortTerm), lufs.short_term_lufs, "LUFS", -48.0, 0.0);
                    draw_lufs_row(ui, t(I18nKey::TruePeak), lufs.true_peak_dbtp, "dBTP", -36.0, 0.0);
                });
        });
    }

    fn render_fx_eq_tab(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        cmd_tx: &Sender<UiCommand>,
        is_zh: bool,
    ) {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new((ui.available_width() - 190.0).max(220.0), ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    crate::audio_pro_panel::render_audio_pro_panel(ui, &mut self.audio_pro, snap, cmd_tx);
                },
            );
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER2)
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(170.0);
                    panel_section_header(ui, if is_zh { "导入与导出" } else { "Import & Export" });
                    ui.add_space(4.0);
                    if secondary_button(ui, Some(Icon::Import), t(I18nKey::ImportWav), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::ImportAudioWav { path: None });
                    }
                    if secondary_button(ui, Some(Icon::Export), t(I18nKey::ExportWav), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::ExportAudioWav { path: None });
                    }
                    if secondary_button(ui, Some(Icon::Encoder), t(I18nKey::SendEncoderShort), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::EncoderSendAudioBuffer {
                            preset_id: "wav_48k_24bit_master".to_string(),
                        });
                    }
                });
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
