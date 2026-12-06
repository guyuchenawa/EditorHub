//! Premiere-class multi-pane NLE workspace styled with Windows 11 / WinUI 3 Fluent Dark aesthetics.

use std::collections::HashMap;

use crossbeam_channel::Sender;
use egui::{
    Align, Color32, ColorImage, CornerRadius, FontId, Frame, Key, Layout, Modifiers, Pos2, Rect,
    RichText, Sense, Stroke, TextureHandle, TextureOptions, Ui, Vec2,
};
use nle_core::{
    format_timecode, seconds_from_ticks, ticks_from_seconds, AiGenerationMode, BlendMode, Clip,
    ClipId, ClipKind, ColorGradeParams, HslSecondaryParams, TimeTicks, TrackKind, TrimEdge,
    WorkspaceMode, TICKS_PER_SECOND,
};
use serde_json::{Map, Value};

use crate::commands::{
    AiFrameSlot, AppScreen, ParamFieldView, ParamKindView, PluginSummaryView, PreviewFrame,
    TimelineTool, UiCommand, UiSnapshot,
};
use crate::encoder_view::EncoderWorkspaceState;
use crate::home::HomeHubState;
use crate::icons::Icon;
use crate::piano_roll::PianoRollState;
use crate::studio_views::{AudioWorkspaceState, PhotoWorkspaceState};
use crate::theme::{apply_windows_fluent_theme, FluentPalette, LayoutMetrics};
use crate::widgets::{
    ghost_icon_button, ghost_icon_text_button, hairline_divider, inline_pill_badge,
    inspector_slider, panel_section_header, primary_cta_button, secondary_button, segmented_control,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightPanelTab {
    AiPlugins,
    AudioMixer,
    Subtitles,
    Ecosystem,
}

pub struct NleWorkspaceUi {
    cmd_tx: Sender<UiCommand>,
    theme_applied: bool,
    tool: TimelineTool,
    selected_clip: Option<ClipId>,
    pixels_per_second: f32,
    preview_texture: Option<TextureHandle>,
    last_preview_pts: Option<TimeTicks>,

    // AI Plugin Panel local form state (never persisted to .proj)
    selected_plugin_idx: usize,
    api_key_draft: String,
    base_url_draft: String,
    ai_mode: AiGenerationMode,
    use_mock_transport: bool,
    plugin_param_drafts: HashMap<String, Map<String, Value>>,

    // Timeline drag & Phase 2 trim state
    dragging_clip: Option<(ClipId, nle_core::TrackId, TimeTicks, f32)>,
    dragging_trim: Option<(ClipId, TimelineTool, TrimEdge, f32)>,
    ripple_edge: TrimEdge,
    ripple_all_unlocked_tracks: bool,
    snap_enabled: bool,
    show_shortcuts_modal: bool,
    show_left_panel: bool,
    show_right_panel: bool,
    right_tab: RightPanelTab,
    workspace_mode: WorkspaceMode,
    show_piano_roll: bool,
    piano_roll: PianoRollState,
    audio_ws: AudioWorkspaceState,
    photo_ws: PhotoWorkspaceState,
    encoder_ws: EncoderWorkspaceState,
    home_hub: HomeHubState,
    #[cfg(test)]
    pub tool_button_rects: HashMap<TimelineTool, Rect>,
}

impl NleWorkspaceUi {
    pub fn new(cmd_tx: Sender<UiCommand>) -> Self {
        Self {
            cmd_tx,
            theme_applied: false,
            tool: TimelineTool::Select,
            selected_clip: None,
            pixels_per_second: 72.0,
            preview_texture: None,
            last_preview_pts: None,
            selected_plugin_idx: 0,
            api_key_draft: String::new(),
            base_url_draft: String::new(),
            ai_mode: AiGenerationMode::TextToVideo,
            use_mock_transport: true,
            plugin_param_drafts: HashMap::new(),
            dragging_clip: None,
            dragging_trim: None,
            ripple_edge: TrimEdge::Out,
            ripple_all_unlocked_tracks: false,
            snap_enabled: true,
            show_shortcuts_modal: false,
            show_left_panel: true,
            show_right_panel: true,
            right_tab: RightPanelTab::AiPlugins,
            workspace_mode: WorkspaceMode::Video,
            show_piano_roll: false,
            piano_roll: PianoRollState::default(),
            audio_ws: AudioWorkspaceState::default(),
            photo_ws: PhotoWorkspaceState::default(),
            encoder_ws: EncoderWorkspaceState::default(),
            home_hub: HomeHubState::default(),
            #[cfg(test)]
            tool_button_rects: HashMap::new(),
        }
    }

    pub fn set_workspace_mode(&mut self, mode: WorkspaceMode) {
        self.workspace_mode = mode;
    }

    pub fn workspace_mode(&self) -> WorkspaceMode {
        self.workspace_mode
    }

    pub fn set_show_piano_roll(&mut self, show: bool) {
        self.show_piano_roll = show;
    }

    pub fn set_panels_visible(&mut self, left: bool, right: bool) {
        self.show_left_panel = left;
        self.show_right_panel = right;
        self.audio_ws.show_right_panel = right;
        self.photo_ws.show_left_panel = left;
        self.photo_ws.show_right_panel = right;
        self.encoder_ws.show_left_panel = left;
    }

    pub fn set_right_tab(&mut self, tab: RightPanelTab) {
        self.right_tab = tab;
    }

    pub fn tool(&self) -> TimelineTool {
        self.tool
    }

    pub fn set_tool(&mut self, tool: TimelineTool) {
        self.tool = tool;
    }

    pub fn select_clip(&mut self, clip_id: Option<ClipId>) {
        self.selected_clip = clip_id;
    }

    pub fn set_ai_mode(&mut self, mode: AiGenerationMode) {
        self.ai_mode = mode;
    }

    fn emit(&self, cmd: UiCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    /// Main non-blocking UI frame draw (`< 8ms` target).
    pub fn render(&mut self, ctx: &egui::Context, snap: &UiSnapshot) {
        if !self.theme_applied {
            apply_windows_fluent_theme(ctx);
            self.theme_applied = true;
        }

        match snap.app_screen {
            AppScreen::Home => {
                self.home_hub.render(ctx, snap, &self.cmd_tx);
                return;
            }
            AppScreen::Workspace(mode) => {
                self.workspace_mode = mode;
            }
        }

        self.handle_keyboard_shortcuts(ctx, snap);
        self.sync_preview_texture(ctx, snap.preview_frame.as_ref());

        self.render_top_menu_and_toolbar(ctx, snap);
        match self.workspace_mode {
            WorkspaceMode::Video => {
                self.render_bottom_timeline(ctx, snap);
                if self.show_piano_roll {
                    egui::TopBottomPanel::bottom("nle_piano_roll_panel")
                        .resizable(true)
                        .default_height(260.0)
                        .min_height(180.0)
                        .frame(
                            Frame::new()
                                .fill(FluentPalette::SURFACE_LAYER1)
                                .inner_margin(egui::Margin::same(10)),
                        )
                        .show_separator_line(true)
                        .show(ctx, |ui| {
                            self.piano_roll
                                .render(ui, snap, self.selected_clip, &self.cmd_tx);
                        });
                }
                self.render_left_media_bin(ctx, snap);
                self.render_right_ai_plugin_panel(ctx, snap);
                self.render_center_program_monitor(ctx, snap);
            }
            WorkspaceMode::Audio => {
                self.audio_ws.render(
                    ctx,
                    snap,
                    &mut self.piano_roll,
                    self.selected_clip,
                    &self.cmd_tx,
                );
            }
            WorkspaceMode::Picture => {
                self.photo_ws.render(ctx, snap, &self.cmd_tx);
            }
            WorkspaceMode::Encoder => {
                self.encoder_ws.render(ctx, snap, &self.cmd_tx);
            }
        }

        if self.show_shortcuts_modal {
            egui::Window::new("Keyboard Shortcuts (Windows)")
                .collapsible(false)
                .resizable(false)
                .open(&mut self.show_shortcuts_modal)
                .show(ctx, |ui| {
                    egui::Grid::new("shortcuts_grid").striped(true).show(ui, |ui| {
                        for (k, desc) in [
                            ("Space", "Play / Pause"),
                            ("V", "Select / Move Tool"),
                            ("C", "Razor Split Tool"),
                            ("B", "Ripple Trim Tool"),
                            ("N", "Roll Edit Tool"),
                            ("Y", "Slip Tool"),
                            ("U", "Slide Tool"),
                            ("Left / Right", "Step 1 Frame"),
                            ("S", "Toggle Magnetic Snap"),
                            ("Ctrl + 0", "Return to Home Hub"),
                            ("Ctrl + 1 / 2 / 3 / 4", "Switch Video / Audio / Picture / Encoder"),
                            ("Ctrl + Shift + M", "Send Active Workspace to Media Encoder"),
                            ("Ctrl + Z", "Undo"),
                            ("Ctrl + Y / Ctrl + Shift + Z", "Redo"),
                            ("Ctrl + S", "Save .proj JSON"),
                            ("Delete", "Delete Selected Clip"),
                        ] {
                            ui.label(RichText::new(k).monospace().color(FluentPalette::ACCENT_LIGHT));
                            ui.label(desc);
                            ui.end_row();
                        }
                    });
                });
        }
    }

    fn handle_keyboard_shortcuts(&mut self, ctx: &egui::Context, snap: &UiSnapshot) {
        if ctx.wants_keyboard_input() {
            return;
        }
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Z)
                || i.consume_key(Modifiers::CTRL, Key::Y)
            {
                self.emit(UiCommand::Redo);
            } else if i.consume_key(Modifiers::CTRL, Key::Z) {
                self.emit(UiCommand::Undo);
            }
            if i.consume_key(Modifiers::NONE, Key::Space) {
                self.emit(UiCommand::TogglePlayback);
            }
            if i.consume_key(Modifiers::NONE, Key::V) {
                self.tool = TimelineTool::Select;
            }
            if i.consume_key(Modifiers::NONE, Key::C) {
                self.tool = TimelineTool::Razor;
            }
            if i.consume_key(Modifiers::NONE, Key::B) {
                self.tool = TimelineTool::RippleTrim;
            }
            if i.consume_key(Modifiers::NONE, Key::N) {
                self.tool = TimelineTool::RollEdit;
            }
            if i.consume_key(Modifiers::NONE, Key::Y) {
                self.tool = TimelineTool::Slip;
            }
            if i.consume_key(Modifiers::NONE, Key::U) {
                self.tool = TimelineTool::Slide;
            }
            if i.consume_key(Modifiers::NONE, Key::S) {
                self.snap_enabled = !self.snap_enabled;
            }
            if i.consume_key(Modifiers::NONE, Key::Delete) {
                if let Some(clip_id) = self.selected_clip {
                    self.emit(UiCommand::DeleteClip { clip_id });
                    self.selected_clip = None;
                }
            }
            if i.consume_key(Modifiers::CTRL, Key::S) {
                self.emit(UiCommand::SaveProjectJson);
            }
            if i.consume_key(Modifiers::CTRL, Key::Num0) {
                self.emit(UiCommand::ReturnHome);
            }
            if i.consume_key(Modifiers::CTRL, Key::Num1) {
                self.emit(UiCommand::SwitchWorkspace(WorkspaceMode::Video));
            }
            if i.consume_key(Modifiers::CTRL, Key::Num2) {
                self.emit(UiCommand::SwitchWorkspace(WorkspaceMode::Audio));
            }
            if i.consume_key(Modifiers::CTRL, Key::Num3) {
                self.emit(UiCommand::SwitchWorkspace(WorkspaceMode::Picture));
            }
            if i.consume_key(Modifiers::CTRL, Key::Num4) {
                self.emit(UiCommand::SwitchWorkspace(WorkspaceMode::Encoder));
            }
            if i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::M) {
                match self.workspace_mode {
                    WorkspaceMode::Audio => self.emit(UiCommand::EncoderSendAudioBuffer {
                        preset_id: "wav_48k_24bit_master".to_string(),
                    }),
                    WorkspaceMode::Picture => self.emit(UiCommand::EncoderSendPictureCanvas {
                        preset_id: "png_image_sequence".to_string(),
                    }),
                    WorkspaceMode::Video | WorkspaceMode::Encoder => {
                        self.emit(UiCommand::EncoderSendTimeline {
                            preset_id: "h264_1080p_hq".to_string(),
                        });
                    }
                }
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                let step = snap.sequence.fps.frame_duration_ticks();
                self.emit(UiCommand::Seek((snap.sequence.playhead - step).max(0)));
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowRight) {
                let step = snap.sequence.fps.frame_duration_ticks();
                self.emit(UiCommand::Seek(snap.sequence.playhead + step));
            }
        });
    }

    fn sync_preview_texture(&mut self, ctx: &egui::Context, frame: Option<&PreviewFrame>) {
        let Some(frame) = frame else {
            return;
        };
        let needs_upload = self.preview_texture.is_none()
            || self.last_preview_pts != Some(frame.pts_ticks)
            || self
                .preview_texture
                .as_ref()
                .is_some_and(|t| t.size() != [frame.width as usize, frame.height as usize]);

        if !needs_upload {
            return;
        }
        let expected_bytes = (frame.width as usize) * (frame.height as usize) * 4;
        if frame.rgba.len() < expected_bytes {
            return;
        }
        let image = ColorImage::from_rgba_unmultiplied(
            [frame.width as usize, frame.height as usize],
            &frame.rgba[..expected_bytes],
        );
        match &mut self.preview_texture {
            Some(tex) => tex.set(image, TextureOptions::LINEAR),
            None => {
                self.preview_texture = Some(ctx.load_texture(
                    "nle_program_monitor",
                    image,
                    TextureOptions::LINEAR,
                ));
            }
        }
        self.last_preview_pts = Some(frame.pts_ticks);
    }

    fn render_top_menu_and_toolbar(&mut self, ctx: &egui::Context, snap: &UiSnapshot) {
        // Row 1: Fixed 38px Header Bar — Home + Segmented Suite Switcher + Menus + Telemetry
        egui::TopBottomPanel::top("nle_top_bar")
            .exact_height(LayoutMetrics::TOOLBAR_HEIGHT)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::symmetric(12, 0)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if ghost_icon_text_button(
                        ui,
                        Icon::Home,
                        "Home",
                        false,
                        "Return to Home Hub (preserves active project)",
                    )
                    .clicked()
                    {
                        self.emit(UiCommand::ReturnHome);
                    }

                    ui.add_space(4.0);

                    let mut mode_now = self.workspace_mode;
                    if segmented_control(
                        ui,
                        "top_workspace_seg",
                        &mut mode_now,
                        &[
                            (WorkspaceMode::Video, Some(Icon::Video), "Video"),
                            (WorkspaceMode::Audio, Some(Icon::Audio), "Audio"),
                            (WorkspaceMode::Picture, Some(Icon::Picture), "Picture"),
                            (WorkspaceMode::Encoder, Some(Icon::Encoder), "Encoder"),
                        ],
                    ) {
                        self.workspace_mode = mode_now;
                        self.emit(UiCommand::SwitchWorkspace(mode_now));
                    }

                    ui.add_space(6.0);

                    egui::menu::bar(ui, |ui| {
                        ui.menu_button("File", |ui| {
                            if ui.button("Save Project (.proj JSON)   Ctrl+S").clicked() {
                                self.emit(UiCommand::SaveProjectJson);
                                ui.close_menu();
                            }
                            if ui.button("Extract Current Frame (.ppm)").clicked() {
                                self.emit(UiCommand::ExportCurrentFramePpm);
                                ui.close_menu();
                            }
                            if ui.button("Export Video + Audio/MIDI (.mkv)").clicked() {
                                self.emit(UiCommand::ExportTimelineVideoAudio);
                                ui.close_menu();
                            }
                            if ui.button("Send Timeline to Encoder Queue...").clicked() {
                                self.emit(UiCommand::EncoderSendTimeline {
                                    preset_id: "h264_1080p_hq".to_string(),
                                });
                                ui.close_menu();
                            }
                        });

                        ui.menu_button("Edit", |ui| {
                            let undo_txt = snap
                                .undo_label
                                .as_deref()
                                .map(|l| format!("Undo {l}   Ctrl+Z"))
                                .unwrap_or_else(|| "Undo   Ctrl+Z".to_string());
                            if ui.add_enabled(snap.can_undo, egui::Button::new(undo_txt)).clicked() {
                                self.emit(UiCommand::Undo);
                                ui.close_menu();
                            }

                            let redo_txt = snap
                                .redo_label
                                .as_deref()
                                .map(|l| format!("Redo {l}   Ctrl+Y"))
                                .unwrap_or_else(|| "Redo   Ctrl+Y".to_string());
                            if ui.add_enabled(snap.can_redo, egui::Button::new(redo_txt)).clicked() {
                                self.emit(UiCommand::Redo);
                                ui.close_menu();
                            }

                            ui.separator();
                            let has_sel = self.selected_clip.is_some();
                            if ui
                                .add_enabled(has_sel, egui::Button::new("Split Selected at Playhead"))
                                .clicked()
                            {
                                if let Some(cid) = self.selected_clip {
                                    self.emit(UiCommand::SplitClip {
                                        clip_id: cid,
                                        split_pts: snap.sequence.playhead,
                                    });
                                }
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(has_sel, egui::Button::new("Delete Selected   Del"))
                                .clicked()
                            {
                                if let Some(cid) = self.selected_clip {
                                    self.emit(UiCommand::DeleteClip { clip_id: cid });
                                    self.selected_clip = None;
                                }
                                ui.close_menu();
                            }
                        });

                        ui.menu_button("View", |ui| {
                            let left_vis = match self.workspace_mode {
                                WorkspaceMode::Video => Some(&mut self.show_left_panel),
                                WorkspaceMode::Picture => Some(&mut self.photo_ws.show_left_panel),
                                WorkspaceMode::Encoder => Some(&mut self.encoder_ws.show_left_panel),
                                WorkspaceMode::Audio => None,
                            };
                            if let Some(v) = left_vis {
                                ui.checkbox(v, "Show Left Panel");
                            }
                            let right_vis = match self.workspace_mode {
                                WorkspaceMode::Video => Some(&mut self.show_right_panel),
                                WorkspaceMode::Audio => Some(&mut self.audio_ws.show_right_panel),
                                WorkspaceMode::Picture => Some(&mut self.photo_ws.show_right_panel),
                                WorkspaceMode::Encoder => None,
                            };
                            if let Some(v) = right_vis {
                                ui.checkbox(v, "Show Right Panel");
                            }
                            ui.separator();
                            let mut lut_on = snap.lut_enabled;
                            if ui.checkbox(&mut lut_on, "C++20 3D .cube LUT Grade").changed() {
                                self.emit(UiCommand::SetLutPreview {
                                    enabled: lut_on,
                                    intensity: snap.lut_intensity,
                                });
                            }
                            if ui.button("Zoom In Timeline").clicked() {
                                self.pixels_per_second = (self.pixels_per_second * 1.25).min(240.0);
                                ui.close_menu();
                            }
                            if ui.button("Zoom Out Timeline").clicked() {
                                self.pixels_per_second = (self.pixels_per_second * 0.8).max(20.0);
                                ui.close_menu();
                            }
                        });

                        ui.menu_button("Help", |ui| {
                            if ui.button("Keyboard Shortcuts...").clicked() {
                                self.show_shortcuts_modal = true;
                                ui.close_menu();
                            }
                        });
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // Compact Left/Right Sidebar Toggle Buttons (re-open closed panels with 1 click)
                        match self.workspace_mode {
                            WorkspaceMode::Video => {
                                if ghost_icon_button(
                                    ui,
                                    Icon::PanelRight,
                                    self.show_right_panel,
                                    true,
                                    "Toggle Right Panel (AI / Mixer / Captions / Ecosystem)",
                                )
                                .clicked()
                                {
                                    self.show_right_panel = !self.show_right_panel;
                                }
                                if ghost_icon_button(
                                    ui,
                                    Icon::PanelLeft,
                                    self.show_left_panel,
                                    true,
                                    "Toggle Left Panel (Project Media / Inspector)",
                                )
                                .clicked()
                                {
                                    self.show_left_panel = !self.show_left_panel;
                                }
                            }
                            WorkspaceMode::Audio => {
                                if ghost_icon_button(
                                    ui,
                                    Icon::PanelRight,
                                    self.audio_ws.show_right_panel,
                                    true,
                                    "Toggle EBU R128 / Spectral Panel",
                                )
                                .clicked()
                                {
                                    self.audio_ws.show_right_panel = !self.audio_ws.show_right_panel;
                                }
                            }
                            WorkspaceMode::Picture => {
                                if ghost_icon_button(
                                    ui,
                                    Icon::PanelRight,
                                    self.photo_ws.show_right_panel,
                                    true,
                                    "Toggle Layers Panel",
                                )
                                .clicked()
                                {
                                    self.photo_ws.show_right_panel = !self.photo_ws.show_right_panel;
                                }
                                if ghost_icon_button(
                                    ui,
                                    Icon::PanelLeft,
                                    self.photo_ws.show_left_panel,
                                    true,
                                    "Toggle Brush & Mask Panel",
                                )
                                .clicked()
                                {
                                    self.photo_ws.show_left_panel = !self.photo_ws.show_left_panel;
                                }
                            }
                            WorkspaceMode::Encoder => {
                                if ghost_icon_button(
                                    ui,
                                    Icon::PanelLeft,
                                    self.encoder_ws.show_left_panel,
                                    true,
                                    "Toggle Preset Browser & Watch Folders Panel",
                                )
                                .clicked()
                                {
                                    self.encoder_ws.show_left_panel =
                                        !self.encoder_ws.show_left_panel;
                                }
                            }
                        }

                        ui.add_space(4.0);
                        let q = snap.encoder_summary;
                        let q_text = if q.total == 0 {
                            "Queue: Idle".to_string()
                        } else if q.active > 0 {
                            format!(
                                "Queue: {}/{} · {:.0}%",
                                q.completed, q.total, q.overall_progress_pct
                            )
                        } else {
                            format!("Queue: {}/{} Done", q.completed, q.total)
                        };
                        if ghost_icon_text_button(
                            ui,
                            Icon::Encoder,
                            &q_text,
                            self.workspace_mode == WorkspaceMode::Encoder || q.active > 0,
                            "Open Media Encoder Batch Queue",
                        )
                        .clicked()
                        {
                            self.workspace_mode = WorkspaceMode::Encoder;
                            self.emit(UiCommand::SwitchWorkspace(WorkspaceMode::Encoder));
                        }

                        ui.add_space(6.0);
                        let (maj, min, pat) = snap.engine_version;
                        let ff = if snap.ffmpeg_enabled { "FFmpeg HW" } else { "Core" };
                        ui.label(
                            RichText::new(format!(
                                "C++20 v{maj}.{min}.{pat} · {ff} · VRAM {:.0}/{:.0} MB ({:.0}%)",
                                snap.vram_pool.allocated_mb,
                                snap.vram_pool.budget_mb,
                                snap.vram_pool.reuse_pct
                            ))
                            .monospace()
                            .size(LayoutMetrics::CAPTION_SIZE)
                            .color(FluentPalette::TEXT_MUTED),
                        );
                    });
                });
            });

        // Row 2: Fixed 38px Studio Command Bar (Video & Audio workspaces only)
        if matches!(
            self.workspace_mode,
            WorkspaceMode::Picture | WorkspaceMode::Encoder
        ) {
            return;
        }

        egui::TopBottomPanel::top("nle_command_bar")
            .exact_height(LayoutMetrics::TOOLBAR_HEIGHT)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::symmetric(12, 0)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;

                    // Unified 1.5px Vector Ghost Tool Strip
                    for (tool, icon, tip) in [
                        (TimelineTool::Select, Icon::Select, "Select Tool (V)"),
                        (TimelineTool::Razor, Icon::Razor, "Razor Split Tool (C)"),
                        (TimelineTool::RippleTrim, Icon::Ripple, "Ripple Trim Tool (B)"),
                        (TimelineTool::RollEdit, Icon::Roll, "Roll Edit Tool (N)"),
                        (TimelineTool::Slip, Icon::Slip, "Slip Tool (Y)"),
                        (TimelineTool::Slide, Icon::Slide, "Slide Tool (U)"),
                    ] {
                        let resp = ghost_icon_button(ui, icon, self.tool == tool, true, tip);
                        #[cfg(test)]
                        {
                            self.tool_button_rects.insert(tool, resp.rect);
                        }
                        if resp.clicked() {
                            self.tool = tool;
                        }
                    }

                    if ghost_icon_button(
                        ui,
                        Icon::Snap,
                        self.snap_enabled,
                        true,
                        "Timeline Snapping",
                    )
                    .clicked()
                    {
                        self.snap_enabled = !self.snap_enabled;
                    }

                    ui.separator();

                    if ghost_icon_text_button(
                        ui,
                        Icon::Plus,
                        "Clip",
                        false,
                        "Insert Demo SMPTE Clip on V1",
                    )
                    .clicked()
                    {
                        if let Some(v1) = snap.sequence.tracks.iter().find(|t| t.kind == TrackKind::Video) {
                            let next_start = v1
                                .clips
                                .iter()
                                .map(|c| c.timeline_end())
                                .max()
                                .unwrap_or(0);
                            self.emit(UiCommand::AddDemoMediaClip {
                                track_id: v1.id,
                                start: next_start,
                                duration: 4 * TICKS_PER_SECOND,
                                name: format!("SMPTE Shot {}", v1.clips.len() + 1),
                                asset_path: "synthetic://bars?w=640&h=360&fps=30&dur=4".to_string(),
                            });
                        }
                    }
                    if ghost_icon_text_button(
                        ui,
                        Icon::Plus,
                        "MIDI",
                        false,
                        "Add a new 960 PPQ MIDI Track",
                    )
                    .clicked()
                    {
                        self.emit(UiCommand::AddMidiTrack);
                    }
                    if ghost_icon_text_button(
                        ui,
                        Icon::PianoRoll,
                        "Piano Roll",
                        self.show_piano_roll,
                        "Toggle MIDI Piano Roll Editor",
                    )
                    .clicked()
                    {
                        self.show_piano_roll = !self.show_piano_roll;
                    }

                    ui.separator();

                    // Monospaced BPM / Time Signature / Metronome
                    let mut bpm = snap.sequence.tempo_map.primary_bpm();
                    let (mut ts_num, mut ts_den) = snap.sequence.tempo_map.primary_time_signature();
                    let bpm_resp = ui.add(
                        egui::DragValue::new(&mut bpm)
                            .range(20.0..=300.0)
                            .speed(0.5)
                            .fixed_decimals(1)
                            .suffix(" BPM"),
                    );
                    if bpm_resp.changed() {
                        self.emit(UiCommand::SetTempo {
                            bpm,
                            numerator: ts_num,
                            denominator: ts_den,
                        });
                    }
                    let ts_label = format!("{ts_num}/{ts_den}");
                    egui::ComboBox::from_id_salt("toolbar_time_sig")
                        .selected_text(RichText::new(ts_label).monospace().size(LayoutMetrics::CAPTION_SIZE))
                        .width(48.0)
                        .show_ui(ui, |ui| {
                            for (n, d) in [(4, 4), (3, 4), (6, 8), (2, 4)] {
                                if ui
                                    .selectable_label(ts_num == n && ts_den == d, format!("{n}/{d}"))
                                    .clicked()
                                {
                                    ts_num = n;
                                    ts_den = d;
                                    self.emit(UiCommand::SetTempo {
                                        bpm,
                                        numerator: ts_num,
                                        denominator: ts_den,
                                    });
                                }
                            }
                        });
                    if ghost_icon_text_button(
                        ui,
                        Icon::Metronome,
                        "Metronome",
                        snap.sequence.tempo_map.metronome_enabled,
                        "Toggle Metronome Click Track",
                    )
                    .clicked()
                    {
                        self.emit(UiCommand::ToggleMetronome);
                    }

                    ui.separator();

                    if ghost_icon_button(ui, Icon::Undo, false, snap.can_undo, "Undo (Ctrl+Z)")
                        .clicked()
                    {
                        self.emit(UiCommand::Undo);
                    }
                    if ghost_icon_button(ui, Icon::Redo, false, snap.can_redo, "Redo (Ctrl+Y)")
                        .clicked()
                    {
                        self.emit(UiCommand::Redo);
                    }

                    ui.separator();

                    if ghost_icon_text_button(
                        ui,
                        Icon::Sliders,
                        "3D LUT",
                        snap.lut_enabled,
                        "Toggle C++20 3D .cube LUT Preview",
                    )
                    .clicked()
                    {
                        self.emit(UiCommand::SetLutPreview {
                            enabled: !snap.lut_enabled,
                            intensity: snap.lut_intensity,
                        });
                    }
                    if ghost_icon_text_button(
                        ui,
                        Icon::Proxy,
                        "Proxy 1/4",
                        snap.proxy_playback_enabled,
                        "Toggle 1/4 Resolution Proxy Playback",
                    )
                    .clicked()
                    {
                        self.emit(UiCommand::ToggleProxyPlayback);
                    }
                    if snap.lut_enabled {
                        if !snap.available_luts.is_empty() {
                            let mut selected_lut = snap.active_lut_name.clone();
                            egui::ComboBox::from_id_salt("toolbar_lut_preset")
                                .selected_text(
                                    RichText::new(&selected_lut)
                                        .size(LayoutMetrics::CAPTION_SIZE),
                                )
                                .width(128.0)
                                .show_ui(ui, |ui| {
                                    for name in &snap.available_luts {
                                        if ui
                                            .selectable_value(&mut selected_lut, name.clone(), name)
                                            .changed()
                                        {
                                            self.emit(UiCommand::SelectLutPreset(
                                                selected_lut.clone(),
                                            ));
                                        }
                                    }
                                });
                        }
                        let mut intensity = snap.lut_intensity;
                        let mut pct = intensity * 100.0;
                        if ui
                            .add(
                                egui::DragValue::new(&mut pct)
                                    .range(0.0..=100.0)
                                    .speed(1.0)
                                    .fixed_decimals(0)
                                    .suffix("%"),
                            )
                            .changed()
                        {
                            intensity = (pct / 100.0).clamp(0.0, 1.0);
                            self.emit(UiCommand::SetLutPreview {
                                enabled: true,
                                intensity,
                            });
                        }
                    }

                    ui.separator();
                    if ghost_icon_text_button(
                        ui,
                        Icon::Export,
                        "Export",
                        false,
                        "Immediate timeline export (.mkv)",
                    )
                    .clicked()
                    {
                        self.emit(UiCommand::ExportTimelineVideoAudio);
                    }
                    if ghost_icon_text_button(
                        ui,
                        Icon::Encoder,
                        "Send to Encoder",
                        false,
                        "Queue active timeline in background Media Encoder",
                    )
                    .clicked()
                    {
                        self.emit(UiCommand::EncoderSendTimeline {
                            preset_id: "h264_1080p_hq".to_string(),
                        });
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.available_width() > 90.0 {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&snap.status_banner)
                                        .size(LayoutMetrics::CAPTION_SIZE)
                                        .color(FluentPalette::TEXT_MUTED),
                                )
                                .truncate(),
                            );
                        }
                    });
                });
            });
    }

    fn render_left_media_bin(&mut self, ctx: &egui::Context, snap: &UiSnapshot) {
        if !self.show_left_panel {
            return;
        }
        egui::SidePanel::left("nle_media_bin")
            .resizable(true)
            .default_width(264.0)
            .min_width(220.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::same(LayoutMetrics::PANEL_PADDING)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    panel_section_header(ui, "Project Media");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ghost_icon_button(ui, Icon::Close, false, true, "Close Left Panel")
                            .clicked()
                        {
                            self.show_left_panel = false;
                        }
                    });
                });
                ui.label(
                    RichText::new(format!(
                        "{} · {}×{} @ {:.0} fps",
                        snap.project_name,
                        snap.sequence.width,
                        snap.sequence.height,
                        snap.sequence.fps.as_f64()
                    ))
                    .monospace()
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::TEXT_MUTED),
                );
                hairline_divider(ui);

                egui::ScrollArea::vertical().show(ui, |ui| {
                    if let Some((track_id, clip)) =
                        self.selected_clip.and_then(|id| snap.sequence.find_clip(id))
                    {
                        self.render_clip_inspector(ui, snap, track_id, clip);
                        hairline_divider(ui);
                    }

                    panel_section_header(ui, "Built-in Sources");
                    ui.add_space(4.0);
                    let presets = [
                        ("SMPTE Color Bars (4s)", "synthetic://bars?w=640&h=360&fps=30&dur=4", 4),
                        ("Studio Motion Sweep (6s)", "synthetic://bars?w=640&h=360&fps=30&dur=6", 6),
                    ];
                    for (name, uri, dur_s) in presets {
                        Frame::new()
                            .fill(FluentPalette::SURFACE_LAYER2)
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::same(10))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(name)
                                        .strong()
                                        .size(LayoutMetrics::BODY_SIZE)
                                        .color(FluentPalette::TEXT_PRIMARY),
                                );
                                ui.label(
                                    RichText::new("640×360 · C++20 Synthetic")
                                        .monospace()
                                        .size(LayoutMetrics::CAPTION_SIZE)
                                        .color(FluentPalette::TEXT_MUTED),
                                );
                                ui.add_space(4.0);
                                if secondary_button(ui, Some(Icon::Plus), "Insert at Playhead", true)
                                    .clicked()
                                {
                                    if let Some(v1) = snap
                                        .sequence
                                        .tracks
                                        .iter()
                                        .find(|t| t.kind == TrackKind::Video)
                                    {
                                        self.emit(UiCommand::AddDemoMediaClip {
                                            track_id: v1.id,
                                            start: snap.sequence.playhead,
                                            duration: dur_s * TICKS_PER_SECOND,
                                            name: name.to_string(),
                                            asset_path: uri.to_string(),
                                        });
                                    }
                                }
                            });
                        ui.add_space(6.0);
                    }

                    ui.add_space(6.0);
                    panel_section_header(ui, "Timeline Clips");
                    ui.add_space(4.0);
                    for track in &snap.sequence.tracks {
                        for clip in &track.clips {
                            let badge = match &clip.kind {
                                ClipKind::PendingPlaceholder(p) => {
                                    format!("AI {:.0}%", p.progress * 100.0)
                                }
                                ClipKind::FailedPlaceholder(_) => "FAILED".to_string(),
                                ClipKind::Media(m) if m.ai_metadata.is_some() => "AI".to_string(),
                                _ => track.name.clone(),
                            };
                            let selected = self.selected_clip == Some(clip.id);
                            if ui
                                .selectable_label(selected, format!("[{badge}] {}", clip.name))
                                .clicked()
                            {
                                self.selected_clip = Some(clip.id);
                                self.emit(UiCommand::Seek(clip.timeline_start));
                            }
                        }
                    }
                });
            });
    }

    fn render_clip_inspector(
        &self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        track_id: nle_core::TrackId,
        clip: &Clip,
    ) {
        // Flat borderless elevated card inside side panel (eliminates nested double-border)
        Frame::new()
            .fill(FluentPalette::SURFACE_LAYER2)
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    panel_section_header(ui, "Clip Inspector");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let track_name = snap
                            .sequence
                            .track(track_id)
                            .map(|t| t.name.as_str())
                            .unwrap_or("");
                        inline_pill_badge(ui, track_name, FluentPalette::TEXT_SECONDARY);
                    });
                });
                ui.label(
                    RichText::new(&clip.name)
                        .strong()
                        .size(LayoutMetrics::BODY_SIZE)
                        .color(FluentPalette::TEXT_PRIMARY),
                );
                ui.label(
                    RichText::new(format!(
                        "In {} · Dur {}",
                        format_timecode(clip.timeline_start, snap.sequence.fps),
                        format_timecode(clip.duration, snap.sequence.fps),
                    ))
                    .monospace()
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::TEXT_MUTED),
                );

                ui.add_space(6.0);
                ui.label(
                    RichText::new("Blend Mode")
                        .size(LayoutMetrics::CAPTION_SIZE)
                        .color(FluentPalette::TEXT_SECONDARY),
                );
                let current_blend = clip.transform.blend_mode;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for (mode, label) in [
                        (BlendMode::Normal, "Normal"),
                        (BlendMode::Multiply, "Multiply"),
                        (BlendMode::Screen, "Screen"),
                        (BlendMode::Overlay, "Overlay"),
                        (BlendMode::Add, "Add"),
                    ] {
                        if ui
                            .selectable_label(current_blend == mode, label)
                            .clicked()
                            && current_blend != mode
                        {
                            self.emit(UiCommand::SetClipBlendMode {
                                clip_id: clip.id,
                                blend_mode: mode,
                            });
                        }
                    }
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Color Grade")
                            .size(LayoutMetrics::CAPTION_SIZE)
                            .color(FluentPalette::TEXT_SECONDARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Reset Grade").clicked()
                            && clip.transform.color_grade != ColorGradeParams::default()
                        {
                            self.emit(UiCommand::SetClipColorGrade {
                                clip_id: clip.id,
                                color_grade: ColorGradeParams::default(),
                            });
                        }
                    });
                });

                let mut grade = clip.transform.color_grade;
                let mut changed = false;

                for (label, vals, range) in [
                    ("Lift", &mut grade.lift, -1.0_f32..=1.0_f32),
                    ("Gamma", &mut grade.gamma, 0.1_f32..=3.0_f32),
                    ("Gain", &mut grade.gain, 0.0_f32..=3.0_f32),
                ] {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(
                            RichText::new(format!("{label:>5}"))
                                .monospace()
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::TEXT_MUTED),
                        );
                        for (idx, ch_label) in [(0, "R"), (1, "G"), (2, "B")] {
                            let resp = ui.add(
                                egui::DragValue::new(&mut vals[idx])
                                    .speed(0.01)
                                    .range(range.clone())
                                    .prefix(format!("{ch_label}:")),
                            );
                            changed |= resp.changed();
                        }
                    });
                }

                changed |= inspector_slider(
                    ui,
                    "grade_sat",
                    "Saturation",
                    &mut grade.saturation,
                    0.0..=2.0,
                    1.0,
                    "",
                    2,
                );
                changed |= inspector_slider(
                    ui,
                    "grade_temp",
                    "Temp",
                    &mut grade.temperature,
                    -1.0..=1.0,
                    0.0,
                    "",
                    2,
                );

                if changed && grade != clip.transform.color_grade {
                    self.emit(UiCommand::SetClipColorGrade {
                        clip_id: clip.id,
                        color_grade: grade,
                    });
                }

                hairline_divider(ui);

                // Phase 3: HSL Secondary Qualification & Grading
                let mut hsl = clip.transform.hsl_secondary;
                let mut hsl_changed = false;
                ui.horizontal(|ui| {
                    hsl_changed |= ui.checkbox(&mut hsl.enabled, "HSL Secondary").changed();
                    if hsl.enabled {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Reset HSL").clicked() {
                                hsl = HslSecondaryParams {
                                    enabled: true,
                                    ..Default::default()
                                };
                                hsl_changed = true;
                            }
                        });
                    }
                });
                if hsl.enabled {
                    hsl_changed |= inspector_slider(
                        ui,
                        "hsl_hue",
                        "Hue",
                        &mut hsl.hue_center_deg,
                        0.0..=360.0,
                        0.0,
                        "°",
                        0,
                    );
                    hsl_changed |= inspector_slider(
                        ui,
                        "hsl_rng",
                        "Range",
                        &mut hsl.hue_width_deg,
                        5.0..=120.0,
                        30.0,
                        "°",
                        0,
                    );
                    hsl_changed |= inspector_slider(
                        ui,
                        "hsl_shf",
                        "Shift",
                        &mut hsl.hue_shift_deg,
                        -180.0..=180.0,
                        0.0,
                        "°",
                        0,
                    );
                    hsl_changed |= inspector_slider(
                        ui,
                        "hsl_sat",
                        "Sat",
                        &mut hsl.sat_scale,
                        0.0..=2.5,
                        1.0,
                        "×",
                        2,
                    );
                    hsl_changed |= inspector_slider(
                        ui,
                        "hsl_lum",
                        "Luma",
                        &mut hsl.lum_offset,
                        -0.5..=0.5,
                        0.0,
                        "",
                        2,
                    );
                    hsl_changed |= ui.checkbox(&mut hsl.show_mask, "Show Matte").changed();
                }
                if hsl_changed && hsl != clip.transform.hsl_secondary {
                    self.emit(UiCommand::SetClipHslSecondary {
                        clip_id: clip.id,
                        params: hsl,
                    });
                }

                ui.add_space(4.0);

                // Phase 3: Bezier Mask & C++20 SAD Tracker
                let mut mask = clip.transform.bezier_mask.clone();
                let mut mask_changed = false;
                mask_changed |= ui.checkbox(&mut mask.enabled, "Bezier Oval Mask").changed();
                if mask.enabled {
                    mask_changed |= inspector_slider(
                        ui,
                        "mask_fth",
                        "Feather",
                        &mut mask.feather_px,
                        0.0..=24.0,
                        4.0,
                        " px",
                        1,
                    );
                    mask_changed |= ui.checkbox(&mut mask.invert, "Invert Mask").changed();
                    if secondary_button(ui, None, "Track +1 Frame (SAD)", true).clicked() {
                        self.emit(UiCommand::TrackClipMaskForward { clip_id: clip.id });
                    }
                }
                if mask_changed && mask != clip.transform.bezier_mask {
                    self.emit(UiCommand::SetClipBezierMask {
                        clip_id: clip.id,
                        mask,
                    });
                }

                ui.add_space(4.0);

                // Phase 4: Smart Matting (ONNX / Chroma) & Proxy Generator
                let mut matte = clip.transform.smart_matte.clone();
                let mut matte_changed = false;
                matte_changed |= ui.checkbox(&mut matte.enabled, "Smart Matte (ONNX/Key)").changed();
                if matte.enabled {
                    matte_changed |= inspector_slider(
                        ui,
                        "matte_thr",
                        "Threshold",
                        &mut matte.threshold,
                        0.05..=0.80,
                        0.30,
                        "",
                        2,
                    );
                    matte_changed |= inspector_slider(
                        ui,
                        "matte_sft",
                        "Softness",
                        &mut matte.softness,
                        0.02..=0.40,
                        0.12,
                        "",
                        2,
                    );
                    matte_changed |= ui.checkbox(&mut matte.invert, "Invert Matte").changed();
                }
                if matte_changed && matte != clip.transform.smart_matte {
                    self.emit(UiCommand::SetClipSmartMatte {
                        clip_id: clip.id,
                        params: matte,
                    });
                }

                if let ClipKind::Media(media) = &clip.kind {
                    ui.add_space(6.0);
                    let proxy_label = if media.proxy.enabled {
                        "Regenerate 1/4 Proxy"
                    } else {
                        "Generate 1/4 Proxy"
                    };
                    if secondary_button(ui, Some(Icon::Proxy), proxy_label, true).clicked() {
                        self.emit(UiCommand::GenerateProxyForClip { clip_id: clip.id });
                    }
                }
            });
    }

    fn emit_trim_for_clip(
        &self,
        track_clips: &[Clip],
        clip: &Clip,
        tool: TimelineTool,
        edge: TrimEdge,
        delta: TimeTicks,
        ripple_all_unlocked_tracks: bool,
    ) {
        if delta == 0 {
            return;
        }
        match tool {
            TimelineTool::RippleTrim => {
                self.emit(UiCommand::RippleTrim {
                    clip_id: clip.id,
                    edge,
                    delta,
                    ripple_all_unlocked_tracks,
                });
            }
            TimelineTool::RollEdit => {
                let prev = track_clips
                    .iter()
                    .find(|c| c.id != clip.id && c.timeline_end() == clip.timeline_start);
                let next = track_clips
                    .iter()
                    .find(|c| c.id != clip.id && clip.timeline_end() == c.timeline_start);
                let pair = match edge {
                    TrimEdge::In => prev.map(|p| (p.id, clip.id)).or_else(|| next.map(|n| (clip.id, n.id))),
                    TrimEdge::Out => next.map(|n| (clip.id, n.id)).or_else(|| prev.map(|p| (p.id, clip.id))),
                };
                if let Some((left_clip_id, right_clip_id)) = pair {
                    self.emit(UiCommand::RollEdit {
                        left_clip_id,
                        right_clip_id,
                        delta,
                    });
                }
            }
            TimelineTool::Slip => {
                self.emit(UiCommand::SlipClip {
                    clip_id: clip.id,
                    delta,
                });
            }
            TimelineTool::Slide => {
                self.emit(UiCommand::SlideClip {
                    clip_id: clip.id,
                    delta,
                });
            }
            TimelineTool::Select | TimelineTool::Razor => {}
        }
    }

    fn render_ai_reference_frame_controls(&self, ui: &mut Ui, snap: &UiSnapshot) {
        if !matches!(
            self.ai_mode,
            AiGenerationMode::ImageToVideo | AiGenerationMode::FirstLastFrame
        ) {
            return;
        }

        Frame::new()
            .fill(FluentPalette::SURFACE_LAYER2)
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("I2V Reference Frames")
                        .strong()
                        .size(LayoutMetrics::BODY_SIZE),
                );
                ui.add_space(4.0);

                ui.horizontal(|ui| {
                    if ui.small_button("Capture First Frame").clicked() {
                        self.emit(UiCommand::CaptureAiReferenceFrame {
                            slot: AiFrameSlot::First,
                        });
                    }
                    let (badge, col) = if snap.i2v_first_frame_ready {
                        ("First: Ready", FluentPalette::CLIP_AUDIO_ACCENT)
                    } else {
                        ("First: Empty", FluentPalette::CLIP_AI_PENDING_ACCENT)
                    };
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(badge).size(11.0).color(col));
                    });
                });

                if self.ai_mode == AiGenerationMode::FirstLastFrame {
                    ui.horizontal(|ui| {
                        if ui.small_button("Capture Last Frame").clicked() {
                            self.emit(UiCommand::CaptureAiReferenceFrame {
                                slot: AiFrameSlot::Last,
                            });
                        }
                        let (badge, col) = if snap.i2v_last_frame_ready {
                            ("Last: Ready", FluentPalette::CLIP_AUDIO_ACCENT)
                        } else {
                            ("Last: Empty", FluentPalette::CLIP_AI_PENDING_ACCENT)
                        };
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(badge).size(11.0).color(col));
                        });
                    });
                }
            });
    }

    fn render_right_ai_plugin_panel(&mut self, ctx: &egui::Context, snap: &UiSnapshot) {
        if !self.show_right_panel {
            return;
        }
        egui::SidePanel::right("nle_ai_plugin_panel")
            .resizable(true)
            .default_width(328.0)
            .min_width(276.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::same(LayoutMetrics::PANEL_PADDING)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                // Recessed Segmented Control for right-panel tabs + compact Close button
                ui.horizontal(|ui| {
                    segmented_control(
                        ui,
                        "right_panel_tabs",
                        &mut self.right_tab,
                        &[
                            (RightPanelTab::AiPlugins, None, "AI"),
                            (RightPanelTab::AudioMixer, None, "Mixer"),
                            (RightPanelTab::Subtitles, None, "Captions"),
                            (RightPanelTab::Ecosystem, None, "Ecosystem"),
                        ],
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ghost_icon_button(ui, Icon::Close, false, true, "Close Right Panel")
                            .clicked()
                        {
                            self.show_right_panel = false;
                        }
                    });
                });
                hairline_divider(ui);

                match self.right_tab {
                    RightPanelTab::AudioMixer => {
                        self.render_audio_mixer_tab(ui, snap);
                        return;
                    }
                    RightPanelTab::Subtitles => {
                        self.render_subtitles_tab(ui, snap);
                        return;
                    }
                    RightPanelTab::Ecosystem => {
                        self.render_ecosystem_tab(ui, snap);
                        return;
                    }
                    RightPanelTab::AiPlugins => {}
                }

                panel_section_header(ui, "AI Video Generation");
                ui.label(
                    RichText::new("Declarative JSON Manifest · OS Keyring Isolated")
                        .size(LayoutMetrics::CAPTION_SIZE)
                        .color(FluentPalette::TEXT_MUTED),
                );
                ui.add_space(8.0);

                egui::ScrollArea::vertical().show(ui, |ui| {
                    // Generation Mode segmented switcher
                    segmented_control(
                        ui,
                        "ai_mode_seg",
                        &mut self.ai_mode,
                        &[
                            (AiGenerationMode::TextToVideo, None, "T2V"),
                            (AiGenerationMode::ImageToVideo, None, "I2V"),
                            (AiGenerationMode::FirstLastFrame, None, "First-Last"),
                        ],
                    );

                    ui.add_space(6.0);
                    self.render_ai_reference_frame_controls(ui, snap);
                    ui.add_space(8.0);

                    if snap.plugins.is_empty() {
                        ui.label("No plugin manifests loaded from plugins/*.json.");
                        return;
                    }
                    if self.selected_plugin_idx >= snap.plugins.len() {
                        self.selected_plugin_idx = 0;
                    }
                    let plugin: PluginSummaryView = snap.plugins[self.selected_plugin_idx].clone();

                    // Provider dropdown
                    egui::ComboBox::from_label("Provider")
                        .selected_text(&plugin.name)
                        .show_ui(ui, |ui| {
                            for (idx, p) in snap.plugins.iter().enumerate() {
                                ui.selectable_value(&mut self.selected_plugin_idx, idx, &p.name);
                            }
                        });

                    ui.add_space(8.0);

                    // Borderless elevated API Key section (no double-border)
                    Frame::new()
                        .fill(FluentPalette::SURFACE_LAYER2)
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("API Key (OS Keyring)")
                                        .strong()
                                        .size(LayoutMetrics::BODY_SIZE),
                                );
                                let (status_txt, status_color) = if plugin.has_api_key {
                                    ("Configured", FluentPalette::CLIP_AUDIO_ACCENT)
                                } else {
                                    ("Not Set", FluentPalette::CLIP_AI_PENDING_ACCENT)
                                };
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(status_txt)
                                            .size(LayoutMetrics::CAPTION_SIZE)
                                            .color(status_color),
                                    );
                                });
                            });

                            ui.add(
                                egui::TextEdit::singleline(&mut self.api_key_draft)
                                    .password(true)
                                    .hint_text("sk-... (never written to .proj or logs)"),
                            );
                            ui.horizontal(|ui| {
                                if secondary_button(
                                    ui,
                                    Some(Icon::Key),
                                    "Save Key",
                                    !self.api_key_draft.trim().is_empty(),
                                )
                                .clicked()
                                {
                                    self.emit(UiCommand::SavePluginApiKey {
                                        plugin_id: plugin.id.clone(),
                                        api_key: self.api_key_draft.trim().to_string(),
                                    });
                                    self.api_key_draft.clear();
                                }
                                if secondary_button(ui, None, "Clear", plugin.has_api_key).clicked()
                                {
                                    self.emit(UiCommand::DeletePluginApiKey {
                                        plugin_id: plugin.id.clone(),
                                    });
                                }
                            });

                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Base URL Override (optional)")
                                    .size(LayoutMetrics::CAPTION_SIZE)
                                    .color(FluentPalette::TEXT_MUTED),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut self.base_url_draft)
                                    .hint_text(&plugin.default_base_url),
                            );
                        });

                    ui.add_space(8.0);

                    ui.checkbox(
                        &mut self.use_mock_transport,
                        "Simulate Local Mock Provider",
                    );

                    hairline_divider(ui);

                    // Dynamically generated parameter fields from manifest
                    let drafts = self
                        .plugin_param_drafts
                        .entry(plugin.id.clone())
                        .or_insert_with(|| {
                            let mut m = Map::new();
                            for f in &plugin.parameters {
                                m.insert(f.key.clone(), f.default.clone());
                            }
                            m
                        });

                    for field in &plugin.parameters {
                        render_dynamic_param_field(ui, field, drafts);
                        ui.add_space(6.0);
                    }

                    ui.add_space(8.0);

                    // Single Primary Accent CTA in Video Workspace
                    let can_generate = plugin.has_api_key;
                    if primary_cta_button(
                        ui,
                        Some(Icon::Sparkles),
                        "Generate & Insert to Timeline",
                        can_generate,
                        true,
                    )
                    .clicked()
                    {
                        let target_track = snap
                            .sequence
                            .tracks
                            .iter()
                            .filter(|t| t.kind == TrackKind::Video)
                            .nth(1)
                            .or_else(|| {
                                snap.sequence
                                    .tracks
                                    .iter()
                                    .find(|t| t.kind == TrackKind::Video)
                            });

                        if let Some(track) = target_track {
                            let params = self
                                .plugin_param_drafts
                                .get(&plugin.id)
                                .cloned()
                                .unwrap_or_default();
                            let base_override = if self.base_url_draft.trim().is_empty() {
                                None
                            } else {
                                Some(self.base_url_draft.trim().to_string())
                            };
                            self.emit(UiCommand::TriggerAiGenerate {
                                plugin_id: plugin.id.clone(),
                                target_track_id: track.id,
                                start_pts: snap.sequence.playhead,
                                base_url_override: base_override,
                                mode: self.ai_mode,
                                params,
                                use_mock: self.use_mock_transport,
                            });
                        }
                    }

                    if !can_generate {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Save an API Key above to enable generation.")
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::CLIP_AI_PENDING_ACCENT),
                        );
                    }
                });
            });
    }

    fn render_audio_mixer_tab(&self, ui: &mut Ui, snap: &UiSnapshot) {
        panel_section_header(ui, "Audio Mixer & DSP");
        ui.label(
            RichText::new("48 kHz Lock-Free C++20 · 3-Band EQ · Comp · Denoise")
                .size(LayoutMetrics::CAPTION_SIZE)
                .color(FluentPalette::TEXT_MUTED),
        );
        ui.add_space(8.0);

        // Borderless Master VU card
        Frame::new()
            .fill(FluentPalette::SURFACE_LAYER2)
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("Master Stereo VU")
                        .strong()
                        .size(LayoutMetrics::BODY_SIZE),
                );
                ui.add_space(4.0);
                render_vu_bar(ui, "L", snap.audio_meters.peak_l, snap.audio_meters.rms_l);
                render_vu_bar(ui, "R", snap.audio_meters.peak_r, snap.audio_meters.rms_r);
            });

        ui.add_space(8.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            for track in snap.sequence.tracks.iter().filter(|t| t.kind == TrackKind::Audio) {
                let mut mixer = track.mixer;
                let mut changed = false;

                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER2)
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&track.name)
                                    .strong()
                                    .size(LayoutMetrics::BODY_SIZE)
                                    .color(FluentPalette::CLIP_AUDIO_ACCENT),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ghost_icon_text_button(
                                    ui,
                                    Icon::Solo,
                                    "Solo",
                                    mixer.solo,
                                    "Solo Audio Track",
                                )
                                .clicked()
                                {
                                    mixer.solo = !mixer.solo;
                                    changed = true;
                                }
                                if ghost_icon_text_button(
                                    ui,
                                    if track.muted { Icon::Mute } else { Icon::Volume },
                                    "Mute",
                                    track.muted,
                                    "Mute Audio Track",
                                )
                                .clicked()
                                {
                                    self.emit(UiCommand::ToggleTrackMute(track.id));
                                }
                            });
                        });

                        let tid = track.id.to_string();
                        changed |= inspector_slider(
                            ui,
                            &format!("gain_{tid}"),
                            "Gain",
                            &mut mixer.gain_db,
                            -48.0..=12.0,
                            0.0,
                            " dB",
                            1,
                        );
                        changed |= inspector_slider(
                            ui,
                            &format!("pan_{tid}"),
                            "Pan",
                            &mut mixer.pan,
                            -1.0..=1.0,
                            0.0,
                            "",
                            2,
                        );

                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("3-Band Parametric EQ")
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::TEXT_MUTED),
                        );
                        changed |= inspector_slider(
                            ui,
                            &format!("eql_{tid}"),
                            "Low 120Hz",
                            &mut mixer.eq_low_db,
                            -12.0..=12.0,
                            0.0,
                            " dB",
                            1,
                        );
                        changed |= inspector_slider(
                            ui,
                            &format!("eqm_{tid}"),
                            "Mid 1kHz",
                            &mut mixer.eq_mid_db,
                            -12.0..=12.0,
                            0.0,
                            " dB",
                            1,
                        );
                        changed |= inspector_slider(
                            ui,
                            &format!("eqh_{tid}"),
                            "High 8kHz",
                            &mut mixer.eq_high_db,
                            -12.0..=12.0,
                            0.0,
                            " dB",
                            1,
                        );

                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Dynamics & Denoise")
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::TEXT_MUTED),
                        );
                        changed |= inspector_slider(
                            ui,
                            &format!("cmp_{tid}"),
                            "Comp Ratio",
                            &mut mixer.comp_ratio,
                            1.0..=12.0,
                            2.0,
                            ":1",
                            1,
                        );
                        changed |= inspector_slider(
                            ui,
                            &format!("dn_{tid}"),
                            "Denoise",
                            &mut mixer.denoise_strength,
                            0.0..=1.0,
                            0.0,
                            "",
                            2,
                        );
                    });

                if changed && mixer != track.mixer {
                    self.emit(UiCommand::SetTrackAudioMixer {
                        track_id: track.id,
                        mixer,
                    });
                }
                ui.add_space(8.0);
            }
        });
    }

    fn render_subtitles_tab(&self, ui: &mut Ui, snap: &UiSnapshot) {
        panel_section_header(ui, "Vector Captions");
        let engine_label = if snap.whisper_enabled {
            "whisper.cpp Native ASR Active"
        } else {
            "Offline VAD Segmenter (whisper.cpp ready)"
        };
        ui.label(
            RichText::new(engine_label)
                .size(LayoutMetrics::CAPTION_SIZE)
                .color(FluentPalette::TEXT_MUTED),
        );
        ui.add_space(8.0);

        let mut enabled = snap.sequence.subtitles.enabled;
        if ui.checkbox(&mut enabled, "Show Captions on Monitor").changed() {
            self.emit(UiCommand::ToggleSubtitlesEnabled);
        }

        ui.add_space(6.0);
        if primary_cta_button(
            ui,
            Some(Icon::Audio),
            "Auto Transcribe (Offline Whisper/VAD)",
            true,
            true,
        )
        .clicked()
        {
            self.emit(UiCommand::AutoTranscribeSubtitles);
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if secondary_button(ui, Some(Icon::Export), "Export .SRT", true).clicked() {
                self.emit(UiCommand::ExportSubtitlesSrt);
            }
            if secondary_button(ui, Some(Icon::Export), "Export .ASS", true).clicked() {
                self.emit(UiCommand::ExportSubtitlesAss);
            }
        });

        hairline_divider(ui);
        ui.label(
            RichText::new(format!("Subtitle Cues ({})", snap.sequence.subtitles.cues.len()))
                .monospace()
                .size(LayoutMetrics::CAPTION_SIZE)
                .color(FluentPalette::TEXT_SECONDARY),
        );
        ui.add_space(4.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            for cue in &snap.sequence.subtitles.cues {
                let is_active = cue.contains(snap.sequence.playhead);
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER2)
                    .corner_radius(CornerRadius::same(6))
                    .stroke(if is_active {
                        Stroke::new(1.0_f32, FluentPalette::ACCENT_PRIMARY)
                    } else {
                        Stroke::NONE
                    })
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        let ts = format!(
                            "{} -> {}",
                            format_timecode(cue.start_ticks, snap.sequence.fps),
                            format_timecode(cue.end_ticks, snap.sequence.fps)
                        );
                        if ui.small_button(RichText::new(ts).monospace()).clicked() {
                            self.emit(UiCommand::Seek(cue.start_ticks));
                        }
                        ui.label(RichText::new(&cue.text).size(LayoutMetrics::BODY_SIZE));
                    });
                ui.add_space(6.0);
            }
        });
    }

    fn render_ecosystem_tab(&self, ui: &mut Ui, snap: &UiSnapshot) {
        panel_section_header(ui, "Ecosystem & Plugins");
        let onnx_status = if snap.onnx_enabled {
            "ONNX Runtime Native Active"
        } else {
            "Chroma Smart Matte Active (ONNX ready)"
        };
        ui.label(
            RichText::new(onnx_status)
                .size(LayoutMetrics::CAPTION_SIZE)
                .color(FluentPalette::TEXT_MUTED),
        );
        ui.add_space(8.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            // 1. On-Demand Local AI Models (borderless card)
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER2)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("On-Demand Local AI Models")
                            .strong()
                            .size(LayoutMetrics::BODY_SIZE),
                    );
                    ui.label(
                        RichText::new("Cached in user AppData · keeps bundle < 400 MB")
                            .size(LayoutMetrics::CAPTION_SIZE)
                            .color(FluentPalette::TEXT_MUTED),
                    );
                    ui.add_space(6.0);
                    for m in &snap.models {
                        ui.label(
                            RichText::new(format!("{} (~{} MB)", m.name, m.approx_size_mb))
                                .size(LayoutMetrics::CAPTION_SIZE),
                        );
                        ui.horizontal(|ui| {
                            if m.installed {
                                ui.label(
                                    RichText::new("Installed")
                                        .size(LayoutMetrics::CAPTION_SIZE)
                                        .color(FluentPalette::CLIP_AUDIO_ACCENT),
                                );
                                if secondary_button(ui, Some(Icon::Trash), "Remove", true).clicked()
                                {
                                    self.emit(UiCommand::DeleteAiModel {
                                        model_id: m.id.clone(),
                                    });
                                }
                            } else if let Some(pct) = m.download_progress {
                                ui.label(
                                    RichText::new(format!("Downloading {:.0}%...", pct * 100.0))
                                        .monospace()
                                        .size(LayoutMetrics::CAPTION_SIZE)
                                        .color(FluentPalette::CLIP_AI_PENDING_ACCENT),
                                );
                            } else if secondary_button(ui, Some(Icon::Import), "Download Model", true)
                                .clicked()
                            {
                                self.emit(UiCommand::DownloadAiModel {
                                    model_id: m.id.clone(),
                                    use_mock: true,
                                });
                            }
                        });
                        ui.add_space(4.0);
                    }
                });

            ui.add_space(8.0);

            // 2. VST3 Audio Plugin Host (borderless card)
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER2)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("VST3 Plugin Host")
                                .strong()
                                .size(LayoutMetrics::BODY_SIZE),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if secondary_button(ui, None, "Scan VST3", true).clicked() {
                                self.emit(UiCommand::ScanVst3Plugins);
                            }
                        });
                    });
                    let a1_id = snap
                        .sequence
                        .tracks
                        .iter()
                        .find(|t| t.kind == TrackKind::Audio)
                        .map(|t| t.id);
                    for vst in &snap.vst3_plugins {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&vst.name).size(LayoutMetrics::CAPTION_SIZE));
                            if let Some(tid) = a1_id {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("+ A1").clicked() {
                                        self.emit(UiCommand::InsertVst3Slot {
                                            track_id: tid,
                                            plugin_path: vst.path.clone(),
                                            name: vst.name.clone(),
                                        });
                                    }
                                });
                            }
                        });
                    }
                });

            ui.add_space(8.0);

            // 3. Sandboxed Script Effects (borderless card)
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER2)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Sandboxed Script Effects")
                            .strong()
                            .size(LayoutMetrics::BODY_SIZE),
                    );
                    let none_sel = snap.active_script_effect.is_none();
                    if ui.selectable_label(none_sel, "None (Bypass)").clicked() {
                        self.emit(UiCommand::SetActiveScriptEffect {
                            effect_id: None,
                            mix: snap.script_effect_mix,
                        });
                    }
                    for fx in &snap.script_effects {
                        let sel = snap.active_script_effect.as_deref() == Some(fx.id.as_str());
                        if ui.selectable_label(sel, &fx.name).clicked() {
                            self.emit(UiCommand::SetActiveScriptEffect {
                                effect_id: Some(fx.id.clone()),
                                mix: snap.script_effect_mix,
                            });
                        }
                    }
                    if snap.active_script_effect.is_some() {
                        let mut mix = snap.script_effect_mix;
                        if inspector_slider(ui, "script_fx_mix", "Mix", &mut mix, 0.0..=1.0, 0.75, "", 2) {
                            self.emit(UiCommand::SetActiveScriptEffect {
                                effect_id: snap.active_script_effect.clone(),
                                mix,
                            });
                        }
                    }
                });
        });
    }

    fn render_center_program_monitor(&mut self, ctx: &egui::Context, snap: &UiSnapshot) {
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(FluentPalette::CANVAS_BG)
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                // Video Canvas Well (#0B0B0D inside #111113 canvas with single 1px border)
                let transport_h = LayoutMetrics::CONTROL_HEIGHT + 8.0;
                let avail = ui.available_size();
                let canvas_h = (avail.y - transport_h).max(160.0);
                let canvas_rect =
                    ui.allocate_space(Vec2::new(avail.x.max(240.0), canvas_h)).1;

                let painter = ui.painter_at(canvas_rect);
                painter.rect_filled(canvas_rect, CornerRadius::same(6), Color32::from_rgb(10, 10, 12));
                painter.rect_stroke(
                    canvas_rect,
                    CornerRadius::same(6),
                    Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE),
                    egui::StrokeKind::Inside,
                );

                // Fit 16:9 viewport inside monitor bounds
                let target_aspect = snap.sequence.width as f32 / snap.sequence.height.max(1) as f32;
                let inner = canvas_rect.shrink(10.0);
                let mut draw_w = inner.width();
                let mut draw_h = draw_w / target_aspect;
                if draw_h > inner.height() {
                    draw_h = inner.height();
                    draw_w = draw_h * target_aspect;
                }
                let video_rect = Rect::from_center_size(inner.center(), Vec2::new(draw_w, draw_h));

                if let Some(tex) = &self.preview_texture {
                    painter.image(
                        tex.id(),
                        video_rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    painter.text(
                        video_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "No Active Clip at Playhead",
                        FontId::proportional(14.0),
                        FluentPalette::TEXT_MUTED,
                    );
                }

                // Live AI Placeholder HUD overlay on monitor
                if let Some((progress, msg, failed)) = &snap.active_placeholder_overlay {
                    let badge_rect = Rect::from_center_size(
                        video_rect.center(),
                        Vec2::new((video_rect.width() * 0.65).clamp(220.0, 420.0), 68.0),
                    );
                    painter.rect_filled(
                        badge_rect,
                        CornerRadius::same(8),
                        Color32::from_rgba_unmultiplied(20, 20, 24, 225),
                    );
                    let border_col = if *failed {
                        FluentPalette::CLIP_AI_FAILED_ACCENT
                    } else {
                        FluentPalette::CLIP_AI_PENDING_ACCENT
                    };
                    painter.rect_stroke(
                        badge_rect,
                        CornerRadius::same(8),
                        Stroke::new(1.5_f32, border_col),
                        egui::StrokeKind::Inside,
                    );
                    painter.text(
                        badge_rect.center_top() + Vec2::new(0.0, 18.0),
                        egui::Align2::CENTER_CENTER,
                        msg,
                        FontId::proportional(13.0),
                        FluentPalette::TEXT_PRIMARY,
                    );
                    if !failed {
                        let bar_bg = Rect::from_min_max(
                            Pos2::new(badge_rect.left() + 18.0, badge_rect.bottom() - 22.0),
                            Pos2::new(badge_rect.right() - 18.0, badge_rect.bottom() - 12.0),
                        );
                        painter.rect_filled(bar_bg, CornerRadius::same(4), FluentPalette::SURFACE_LAYER2);
                        let fill_w = bar_bg.width() * progress.clamp(0.0, 1.0);
                        let bar_fill = Rect::from_min_size(bar_bg.min, Vec2::new(fill_w, bar_bg.height()));
                        painter.rect_filled(bar_fill, CornerRadius::same(4), FluentPalette::CLIP_AI_PENDING_ACCENT);
                    }
                }

                // Phase 3: Vector subtitle caption overlay at bottom-center of Program Monitor
                if let Some(sub_text) = &snap.active_subtitle {
                    let sub_center = Pos2::new(video_rect.center().x, video_rect.bottom() - 28.0);
                    let pill_w = (video_rect.width() * 0.86).clamp(180.0, 620.0);
                    let pill_rect = Rect::from_center_size(sub_center, Vec2::new(pill_w, 30.0));
                    painter.rect_filled(
                        pill_rect,
                        CornerRadius::same(5),
                        Color32::from_rgba_unmultiplied(12, 12, 14, 200),
                    );
                    painter.text(
                        sub_center,
                        egui::Align2::CENTER_CENTER,
                        sub_text,
                        FontId::proportional(14.0),
                        Color32::WHITE,
                    );
                }

                ui.add_space(6.0);

                // Compact Vector Ghost Transport Bar + Inline Compact Timecode (00:00:00:00 / 00:00:05:00)
                let frame_step = snap.sequence.fps.frame_duration_ticks();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ghost_icon_button(ui, Icon::JumpStart, false, true, "Jump to Start").clicked()
                    {
                        self.emit(UiCommand::Seek(0));
                    }
                    if ghost_icon_button(
                        ui,
                        Icon::StepBack,
                        false,
                        true,
                        "Step Back 1 Frame (Left Arrow)",
                    )
                    .clicked()
                    {
                        self.emit(UiCommand::Seek((snap.sequence.playhead - frame_step).max(0)));
                    }
                    if ghost_icon_button(
                        ui,
                        if snap.is_playing { Icon::Pause } else { Icon::Play },
                        snap.is_playing,
                        true,
                        if snap.is_playing {
                            "Pause (Space)"
                        } else {
                            "Play (Space)"
                        },
                    )
                    .clicked()
                    {
                        self.emit(UiCommand::TogglePlayback);
                    }
                    if ghost_icon_button(
                        ui,
                        Icon::StepForward,
                        false,
                        true,
                        "Step Forward 1 Frame (Right Arrow)",
                    )
                    .clicked()
                    {
                        self.emit(UiCommand::Seek(snap.sequence.playhead + frame_step));
                    }
                    if ghost_icon_button(ui, Icon::JumpEnd, false, true, "Jump to End").clicked() {
                        self.emit(UiCommand::Seek(snap.sequence.duration_ticks()));
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let dur_tc =
                            format_timecode(snap.sequence.duration_ticks(), snap.sequence.fps);
                        let cur_tc = format_timecode(snap.sequence.playhead, snap.sequence.fps);
                        ui.label(
                            RichText::new(dur_tc)
                                .font(FontId::monospace(12.0))
                                .color(FluentPalette::TEXT_MUTED),
                        );
                        ui.label(
                            RichText::new("/")
                                .font(FontId::monospace(11.5))
                                .color(FluentPalette::TEXT_MUTED),
                        );
                        ui.label(
                            RichText::new(cur_tc)
                                .font(FontId::monospace(12.5))
                                .strong()
                                .color(FluentPalette::ACCENT_LIGHT),
                        );
                    });
                });
            });
    }

    fn render_bottom_timeline(&mut self, ctx: &egui::Context, snap: &UiSnapshot) {
        egui::TopBottomPanel::bottom("nle_timeline_panel")
            .resizable(true)
            .default_height(268.0)
            .min_height(190.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::same(10)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    panel_section_header(ui, &format!("Timeline — {}", snap.sequence.name));
                    ui.separator();
                    ui.label(
                        RichText::new(match self.tool {
                            TimelineTool::Select => "Select · Drag clip to move, right-click for actions",
                            TimelineTool::Razor => "Razor · Click clip to split",
                            TimelineTool::RippleTrim => "Ripple Trim · Drag edge or nudge",
                            TimelineTool::RollEdit => "Roll Edit · Drag cut boundary or nudge",
                            TimelineTool::Slip => "Slip · Drag clip or nudge source offset",
                            TimelineTool::Slide => "Slide · Drag clip between neighbors",
                        })
                        .size(LayoutMetrics::CAPTION_SIZE)
                        .color(FluentPalette::TEXT_MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(
                            egui::Slider::new(&mut self.pixels_per_second, 24.0..=200.0)
                                .show_value(false)
                                .text("Zoom"),
                        );
                    });
                });

                if matches!(
                    self.tool,
                    TimelineTool::RippleTrim
                        | TimelineTool::RollEdit
                        | TimelineTool::Slip
                        | TimelineTool::Slide
                ) {
                    ui.horizontal(|ui| {
                        if self.tool == TimelineTool::RippleTrim {
                            ui.label(RichText::new("Edge:").size(11.0).color(FluentPalette::TEXT_SECONDARY));
                            ui.selectable_value(&mut self.ripple_edge, TrimEdge::In, "In");
                            ui.selectable_value(&mut self.ripple_edge, TrimEdge::Out, "Out");
                            ui.checkbox(&mut self.ripple_all_unlocked_tracks, "All Tracks");
                            ui.separator();
                        }
                        let frame_ticks = snap.sequence.fps.frame_duration_ticks();
                        if let Some((track_id, clip)) =
                            self.selected_clip.and_then(|id| snap.sequence.find_clip(id))
                        {
                            if let Some(track) = snap.sequence.track(track_id) {
                                if !track.locked {
                                    ui.label(RichText::new("Trim Nudge:").size(11.0).color(FluentPalette::TEXT_SECONDARY));
                                    for (lbl, delta) in [
                                        ("-1s", -TICKS_PER_SECOND),
                                        ("-1f", -frame_ticks),
                                        ("+1f", frame_ticks),
                                        ("+1s", TICKS_PER_SECOND),
                                    ] {
                                        if ui.small_button(lbl).clicked() {
                                            self.emit_trim_for_clip(
                                                &track.clips,
                                                clip,
                                                self.tool,
                                                self.ripple_edge,
                                                delta,
                                                self.ripple_all_unlocked_tracks,
                                            );
                                        }
                                    }
                                }
                            }
                        } else {
                            ui.label(
                                RichText::new("Select a clip to nudge trim")
                                    .size(11.0)
                                    .color(FluentPalette::TEXT_MUTED),
                            );
                        }
                    });
                }

                ui.add_space(4.0);

                let header_w = 132.0;
                let ruler_h = 26.0;
                let track_h = 46.0;
                let total_secs = (seconds_from_ticks(snap.sequence.duration_ticks()) as f32 + 6.0).max(16.0);
                let content_w = (total_secs * self.pixels_per_second).max(ui.available_width() - header_w);

                egui::ScrollArea::both().show(ui, |ui| {
                    let total_h = ruler_h + (snap.sequence.tracks.len() as f32) * track_h + 12.0;
                    let (full_rect, _) = ui.allocate_exact_size(
                        Vec2::new(header_w + content_w, total_h),
                        Sense::hover(),
                    );
                    let timeline_left = full_rect.left() + header_w;

                    // 1. Time Ruler (clickable & draggable for playhead scrubbing)
                    let ruler_rect = Rect::from_min_max(
                        Pos2::new(timeline_left, full_rect.top()),
                        Pos2::new(full_rect.right(), full_rect.top() + ruler_h),
                    );
                    let ruler_resp = ui.interact(ruler_rect, ui.id().with("ruler"), Sense::click_and_drag());
                    if ruler_resp.clicked() || ruler_resp.dragged() {
                        if let Some(pos) = ruler_resp.interact_pointer_pos() {
                            let secs = ((pos.x - timeline_left) / self.pixels_per_second).max(0.0);
                            self.emit(UiCommand::Seek(ticks_from_seconds(f64::from(secs))));
                        }
                    }

                    let painter = ui.painter().clone();
                    painter.rect_filled(ruler_rect, CornerRadius::ZERO, FluentPalette::WELL_BG);
                    painter.line_segment(
                        [
                            Pos2::new(ruler_rect.left(), ruler_rect.bottom()),
                            Pos2::new(ruler_rect.right(), ruler_rect.bottom()),
                        ],
                        Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE),
                    );
                    let max_sec = total_secs.ceil() as i32;
                    for s in 0..=max_sec {
                        let x = timeline_left + (s as f32) * self.pixels_per_second;
                        painter.line_segment(
                            [Pos2::new(x, ruler_rect.bottom() - 10.0), Pos2::new(x, ruler_rect.bottom())],
                            Stroke::new(1.0_f32, FluentPalette::STROKE_STRONG),
                        );
                        painter.text(
                            Pos2::new(x + 3.0, ruler_rect.top() + 5.0),
                            egui::Align2::LEFT_TOP,
                            format!("{s:02}s"),
                            FontId::monospace(10.5),
                            FluentPalette::TEXT_SECONDARY,
                        );
                    }

                    // 2. Tracks & Clips
                    for (t_idx, track) in snap.sequence.tracks.iter().enumerate() {
                        let y_top = full_rect.top() + ruler_h + (t_idx as f32) * track_h;
                        let header_rect = Rect::from_min_size(
                            Pos2::new(full_rect.left(), y_top),
                            Vec2::new(header_w - 4.0, track_h - 3.0),
                        );
                        let lane_rect = Rect::from_min_size(
                            Pos2::new(timeline_left, y_top),
                            Vec2::new(content_w, track_h - 3.0),
                        );

                        painter.rect_filled(header_rect, CornerRadius::same(4), FluentPalette::SURFACE_LAYER2);
                        painter.rect_filled(
                            lane_rect,
                            CornerRadius::same(4),
                            if t_idx % 2 == 0 {
                                Color32::from_rgb(20, 20, 23)
                            } else {
                                Color32::from_rgb(24, 24, 28)
                            },
                        );

                        // Track header title & Vector Mute/Lock ghost icon controls
                        let mut header_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(header_rect.shrink(4.0))
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        header_ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&track.name)
                                    .strong()
                                    .size(LayoutMetrics::PANEL_TITLE_SIZE)
                                    .color(match track.kind {
                                        TrackKind::Video => FluentPalette::ACCENT_LIGHT,
                                        TrackKind::Audio => FluentPalette::CLIP_AUDIO_ACCENT,
                                        TrackKind::Midi => FluentPalette::CLIP_MIDI_ACCENT,
                                    }),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                if ghost_icon_button(
                                    ui,
                                    if track.locked { Icon::Lock } else { Icon::Unlock },
                                    track.locked,
                                    true,
                                    "Lock / Unlock Track",
                                )
                                .clicked()
                                {
                                    self.emit(UiCommand::ToggleTrackLock(track.id));
                                }
                                if ghost_icon_button(
                                    ui,
                                    if track.muted { Icon::Mute } else { Icon::Volume },
                                    track.muted,
                                    true,
                                    "Mute / Unmute Track",
                                )
                                .clicked()
                                {
                                    self.emit(UiCommand::ToggleTrackMute(track.id));
                                }
                            });
                        });

                        // Collect snap targets (origin, playhead, all other clip starts/ends)
                        let mut snap_targets: Vec<TimeTicks> = vec![0, snap.sequence.playhead];
                        if self.snap_enabled {
                            for tr in &snap.sequence.tracks {
                                for c in &tr.clips {
                                    if self.dragging_clip.is_none_or(|(cid, _, _, _)| cid != c.id) {
                                        snap_targets.push(c.timeline_start);
                                        snap_targets.push(c.timeline_end());
                                    }
                                }
                            }
                        }
                        let mut active_snap_guide: Option<TimeTicks> = None;

                        // Render clips on this lane
                        for clip in &track.clips {
                            let start_s = seconds_from_ticks(clip.timeline_start) as f32;
                            let dur_s = seconds_from_ticks(clip.duration) as f32;
                            let mut x0 = timeline_left + start_s * self.pixels_per_second;
                            if let Some((drag_id, _, orig_start, dx)) = self.dragging_clip {
                                if drag_id == clip.id {
                                    let raw_start = (orig_start
                                        + ticks_from_seconds(f64::from(dx / self.pixels_per_second)))
                                    .max(0);
                                    let (snapped_start, guide) = if self.snap_enabled {
                                        compute_snapped_start(
                                            raw_start,
                                            clip.duration,
                                            &snap_targets,
                                            self.pixels_per_second,
                                            10.0,
                                        )
                                    } else {
                                        (raw_start, None)
                                    };
                                    active_snap_guide = guide;
                                    x0 = timeline_left
                                        + (seconds_from_ticks(snapped_start) as f32)
                                            * self.pixels_per_second;
                                }
                            }
                            let clip_w = (dur_s * self.pixels_per_second).max(16.0);
                            let clip_rect = Rect::from_min_size(
                                Pos2::new(x0, y_top + 3.0),
                                Vec2::new(clip_w, track_h - 9.0),
                            );

                            let (bg, accent) = match &clip.kind {
                                ClipKind::PendingPlaceholder(_) => (
                                    FluentPalette::CLIP_AI_PENDING_BG,
                                    FluentPalette::CLIP_AI_PENDING_ACCENT,
                                ),
                                ClipKind::FailedPlaceholder(_) => (
                                    FluentPalette::CLIP_AI_FAILED_BG,
                                    FluentPalette::CLIP_AI_FAILED_ACCENT,
                                ),
                                _ if track.kind == TrackKind::Audio => (
                                    FluentPalette::CLIP_AUDIO_BG,
                                    FluentPalette::CLIP_AUDIO_ACCENT,
                                ),
                                ClipKind::Midi(_) | _ if track.kind == TrackKind::Midi => (
                                    FluentPalette::CLIP_MIDI_BG,
                                    FluentPalette::CLIP_MIDI_ACCENT,
                                ),
                                _ => (FluentPalette::CLIP_VIDEO_BG, FluentPalette::CLIP_VIDEO_ACCENT),
                            };

                            let is_sel = self.selected_clip == Some(clip.id);
                            painter.rect_filled(clip_rect, CornerRadius::same(4), bg);
                            // Top 3px accent strip (WinUI indicator)
                            let strip = Rect::from_min_size(clip_rect.min, Vec2::new(clip_w, 3.0));
                            painter.rect_filled(strip, CornerRadius::same(2), accent);
                            painter.rect_stroke(
                                clip_rect,
                                CornerRadius::same(4),
                                Stroke::new(
                                    if is_sel { 2.0_f32 } else { 1.0_f32 },
                                    if is_sel { Color32::WHITE } else { accent },
                                ),
                                egui::StrokeKind::Inside,
                            );

                            let label = match &clip.kind {
                                ClipKind::PendingPlaceholder(p) => {
                                    format!("{} ({:.0}%)", clip.name, p.progress * 100.0)
                                }
                                ClipKind::FailedPlaceholder(_) => format!("{} [FAILED]", clip.name),
                                _ => clip.name.clone(),
                            };
                            painter.text(
                                clip_rect.left_top() + Vec2::new(6.0, 8.0),
                                egui::Align2::LEFT_TOP,
                                label,
                                FontId::proportional(11.5),
                                FluentPalette::TEXT_PRIMARY,
                            );

                            // Live progress bar inside PendingPlaceholder clip
                            if let ClipKind::PendingPlaceholder(p) = &clip.kind {
                                let bar_h = 5.0;
                                let bar_bg = Rect::from_min_max(
                                    Pos2::new(clip_rect.left() + 5.0, clip_rect.bottom() - bar_h - 4.0),
                                    Pos2::new(clip_rect.right() - 5.0, clip_rect.bottom() - 4.0),
                                );
                                painter.rect_filled(
                                    bar_bg,
                                    CornerRadius::same(2),
                                    Color32::from_rgba_unmultiplied(0, 0, 0, 120),
                                );
                                let bar_fill = Rect::from_min_size(
                                    bar_bg.min,
                                    Vec2::new(bar_bg.width() * p.progress.clamp(0.0, 1.0), bar_h),
                                );
                                painter.rect_filled(
                                    bar_fill,
                                    CornerRadius::same(2),
                                    FluentPalette::CLIP_AI_PENDING_ACCENT,
                                );
                            }

                            // Phase 3: Real-time `.peak` waveform bars inside Audio track clips
                            if track.kind == TrackKind::Audio && !snap.audio_waveform_peaks.is_empty() {
                                let wf_rect = Rect::from_min_max(
                                    Pos2::new(clip_rect.left() + 4.0, clip_rect.top() + 18.0),
                                    Pos2::new(clip_rect.right() - 4.0, clip_rect.bottom() - 3.0),
                                );
                                let bars = ((wf_rect.width() / 4.0) as usize).clamp(4, 128);
                                let step_x = wf_rect.width() / (bars as f32);
                                let mid_y = wf_rect.center().y;
                                let half_h = (wf_rect.height() * 0.48).max(2.0);
                                for b in 0..bars {
                                    let peak = snap.audio_waveform_peaks
                                        [b % snap.audio_waveform_peaks.len()]
                                    .clamp(0.05, 1.0);
                                    let x = wf_rect.left() + (b as f32 + 0.5) * step_x;
                                    let dy = peak * half_h;
                                    painter.line_segment(
                                        [Pos2::new(x, mid_y - dy), Pos2::new(x, mid_y + dy)],
                                        Stroke::new(1.5_f32, FluentPalette::CLIP_AUDIO_ACCENT),
                                    );
                                }
                            }

                            // Phase 5: Miniature MIDI note roll preview inside MIDI clips
                            if let ClipKind::Midi(ref midi_data) = clip.kind {
                                let mr = Rect::from_min_max(
                                    Pos2::new(clip_rect.left() + 4.0, clip_rect.top() + 20.0),
                                    Pos2::new(clip_rect.right() - 4.0, clip_rect.bottom() - 3.0),
                                );
                                let max_tick = midi_data
                                    .notes
                                    .iter()
                                    .map(|n| n.end_tick())
                                    .max()
                                    .unwrap_or(3840)
                                    .max(960) as f32;
                                for note in &midi_data.notes {
                                    let nx0 = mr.left() + (note.start_tick as f32 / max_tick) * mr.width();
                                    let nw = ((note.duration_tick as f32 / max_tick) * mr.width()).max(3.0);
                                    let norm_p = ((note.pitch as f32 - 36.0) / 48.0).clamp(0.0, 1.0);
                                    let ny = mr.bottom() - norm_p * (mr.height() - 3.0) - 2.0;
                                    let r = Rect::from_min_size(Pos2::new(nx0, ny), Vec2::new(nw, 2.5));
                                    painter.rect_filled(r, CornerRadius::same(1), FluentPalette::CLIP_MIDI_ACCENT);
                                }
                            }

                            // Interactive selection / drag / razor / context menu
                            let resp = ui.interact(
                                clip_rect,
                                ui.id().with(("clip", clip.id)),
                                Sense::click_and_drag(),
                            );
                            if resp.clicked() {
                                self.selected_clip = Some(clip.id);
                                if self.tool == TimelineTool::Razor {
                                    if let Some(pos) = resp.interact_pointer_pos() {
                                        let secs = ((pos.x - timeline_left) / self.pixels_per_second)
                                            .max(0.0);
                                        self.emit(UiCommand::SplitClip {
                                            clip_id: clip.id,
                                            split_pts: ticks_from_seconds(f64::from(secs)),
                                        });
                                    }
                                }
                            }
                            if self.tool == TimelineTool::Select && !track.locked {
                                if resp.drag_started() {
                                    self.selected_clip = Some(clip.id);
                                    self.dragging_clip =
                                        Some((clip.id, track.id, clip.timeline_start, 0.0));
                                }
                                if resp.dragged() {
                                    if let Some((cid, _, _, ref mut dx)) = self.dragging_clip {
                                        if cid == clip.id {
                                            *dx += resp.drag_delta().x;
                                        }
                                    }
                                }
                                if resp.drag_stopped() {
                                    if let Some((cid, tid, orig_start, dx)) = self.dragging_clip.take() {
                                        if cid == clip.id && dx.abs() > 1.0 {
                                            let delta_ticks = ticks_from_seconds(f64::from(
                                                dx / self.pixels_per_second,
                                            ));
                                            let raw_start = (orig_start + delta_ticks).max(0);
                                            let final_start = if self.snap_enabled {
                                                compute_snapped_start(
                                                    raw_start,
                                                    clip.duration,
                                                    &snap_targets,
                                                    self.pixels_per_second,
                                                    10.0,
                                                )
                                                .0
                                            } else {
                                                raw_start
                                            };
                                            self.emit(UiCommand::MoveClip {
                                                clip_id: cid,
                                                target_track_id: tid,
                                                new_start: final_start,
                                            });
                                        }
                                    }
                                }
                            } else if matches!(
                                self.tool,
                                TimelineTool::RippleTrim
                                    | TimelineTool::RollEdit
                                    | TimelineTool::Slip
                                    | TimelineTool::Slide
                            ) && !track.locked
                            {
                                if resp.drag_started() {
                                    self.selected_clip = Some(clip.id);
                                    let edge = resp
                                        .interact_pointer_pos()
                                        .map(|pos| {
                                            if pos.x - clip_rect.left()
                                                <= (clip_rect.width() * 0.35).min(18.0)
                                            {
                                                TrimEdge::In
                                            } else {
                                                TrimEdge::Out
                                            }
                                        })
                                        .unwrap_or(self.ripple_edge);
                                    self.dragging_trim = Some((clip.id, self.tool, edge, 0.0));
                                }
                                if resp.dragged() {
                                    if let Some((cid, _, _, ref mut dx)) = self.dragging_trim {
                                        if cid == clip.id {
                                            *dx += resp.drag_delta().x;
                                        }
                                    }
                                }
                                if resp.drag_stopped() {
                                    if let Some((cid, active_tool, edge, dx)) =
                                        self.dragging_trim.take()
                                    {
                                        if cid == clip.id && dx.abs() > 1.0 {
                                            let delta_ticks = ticks_from_seconds(f64::from(
                                                dx / self.pixels_per_second,
                                            ));
                                            self.emit_trim_for_clip(
                                                &track.clips,
                                                clip,
                                                active_tool,
                                                edge,
                                                delta_ticks,
                                                self.ripple_all_unlocked_tracks,
                                            );
                                        }
                                    }
                                }
                            }

                            let has_ai_meta = match &clip.kind {
                                ClipKind::Media(m) => m.ai_metadata.is_some(),
                                ClipKind::FailedPlaceholder(_) => true,
                                _ => false,
                            };
                            resp.context_menu(|ui| {
                                if ui.button("Split at Playhead").clicked() {
                                    self.emit(UiCommand::SplitClip {
                                        clip_id: clip.id,
                                        split_pts: snap.sequence.playhead,
                                    });
                                    ui.close_menu();
                                }
                                if has_ai_meta && ui.button("Regenerate AI Video").clicked() {
                                    self.emit(UiCommand::RegenerateAiClip {
                                        clip_id: clip.id,
                                        use_mock: self.use_mock_transport,
                                    });
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button("Delete Clip").clicked() {
                                    self.emit(UiCommand::DeleteClip { clip_id: clip.id });
                                    if self.selected_clip == Some(clip.id) {
                                        self.selected_clip = None;
                                    }
                                    ui.close_menu();
                                }
                            });
                        }

                        if let Some(guide_pts) = active_snap_guide {
                            let gx = timeline_left
                                + (seconds_from_ticks(guide_pts) as f32) * self.pixels_per_second;
                            painter.line_segment(
                                [Pos2::new(gx, full_rect.top()), Pos2::new(gx, full_rect.bottom())],
                                Stroke::new(1.0_f32, FluentPalette::ACCENT_LIGHT),
                            );
                        }
                    }

                    // 3. Playhead vertical cursor line
                    let playhead_x = timeline_left
                        + (seconds_from_ticks(snap.sequence.playhead) as f32) * self.pixels_per_second;
                    painter.line_segment(
                        [
                            Pos2::new(playhead_x, full_rect.top()),
                            Pos2::new(playhead_x, full_rect.bottom()),
                        ],
                        Stroke::new(2.0_f32, FluentPalette::PLAYHEAD_RED),
                    );
                    let handle_pts = vec![
                        Pos2::new(playhead_x - 6.0, full_rect.top()),
                        Pos2::new(playhead_x + 6.0, full_rect.top()),
                        Pos2::new(playhead_x + 6.0, full_rect.top() + 9.0),
                        Pos2::new(playhead_x, full_rect.top() + 15.0),
                        Pos2::new(playhead_x - 6.0, full_rect.top() + 9.0),
                    ];
                    painter.add(egui::Shape::convex_polygon(
                        handle_pts,
                        FluentPalette::PLAYHEAD_RED,
                        Stroke::NONE,
                    ));
                });
            });
    }
}

fn render_dynamic_param_field(ui: &mut Ui, field: &ParamFieldView, drafts: &mut Map<String, Value>) {
    ui.label(
        RichText::new(&field.label)
            .size(11.5)
            .color(FluentPalette::TEXT_SECONDARY),
    );
    match &field.kind {
        ParamKindView::Select {
            options,
            allow_custom,
        } => {
            let mut current = drafts
                .get(&field.key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            egui::ComboBox::from_id_salt(&field.key)
                .selected_text(if current.is_empty() { "Select..." } else { &current })
                .show_ui(ui, |ui| {
                    for opt in options {
                        if ui.selectable_label(current == *opt, opt).clicked() {
                            current = opt.clone();
                        }
                    }
                });
            if *allow_custom {
                ui.add(
                    egui::TextEdit::singleline(&mut current)
                        .hint_text("Or enter custom model ID..."),
                );
            }
            drafts.insert(field.key.clone(), Value::String(current));
        }
        ParamKindView::Text => {
            let mut text = drafts
                .get(&field.key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut edit = egui::TextEdit::singleline(&mut text);
            if let Some(ph) = &field.placeholder {
                edit = edit.hint_text(ph);
            }
            ui.add(edit);
            drafts.insert(field.key.clone(), Value::String(text));
        }
        ParamKindView::MultilineText => {
            let mut text = drafts
                .get(&field.key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut edit = egui::TextEdit::multiline(&mut text).desired_rows(3);
            if let Some(ph) = &field.placeholder {
                edit = edit.hint_text(ph);
            }
            ui.add(edit);
            drafts.insert(field.key.clone(), Value::String(text));
        }
        ParamKindView::SliderInt { min, max } => {
            let mut val = drafts
                .get(&field.key)
                .and_then(Value::as_i64)
                .unwrap_or(*min);
            ui.add(egui::Slider::new(&mut val, *min..=*max));
            drafts.insert(field.key.clone(), Value::from(val));
        }
        ParamKindView::SliderFloat { min, max } => {
            let mut val = drafts
                .get(&field.key)
                .and_then(Value::as_f64)
                .unwrap_or(*min);
            ui.add(egui::Slider::new(&mut val, *min..=*max));
            drafts.insert(field.key.clone(), Value::from(val));
        }
        ParamKindView::IntOptional => {
            let mut raw = drafts
                .get(&field.key)
                .and_then(Value::as_i64)
                .map(|n| n.to_string())
                .unwrap_or_default();
            ui.add(egui::TextEdit::singleline(&mut raw).hint_text("Random if empty"));
            if raw.trim().is_empty() {
                drafts.insert(field.key.clone(), Value::Null);
            } else if let Ok(parsed) = raw.trim().parse::<i64>() {
                drafts.insert(field.key.clone(), Value::from(parsed));
            }
        }
        ParamKindView::Bool => {
            let mut flag = drafts
                .get(&field.key)
                .and_then(Value::as_bool)
                .unwrap_or(false);
            ui.checkbox(&mut flag, &field.label);
            drafts.insert(field.key.clone(), Value::Bool(flag));
        }
    }
}

fn render_vu_bar(ui: &mut Ui, ch_label: &str, peak: f32, rms: f32) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(ch_label)
                .font(FontId::monospace(11.0))
                .color(FluentPalette::TEXT_SECONDARY),
        );
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new((ui.available_width() - 8.0).max(80.0), 10.0),
            Sense::hover(),
        );
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(3), Color32::from_rgb(20, 20, 22));
        let rms_w = rect.width() * rms.clamp(0.0, 1.0);
        let peak_x = rect.left() + rect.width() * peak.clamp(0.0, 1.0);
        let bar_col = if peak > 0.90 {
            FluentPalette::CLIP_AI_FAILED_ACCENT
        } else if peak > 0.72 {
            FluentPalette::CLIP_AI_PENDING_ACCENT
        } else {
            FluentPalette::CLIP_AUDIO_ACCENT
        };
        if rms_w > 0.5 {
            painter.rect_filled(
                Rect::from_min_size(rect.min, Vec2::new(rms_w, rect.height())),
                CornerRadius::same(3),
                bar_col,
            );
        }
        if peak > 0.01 {
            painter.line_segment(
                [Pos2::new(peak_x, rect.top()), Pos2::new(peak_x, rect.bottom())],
                Stroke::new(2.0_f32, Color32::WHITE),
            );
        }
    });
}

/// Magnetic timeline snapping helper: snaps either the clip's leading edge (`raw_start`)
/// or trailing edge (`raw_start + clip_duration`) to the closest snap target within `threshold_px`.
pub fn compute_snapped_start(
    raw_start: TimeTicks,
    clip_duration: TimeTicks,
    snap_targets: &[TimeTicks],
    px_per_sec: f32,
    threshold_px: f32,
) -> (TimeTicks, Option<TimeTicks>) {
    if px_per_sec <= 0.0 || threshold_px <= 0.0 || snap_targets.is_empty() {
        return (raw_start.max(0), None);
    }
    let threshold_ticks = ticks_from_seconds(f64::from(threshold_px / px_per_sec)).max(1);
    let mut best_dist = threshold_ticks + 1;
    let mut best_start = raw_start.max(0);
    let mut best_guide = None;

    for &target in snap_targets {
        // Snap clip start to target
        let dist_start = (raw_start - target).abs();
        if dist_start <= threshold_ticks && dist_start < best_dist {
            best_dist = dist_start;
            best_start = target.max(0);
            best_guide = Some(target);
        }
        // Snap clip end to target
        let raw_end = raw_start + clip_duration;
        let dist_end = (raw_end - target).abs();
        if dist_end <= threshold_ticks && dist_end < best_dist && target >= clip_duration {
            best_dist = dist_end;
            best_start = (target - clip_duration).max(0);
            best_guide = Some(target);
        }
    }
    (best_start, best_guide)
}
