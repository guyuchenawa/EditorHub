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
use crate::new_project_modal::NewProjectDialogState;
use crate::piano_roll::PianoRollState;
use crate::picture_workspace::PictureWorkspaceState;
use crate::settings_view::SettingsDialogState;
use crate::studio_views::AudioWorkspaceState;
use crate::i18n::{self, t, Key as I18nKey, Locale};
use crate::theme::{apply_windows_fluent_theme, FluentPalette, LayoutMetrics};
use crate::widgets::{
    ghost_icon_button, ghost_icon_text_button, hairline_divider, handle_frameless_window_chrome,
    inline_pill_badge, inspector_slider, panel_section_header, primary_cta_button,
    secondary_button, segmented_control, window_chrome_controls,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftPanelTab {
    Media,
    Effects,
    Subtitles,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightPanelTab {
    AiPlugins,
    AiControl,
    Effects,
    AudioMixer,
    Subtitles,
    SmartCut,
    Scopes,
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
    left_tab: LeftPanelTab,
    show_right_panel: bool,
    right_tab: RightPanelTab,
    workspace_mode: WorkspaceMode,
    show_piano_roll: bool,
    piano_roll: PianoRollState,
    audio_ws: AudioWorkspaceState,
    picture_ws: PictureWorkspaceState,
    encoder_ws: EncoderWorkspaceState,
    home_hub: HomeHubState,
    new_project_dialog: NewProjectDialogState,
    settings_dialog: SettingsDialogState,
    smart_cut_subtab: usize,
    smart_cut_use_midi: bool,
    smart_cut_interval: nle_core::BeatSyncInterval,
    silence_threshold_db: f32,
    silence_min_ms: f32,
    silence_padding_ms: f32,
    filler_keywords_draft: String,
    text_cut_link_ripple: bool,
    locale: Locale,
    last_zoom_pct: u32,
    ai_control: crate::ai_control_panel::AiControlPanelState,
    fx_browser: crate::fx_browser::FxBrowserState,
    video_pro: crate::video_pro_panel::VideoProPanelState,
    gizmo_drag_start: Option<(ClipId, Pos2, nle_core::Transform2D)>,
    keyframe_interp_mode: nle_core::InterpolationMode,
    #[cfg(test)]
    pub tool_button_rects: HashMap<TimelineTool, Rect>,
    #[cfg(test)]
    pub last_top_bar_rects: (Rect, Rect, Rect),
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
            show_left_panel: false,
            left_tab: LeftPanelTab::Media,
            show_right_panel: false,
            right_tab: RightPanelTab::AiPlugins,
            workspace_mode: WorkspaceMode::Video,
            show_piano_roll: false,
            piano_roll: PianoRollState::default(),
            audio_ws: AudioWorkspaceState::default(),
            picture_ws: PictureWorkspaceState::default(),
            encoder_ws: EncoderWorkspaceState::default(),
            home_hub: HomeHubState::default(),
            new_project_dialog: NewProjectDialogState::default(),
            settings_dialog: SettingsDialogState::default(),
            smart_cut_subtab: 0,
            smart_cut_use_midi: false,
            smart_cut_interval: nle_core::BeatSyncInterval::Every1Beat,
            silence_threshold_db: -42.0,
            silence_min_ms: 350.0,
            silence_padding_ms: 60.0,
            filler_keywords_draft: "呃,那个,然后,um,uh".to_string(),
            text_cut_link_ripple: true,
            locale: i18n::load_persisted_locale(),
            last_zoom_pct: 100,
            ai_control: crate::ai_control_panel::AiControlPanelState::default(),
            fx_browser: crate::fx_browser::FxBrowserState::default(),
            video_pro: crate::video_pro_panel::VideoProPanelState::default(),
            gizmo_drag_start: None,
            keyframe_interp_mode: nle_core::InterpolationMode::Linear,
            #[cfg(test)]
            tool_button_rects: HashMap::new(),
            #[cfg(test)]
            last_top_bar_rects: (Rect::NOTHING, Rect::NOTHING, Rect::NOTHING),
        }
    }

    pub fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
        i18n::set_active_locale(locale);
    }

    pub fn locale(&self) -> Locale {
        self.locale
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
        self.picture_ws.show_right_dock = right;
        self.encoder_ws.show_left_panel = left;
    }

    pub fn is_settings_open(&self) -> bool {
        self.settings_dialog.open
    }

    pub fn settings_category(&self) -> crate::settings_view::SettingsCategory {
        self.settings_dialog.active_category
    }

    pub fn open_settings(&mut self, current: &nle_core::AppSettings) {
        self.settings_dialog.open_with(current);
    }

    pub fn close_settings(&mut self) {
        self.settings_dialog.open = false;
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
        for dropped in ctx.input(|i| i.raw.dropped_files.clone()) {
            if let Some(path) = dropped.path {
                self.emit(UiCommand::DropFileIntoWorkspace {
                    path,
                    target_mode: self.workspace_mode,
                });
            }
        }
        i18n::set_active_locale(self.locale);
        if !self.theme_applied {
            apply_windows_fluent_theme(ctx);
            self.theme_applied = true;
        }

        // Apply live UI zoom scale from AppSettings (clamped 90%..=125%)
        let target_zoom = snap.settings.general.ui_scale_pct.clamp(90, 125);
        if self.last_zoom_pct != target_zoom {
            ctx.set_zoom_factor(target_zoom as f32 / 100.0);
            self.last_zoom_pct = target_zoom;
        }

        // Global Ctrl+, / Cmd+, shortcut toggles Settings from Home Hub or any workspace
        if !ctx.wants_keyboard_input()
            && ctx.input_mut(|i| {
                i.consume_key(Modifiers::CTRL, Key::Comma)
                    || i.consume_key(Modifiers::COMMAND, Key::Comma)
            })
        {
            self.settings_dialog.toggle_with(&snap.settings);
        }

        match snap.app_screen {
            AppScreen::Home => {
                let mut open_settings_req = false;
                self.home_hub.render(
                    ctx,
                    snap,
                    &self.cmd_tx,
                    &mut self.locale,
                    &mut open_settings_req,
                );
                if let Some((mode, idx)) = self.home_hub.new_project_request.take() {
                    self.new_project_dialog
                        .open_for(mode, idx, &snap.default_projects_dir);
                }
                if open_settings_req {
                    self.settings_dialog.open_with(&snap.settings);
                }
                self.new_project_dialog.render(ctx, snap, &self.cmd_tx);
                self.settings_dialog
                    .render(ctx, snap, &self.cmd_tx, &mut self.locale);
                self.render_interop_report_card(ctx, snap);
                return;
            }
            AppScreen::Workspace(mode) => {
                self.workspace_mode = mode;
            }
        }

        if !self.settings_dialog.open {
            self.handle_keyboard_shortcuts(ctx, snap);
        }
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
                let mut p_cmds = Vec::new();
                self.picture_ws.ui(ctx, snap, &mut p_cmds);
                for c in p_cmds {
                    self.emit(c);
                }
            }
            WorkspaceMode::Encoder => {
                self.encoder_ws.render(ctx, snap, &self.cmd_tx);
            }
        }

        self.new_project_dialog.render(ctx, snap, &self.cmd_tx);
        self.settings_dialog
            .render(ctx, snap, &self.cmd_tx, &mut self.locale);
        self.render_interop_report_card(ctx, snap);

        if self.show_shortcuts_modal {
            egui::Window::new(t(I18nKey::ShortcutsTitle))
                .collapsible(false)
                .resizable(false)
                .open(&mut self.show_shortcuts_modal)
                .show(ctx, |ui| {
                    egui::Grid::new("shortcuts_grid").striped(true).show(ui, |ui| {
                        for (k, desc) in [
                            ("Space", t(I18nKey::ScPlay)),
                            ("V", t(I18nKey::ScSelect)),
                            ("C", t(I18nKey::ScRazor)),
                            ("B", t(I18nKey::ScRipple)),
                            ("N", t(I18nKey::ScRoll)),
                            ("Y", t(I18nKey::ScSlip)),
                            ("U", t(I18nKey::ScSlide)),
                            ("Left / Right", t(I18nKey::ScStep)),
                            ("S", t(I18nKey::ScSnap)),
                            ("Ctrl + 0", t(I18nKey::ScHome)),
                            ("Ctrl + 1 / 2 / 3 / 4", t(I18nKey::ScSwitchWs)),
                            ("Ctrl + Shift + M", t(I18nKey::ScSendEncoder)),
                            ("Ctrl + Z", t(I18nKey::Undo)),
                            ("Ctrl + Y / Ctrl + Shift + Z", t(I18nKey::Redo)),
                            ("Ctrl + S", t(I18nKey::ScSave)),
                            ("Delete", t(I18nKey::ScDelete)),
                        ] {
                            ui.label(RichText::new(k).monospace().color(FluentPalette::ACCENT_LIGHT));
                            ui.label(desc);
                            ui.end_row();
                        }
                    });
                });
        }
    }

    fn render_interop_report_card(&mut self, ctx: &egui::Context, snap: &UiSnapshot) {
        let Some(report) = snap.last_interop_report.as_ref() else {
            return;
        };
        let screen = ctx.screen_rect();
        let card_w = (screen.width() - 32.0).clamp(320.0, 460.0);
        let card_h = if report.warnings.is_empty() { 108.0 } else { 210.0 };
        let pos = egui::Pos2::new(
            (screen.right() - card_w - 16.0).max(screen.left() + 8.0),
            (screen.bottom() - card_h - 16.0).max(screen.top() + 8.0),
        );
        egui::Area::new(egui::Id::new("editorhub_adobe_interop_report"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .movable(false)
            .constrain(true)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_min_size(Vec2::new(card_w, card_h));
                ui.set_max_size(Vec2::new(card_w, card_h));
                Frame::new()
                    .fill(Color32::from_rgb(0x1C, 0x1C, 0x1E))
                    .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_min_size(Vec2::new(card_w - 24.0, card_h - 24.0));
                        ui.set_max_size(Vec2::new(card_w - 24.0, card_h - 24.0));
                        ui.horizontal(|ui| {
                            let badge_color = if !report.ok {
                                FluentPalette::CLIP_AI_FAILED_ACCENT
                            } else if !report.warnings.is_empty() {
                                FluentPalette::CLIP_AI_PENDING_ACCENT
                            } else {
                                FluentPalette::CLIP_AUDIO_ACCENT
                            };
                            inline_pill_badge(
                                ui,
                                &format!(
                                    "{} · {}",
                                    report.format.to_ascii_uppercase(),
                                    report.direction.to_ascii_uppercase()
                                ),
                                badge_color,
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(t(I18nKey::InteropReportTitle))
                                    .size(LayoutMetrics::BODY_SIZE)
                                    .strong()
                                    .color(FluentPalette::TEXT_PRIMARY),
                            );
                        });
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(&report.summary)
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::TEXT_SECONDARY),
                        );
                        ui.add_space(6.0);
                        if report.warnings.is_empty() {
                            ui.label(
                                RichText::new(t(I18nKey::InteropNoWarnings))
                                    .size(LayoutMetrics::CAPTION_SIZE)
                                    .color(FluentPalette::CLIP_AUDIO_ACCENT),
                            );
                        } else {
                            ui.label(
                                RichText::new(format!(
                                    "{} {}",
                                    report.warnings.len(),
                                    t(I18nKey::InteropWarningsCount)
                                ))
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::CLIP_AI_PENDING_ACCENT),
                            );
                            egui::ScrollArea::vertical()
                                .id_salt("interop_warnings_scroll")
                                .min_scrolled_height(72.0)
                                .max_height(78.0)
                                .show(ui, |ui| {
                                    for w in &report.warnings {
                                        ui.label(
                                            RichText::new(format!("• {w}"))
                                                .size(LayoutMetrics::CAPTION_SIZE)
                                                .color(FluentPalette::TEXT_SECONDARY),
                                        );
                                    }
                                });
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if secondary_button(ui, None, t(I18nKey::InteropDismiss), true).clicked()
                            {
                                self.emit(UiCommand::DismissInteropReport);
                            }
                        });
                    });
            });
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
            if i.consume_key(Modifiers::CTRL, Key::N) {
                self.new_project_dialog
                    .open_for(self.workspace_mode, 0, &snap.default_projects_dir);
            }
            if i.consume_key(Modifiers::CTRL, Key::O) {
                self.emit(UiCommand::BrowseOpenProject);
            }
            if i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::S) {
                self.emit(UiCommand::SaveProjectAs { path: None });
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
        // Row 1: Fixed 36px Unified Frameless Title Bar — 3-Zone Anti-Collision Layout
        let top_bar_resp = egui::TopBottomPanel::top("nle_top_bar")
            .exact_height(LayoutMetrics::TOOLBAR_HEIGHT)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin {
                        left: 10,
                        right: 0,
                        top: 0,
                        bottom: 0,
                    }),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect();

                // 1. Left Zone: Home + File/Edit/View/Help
                let left_resp = ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(bar_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if ghost_icon_text_button(
                            ui,
                            Icon::Home,
                            t(I18nKey::Home),
                            false,
                            t(I18nKey::ReturnHomeTip),
                        )
                        .clicked()
                        {
                            self.emit(UiCommand::ReturnHome);
                        }
                        ui.add_space(4.0);
                        ui.menu_button(t(I18nKey::File), |ui| {
                            if ui.button(t(I18nKey::NewProjectMenu)).clicked() {
                                self.new_project_dialog.open_for(
                                    self.workspace_mode,
                                    0,
                                    &snap.default_projects_dir,
                                );
                                ui.close_menu();
                            }
                            if ui.button(t(I18nKey::OpenProjectMenu)).clicked() {
                                self.emit(UiCommand::BrowseOpenProject);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button(t(I18nKey::SaveProject)).clicked() {
                                self.emit(UiCommand::SaveProjectJson);
                                ui.close_menu();
                            }
                            if ui.button(t(I18nKey::SaveAsProject)).clicked() {
                                self.emit(UiCommand::SaveProjectAs { path: None });
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button(t(I18nKey::ExtractFrame)).clicked() {
                                self.emit(UiCommand::ExportCurrentFramePpm);
                                ui.close_menu();
                            }
                            if ui.button(t(I18nKey::ExportMkv)).clicked() {
                                self.emit(UiCommand::ExportTimelineVideoAudio);
                                ui.close_menu();
                            }
                            if ui.button(t(I18nKey::SendToEncoder)).clicked() {
                                self.emit(UiCommand::EncoderSendTimeline {
                                    preset_id: "h264_1080p_hq".to_string(),
                                });
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button(t(I18nKey::ImportAdobeFile)).clicked() {
                                self.emit(UiCommand::ImportAdobeFile(String::new()));
                                ui.close_menu();
                            }
                            ui.menu_button(t(I18nKey::ExportAdobeSubmenu), |ui| {
                                if ui.button(t(I18nKey::ExportFcp7Xml)).clicked() {
                                    self.emit(UiCommand::ExportAdobeFcp7Xml);
                                    ui.close_menu();
                                }
                                if ui.button(t(I18nKey::ExportEdl)).clicked() {
                                    self.emit(UiCommand::ExportAdobeEdl);
                                    ui.close_menu();
                                }
                                if ui.button(t(I18nKey::ExportAdobePsdMenu)).clicked() {
                                    self.emit(UiCommand::ExportAdobePsd);
                                    ui.close_menu();
                                }
                                if ui.button(t(I18nKey::ExportSesx)).clicked() {
                                    self.emit(UiCommand::ExportAdobeSesx);
                                    ui.close_menu();
                                }
                                if ui.button(t(I18nKey::ExportBwfWav)).clicked() {
                                    self.emit(UiCommand::ExportAdobeBwfWav);
                                    ui.close_menu();
                                }
                            });
                        });
                        ui.menu_button(t(I18nKey::Edit), |ui| {
                            let undo_txt = snap
                                .undo_label
                                .as_deref()
                                .map(|l| format!("{} {l}   Ctrl+Z", t(I18nKey::Undo)))
                                .unwrap_or_else(|| format!("{}   Ctrl+Z", t(I18nKey::Undo)));
                            if ui.add_enabled(snap.can_undo, egui::Button::new(undo_txt)).clicked() {
                                self.emit(UiCommand::Undo);
                                ui.close_menu();
                            }

                            let redo_txt = snap
                                .redo_label
                                .as_deref()
                                .map(|l| format!("{} {l}   Ctrl+Y", t(I18nKey::Redo)))
                                .unwrap_or_else(|| format!("{}   Ctrl+Y", t(I18nKey::Redo)));
                            if ui.add_enabled(snap.can_redo, egui::Button::new(redo_txt)).clicked() {
                                self.emit(UiCommand::Redo);
                                ui.close_menu();
                            }

                            ui.separator();
                            let has_sel = self.selected_clip.is_some();
                            if ui
                                .add_enabled(has_sel, egui::Button::new(t(I18nKey::SplitPlayhead)))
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
                                .add_enabled(has_sel, egui::Button::new(t(I18nKey::DeleteSelected)))
                                .clicked()
                            {
                                if let Some(cid) = self.selected_clip {
                                    self.emit(UiCommand::DeleteClip { clip_id: cid });
                                    self.selected_clip = None;
                                }
                                ui.close_menu();
                            }
                        });

                        ui.menu_button(t(I18nKey::View), |ui| {
                            let left_vis = match self.workspace_mode {
                                WorkspaceMode::Video => Some(&mut self.show_left_panel),
                                WorkspaceMode::Picture => None,
                                WorkspaceMode::Encoder => Some(&mut self.encoder_ws.show_left_panel),
                                WorkspaceMode::Audio => None,
                            };
                            if let Some(v) = left_vis {
                                ui.checkbox(v, t(I18nKey::ShowLeftPanel));
                            }
                            let right_vis = match self.workspace_mode {
                                WorkspaceMode::Video => Some(&mut self.show_right_panel),
                                WorkspaceMode::Audio => Some(&mut self.audio_ws.show_right_panel),
                                WorkspaceMode::Picture => Some(&mut self.picture_ws.show_right_dock),
                                WorkspaceMode::Encoder => None,
                            };
                            if let Some(v) = right_vis {
                                ui.checkbox(v, t(I18nKey::ShowRightPanel));
                            }
                            ui.separator();
                            let mut lut_on = snap.lut_enabled;
                            if ui.checkbox(&mut lut_on, t(I18nKey::ViewLut)).changed() {
                                self.emit(UiCommand::SetLutPreview {
                                    enabled: lut_on,
                                    intensity: snap.lut_intensity,
                                });
                            }
                            if ui.button(t(I18nKey::ZoomIn)).clicked() {
                                self.pixels_per_second = (self.pixels_per_second * 1.25).min(240.0);
                                ui.close_menu();
                            }
                            if ui.button(t(I18nKey::ZoomOut)).clicked() {
                                self.pixels_per_second = (self.pixels_per_second * 0.8).max(20.0);
                                ui.close_menu();
                            }
                        });

                        ui.menu_button(t(I18nKey::Help), |ui| {
                            if ui.button(t(I18nKey::ShortcutsMenu)).clicked() {
                                self.show_shortcuts_modal = true;
                                ui.close_menu();
                            }
                        });
                    },
                );
                let left_rect = left_resp.response.rect;

                // 2. Right Zone: Flush Window Controls + Settings + Merged Queue/Status Icon + Export Icon
                let right_resp = ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(bar_rect)
                        .layout(Layout::right_to_left(Align::Center)),
                    |ui| {
                        window_chrome_controls(ui);
                        ui.add_space(4.0);
                        if ghost_icon_button(
                            ui,
                            Icon::Settings,
                            self.settings_dialog.open,
                            true,
                            t(I18nKey::SettingsTip),
                        )
                        .clicked()
                        {
                            self.settings_dialog.toggle_with(&snap.settings);
                        }

                        let q = snap.encoder_summary;
                        let (maj, min, pat) = snap.engine_version;
                        let ff = if snap.ffmpeg_enabled {
                            t(I18nKey::FfmpegHw)
                        } else {
                            t(I18nKey::CoreEngine)
                        };
                        let q_tip = if q.active > 0 {
                            format!(
                                "{}: {}/{} · {:.0}%\nC++20 v{maj}.{min}.{pat} · {ff}",
                                t(I18nKey::QueueWord),
                                q.completed,
                                q.total,
                                q.overall_progress_pct
                            )
                        } else {
                            format!(
                                "{}\nC++20 v{maj}.{min}.{pat} · {ff}",
                                t(I18nKey::OpenEncoderTip)
                            )
                        };
                        if ghost_icon_button(
                            ui,
                            Icon::Encoder,
                            self.workspace_mode == WorkspaceMode::Encoder || q.active > 0,
                            true,
                            &q_tip,
                        )
                        .clicked()
                        {
                            self.workspace_mode = WorkspaceMode::Encoder;
                            self.emit(UiCommand::SwitchWorkspace(WorkspaceMode::Encoder));
                        }

                        if ghost_icon_button(
                            ui,
                            Icon::Export,
                            false,
                            true,
                            t(I18nKey::ExportTip),
                        )
                        .clicked()
                        {
                            self.emit(UiCommand::ExportTimelineVideoAudio);
                        }
                    },
                );
                let right_rect = right_resp.response.rect;

                // 3. Center Zone: Strictly bounded between left_rect and right_rect (zero overlap)
                let c_left = left_rect.right() + 10.0;
                let c_right = right_rect.left() - 10.0;
                let _center_rect = if c_right - c_left >= 110.0 {
                    let r = Rect::from_min_max(
                        Pos2::new(c_left, bar_rect.top()),
                        Pos2::new(c_right, bar_rect.bottom()),
                    );
                    let is_zh = i18n::active_locale() == Locale::ZhCn;
                    ui.allocate_new_ui(
                        egui::UiBuilder::new()
                            .max_rect(r)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (maj, min, pat) = snap.engine_version;
                            let ff = if snap.ffmpeg_enabled {
                                t(I18nKey::FfmpegHw)
                            } else {
                                t(I18nKey::CoreEngine)
                            };
                            if r.width() >= 270.0 {
                                let gpu = &snap.gpu_info;
                                let gpu_short_name: String = gpu.adapter_name.chars().take(18).collect();
                                let vram_str = if gpu.vram_total_mb >= 1024.0 {
                                    format!(
                                        "{:.1}/{:.1}G",
                                        gpu.vram_used_mb / 1024.0,
                                        gpu.vram_total_mb / 1024.0
                                    )
                                } else {
                                    format!("{:.0}/{:.0}M", gpu.vram_used_mb, gpu.vram_total_mb)
                                };
                                let res_short = if is_zh {
                                    format!(
                                        "{} · {} {}",
                                        if gpu.is_hardware { "GPU" } else { "SW" },
                                        gpu_short_name,
                                        vram_str,
                                    )
                                } else {
                                    format!(
                                        "{} · {} {}",
                                        if gpu.is_hardware { "HW" } else { "SW" },
                                        gpu_short_name,
                                        vram_str,
                                    )
                                };
                                let res_tip = if is_zh {
                                    format!(
                                        "C++20 v{maj}.{min}.{pat} · {ff}\nGPU: {} ({})\n显存: {:.0}/{:.0} MB",
                                        gpu.adapter_name,
                                        gpu.backend,
                                        gpu.vram_used_mb,
                                        gpu.vram_total_mb,
                                    )
                                } else {
                                    format!(
                                        "C++20 v{maj}.{min}.{pat} · {ff}\nGPU: {} ({})\nVRAM: {:.0}/{:.0} MB",
                                        gpu.adapter_name,
                                        gpu.backend,
                                        gpu.vram_used_mb,
                                        gpu.vram_total_mb,
                                    )
                                };
                                let res_chip = Frame::new()
                                    .fill(FluentPalette::WELL_BG)
                                    .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(egui::Margin::symmetric(8, 2))
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(res_short)
                                                    .monospace()
                                                    .size(LayoutMetrics::CAPTION_SIZE)
                                                    .color(FluentPalette::TEXT_SECONDARY),
                                            )
                                            .sense(Sense::hover()),
                                        );
                                    });
                                res_chip.response.on_hover_text(res_tip);
                            }

                            let path_w = (ui.available_width() - 16.0).clamp(80.0, 340.0);
                            let (path_display, full_path_tip) =
                                match snap.current_project_path.as_deref() {
                                    Some(p) if !p.trim().is_empty() => (
                                        p.to_string(),
                                        if snap.status_banner.trim().is_empty() {
                                            p.to_string()
                                        } else {
                                            format!("{p}\n{}", snap.status_banner)
                                        },
                                    ),
                                    _ => {
                                        let unsaved = if is_zh {
                                            format!("未保存 · {}", snap.project_name)
                                        } else {
                                            format!("Unsaved · {}", snap.project_name)
                                        };
                                        let tip = if snap.status_banner.trim().is_empty() {
                                            unsaved.clone()
                                        } else {
                                            format!("{unsaved}\n{}", snap.status_banner)
                                        };
                                        (unsaved, tip)
                                    }
                                };
                            let path_chip = Frame::new()
                                .fill(FluentPalette::WELL_BG)
                                .stroke(Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(egui::Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(path_w, 16.0),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&path_display)
                                                        .size(LayoutMetrics::CAPTION_SIZE)
                                                        .color(FluentPalette::TEXT_SECONDARY),
                                                )
                                                .truncate()
                                                .sense(Sense::hover()),
                                            );
                                        },
                                    );
                                });
                            path_chip.response.on_hover_text(full_path_tip);
                        },
                    );
                    r
                } else {
                    Rect::NOTHING
                };

                #[cfg(test)]
                {
                    self.last_top_bar_rects = (left_rect, _center_rect, right_rect);
                }
            });
        handle_frameless_window_chrome(ctx, top_bar_resp.response.rect);

        // Global 22px Bottom Status Bar (strict top -> bottom -> left -> right -> central order)
        egui::TopBottomPanel::bottom("nle_status_bar")
            .exact_height(crate::layout::STATUS_BAR_H)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::symmetric(10, 0)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                let is_zh = i18n::active_locale() == Locale::ZhCn;
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new(if is_zh {
                            "Space 播放 · V 选择 · C 剃刀 · Ctrl+, 设置"
                        } else {
                            "Space Play · V Select · C Razor · Ctrl+, Settings"
                        })
                        .size(crate::layout::CAPTION_FONT)
                        .color(FluentPalette::TEXT_MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let lang_lbl = if is_zh { "中文" } else { "EN" };
                        if ui
                            .add(egui::Button::new(RichText::new(lang_lbl).monospace().size(11.0).color(FluentPalette::TEXT_SECONDARY)).frame(false))
                            .clicked()
                        {
                            self.locale = if is_zh { Locale::EnUs } else { Locale::ZhCn };
                            i18n::set_active_locale(self.locale);
                        }
                        let gpu = &snap.gpu_info;
                        let gpu_short: String = gpu.adapter_name.chars().take(20).collect();
                        let vram_text = if gpu.vram_total_mb >= 1024.0 {
                            format!("{:.1}/{:.1}G", gpu.vram_used_mb / 1024.0, gpu.vram_total_mb / 1024.0)
                        } else {
                            format!("{:.0}/{:.0}M", gpu.vram_used_mb, gpu.vram_total_mb)
                        };
                        ui.label(
                            RichText::new(format!("{gpu_short} · {vram_text}"))
                                .monospace()
                                .size(11.0)
                                .color(FluentPalette::TEXT_SECONDARY),
                        )
                        .on_hover_text(format!("{} ({}) · {:.0}/{:.0} MB", gpu.adapter_name, gpu.backend, gpu.vram_used_mb, gpu.vram_total_mb));
                        if snap.encoder_summary.total > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{} {}/{} ({:.0}%)",
                                    if is_zh { "队列" } else { "Queue" },
                                    snap.encoder_summary.completed,
                                    snap.encoder_summary.total,
                                    snap.encoder_summary.overall_progress_pct
                                ))
                                .monospace()
                                .size(11.0)
                                .color(FluentPalette::TEXT_SECONDARY),
                            );
                        }
                    });
                });
            });

        // Row 2: Fixed 38px Studio Command Bar (Video workspace only)
        if self.workspace_mode != WorkspaceMode::Video {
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
                    ui.spacing_mut().item_spacing.x = 3.0;

                    // Unified 1.5px Vector Ghost Tool Strip
                    for (tool, icon, tip) in [
                        (TimelineTool::Select, Icon::Select, t(I18nKey::SelectTool)),
                        (TimelineTool::Razor, Icon::Razor, t(I18nKey::RazorTool)),
                        (TimelineTool::RippleTrim, Icon::Ripple, t(I18nKey::RippleTool)),
                        (TimelineTool::RollEdit, Icon::Roll, t(I18nKey::RollTool)),
                        (TimelineTool::Slip, Icon::Slip, t(I18nKey::SlipTool)),
                        (TimelineTool::Slide, Icon::Slide, t(I18nKey::SlideTool)),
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
                        t(I18nKey::SnapTip),
                    )
                    .clicked()
                    {
                        self.snap_enabled = !self.snap_enabled;
                    }

                    ui.separator();

                    if ghost_icon_text_button(
                        ui,
                        Icon::Plus,
                        t(I18nKey::Clip),
                        false,
                        t(I18nKey::InsertDemoTip),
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
                    ui.separator();

                    if ghost_icon_button(ui, Icon::Undo, false, snap.can_undo, &format!("{} (Ctrl+Z)", t(I18nKey::Undo)))
                        .clicked()
                    {
                        self.emit(UiCommand::Undo);
                    }
                    if ghost_icon_button(ui, Icon::Redo, false, snap.can_redo, &format!("{} (Ctrl+Y)", t(I18nKey::Redo)))
                        .clicked()
                    {
                        self.emit(UiCommand::Redo);
                    }

                    ui.separator();

                    if ghost_icon_text_button(
                        ui,
                        Icon::Sliders,
                        t(I18nKey::Lut3d),
                        snap.lut_enabled,
                        t(I18nKey::LutTip),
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
                        t(I18nKey::ProxyQuarter),
                        snap.proxy_playback_enabled,
                        t(I18nKey::ProxyTip),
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
                        t(I18nKey::Export),
                        false,
                        t(I18nKey::ExportTip),
                    )
                    .clicked()
                    {
                        self.emit(UiCommand::ExportTimelineVideoAudio);
                    }
                    if ghost_icon_text_button(
                        ui,
                        Icon::Encoder,
                        t(I18nKey::SendEncoderShort),
                        false,
                        t(I18nKey::SendEncoderTip),
                    )
                    .clicked()
                    {
                        self.emit(UiCommand::EncoderSendTimeline {
                            preset_id: "h264_1080p_hq".to_string(),
                        });
                    }
                });
            });
    }

    fn render_left_media_bin(&mut self, ctx: &egui::Context, snap: &UiSnapshot) {
        if !self.show_left_panel {
            return;
        }
        egui::SidePanel::left("nle_media_bin")
            .resizable(true)
            .default_width(220.0)
            .min_width(200.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::same(LayoutMetrics::PANEL_PADDING)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let is_zh_l = i18n::active_locale() == Locale::ZhCn;
                    segmented_control(
                        ui,
                        "left_panel_tabs",
                        &mut self.left_tab,
                        &[
                            (LeftPanelTab::Media, None, t(I18nKey::ProjectMedia)),
                            (LeftPanelTab::Effects, None, t(I18nKey::EffectsTab)),
                            (LeftPanelTab::Subtitles, None, if is_zh_l { "字幕" } else { "Subtitles" }),
                        ],
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ghost_icon_button(ui, Icon::Close, false, true, t(I18nKey::ClosePanel))
                            .clicked()
                        {
                            self.show_left_panel = false;
                        }
                    });
                });
                hairline_divider(ui);

                if self.left_tab == LeftPanelTab::Effects {
                    crate::fx_browser::render_fx_browser(
                        ui,
                        &mut self.fx_browser,
                        snap,
                        self.selected_clip,
                        &self.cmd_tx,
                    );
                    return;
                }

                if self.left_tab == LeftPanelTab::Subtitles {
                    let is_zh = i18n::active_locale() == Locale::ZhCn;
                    ui.label(
                        RichText::new(if is_zh { "本地离线字幕模型" } else { "Local Offline Subtitle Model" })
                            .strong()
                            .size(crate::layout::SECTION_FONT)
                            .color(FluentPalette::TEXT_PRIMARY),
                    );
                    ui.add_space(4.0);
                    let engine_lbl = if snap.whisper_enabled {
                        if is_zh { "Whisper GGML (离线)" } else { "Whisper GGML (Offline)" }
                    } else if is_zh {
                        "内置离线 VAD 引擎"
                    } else {
                        "Built-in Offline VAD"
                    };
                    inline_pill_badge(ui, engine_lbl, FluentPalette::TEXT_SECONDARY);
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(&snap.local_subtitle_model_path)
                            .monospace()
                            .size(11.0)
                            .color(FluentPalette::TEXT_MUTED),
                    )
                    .on_hover_text(&snap.local_subtitle_model_path);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if secondary_button(
                            ui,
                            Some(Icon::Import),
                            if is_zh { "选择模型 (.bin)" } else { "Model (.bin)" },
                            true,
                        )
                        .clicked()
                        {
                            self.emit(UiCommand::SelectLocalSubtitleModel);
                        }
                        if primary_cta_button(
                            ui,
                            None,
                            if is_zh { "本地生成字幕" } else { "Generate" },
                            true,
                            true,
                        )
                        .clicked()
                        {
                            self.emit(UiCommand::AutoTranscribeSubtitles);
                        }
                    });
                    hairline_divider(ui);
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for seg in &snap.sequence.subtitles.cues {
                            let label = format!(
                                "{:.1}s  {}",
                                seg.start_ticks as f64 / TICKS_PER_SECOND as f64,
                                seg.text
                            );
                            if ui.selectable_label(false, RichText::new(label).size(11.5)).clicked() {
                                self.emit(UiCommand::Seek(seg.start_ticks));
                            }
                        }
                    });
                    return;
                }

                egui::ScrollArea::vertical().show(ui, |ui| {
                    if let Some((track_id, clip)) =
                        self.selected_clip.and_then(|id| snap.sequence.find_clip(id))
                    {
                        self.render_clip_inspector(ui, snap, track_id, clip);
                        hairline_divider(ui);
                    } else {
                        ui.label(
                            RichText::new(if i18n::active_locale() == Locale::ZhCn {
                                "未选中片段"
                            } else {
                                "No clip selected"
                            })
                            .size(LayoutMetrics::CAPTION_SIZE)
                            .color(FluentPalette::TEXT_MUTED),
                        );
                        ui.add_space(4.0);
                    }

                    panel_section_header(ui, t(I18nKey::BuiltinSources));
                    ui.add_space(4.0);
                    let presets = [
                        (t(I18nKey::Bars4s), "synthetic://bars?w=640&h=360&fps=30&dur=4", 4),
                        (t(I18nKey::Sweep6s), "synthetic://bars?w=640&h=360&fps=30&dur=6", 6),
                    ];
                    for (name, uri, dur_s) in presets {
                        Frame::new()
                            .fill(FluentPalette::SURFACE_LAYER2)
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(
                                    RichText::new(name)
                                        .strong()
                                        .size(LayoutMetrics::BODY_SIZE)
                                        .color(FluentPalette::TEXT_PRIMARY),
                                );
                                ui.label(
                                    RichText::new(t(I18nKey::SyntheticRes))
                                        .monospace()
                                        .size(LayoutMetrics::CAPTION_SIZE)
                                        .color(FluentPalette::TEXT_MUTED),
                                );
                                ui.add_space(4.0);
                                if secondary_button(ui, Some(Icon::Plus), t(I18nKey::InsertPlayhead), true)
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
                    panel_section_header(ui, t(I18nKey::TimelineClips));
                    ui.add_space(4.0);
                    for track in &snap.sequence.tracks {
                        for clip in &track.clips {
                            let badge = match &clip.kind {
                                ClipKind::PendingPlaceholder(p) => {
                                    format!("AI {:.0}%", p.progress * 100.0)
                                }
                                ClipKind::FailedPlaceholder(_) => t(I18nKey::Failed).to_string(),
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
        &mut self,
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
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    panel_section_header(ui, t(I18nKey::ClipInspector));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                snap.has_attributes_clipboard,
                                egui::Button::new(t(I18nKey::PasteAttributes)).small(),
                            )
                            .clicked()
                        {
                            self.emit(UiCommand::ClipPasteAttributes { clip_id: clip.id });
                        }
                        if ui.small_button(t(I18nKey::CopyAttributes)).clicked() {
                            self.emit(UiCommand::ClipCopyAttributes { clip_id: clip.id });
                        }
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
                        "{} {} · {} {}",
                        t(I18nKey::InPoint),
                        format_timecode(clip.timeline_start, snap.sequence.fps),
                        t(I18nKey::Duration),
                        format_timecode(clip.duration, snap.sequence.fps),
                    ))
                    .monospace()
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::TEXT_MUTED),
                );

                ui.add_space(6.0);
                ui.label(
                    RichText::new(t(I18nKey::BlendMode))
                        .size(LayoutMetrics::CAPTION_SIZE)
                        .color(FluentPalette::TEXT_SECONDARY),
                );
                let is_zh = i18n::active_locale() == Locale::ZhCn;
                let current_blend = clip.transform.blend_mode;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for (mode, label) in [
                        (BlendMode::Normal, t(I18nKey::Normal)),
                        (BlendMode::Multiply, t(I18nKey::Multiply)),
                        (BlendMode::Screen, t(I18nKey::Screen)),
                        (BlendMode::Overlay, t(I18nKey::Overlay)),
                        (BlendMode::SoftLight, if is_zh { "柔光" } else { "Soft" }),
                        (BlendMode::HardLight, if is_zh { "强光" } else { "Hard" }),
                        (BlendMode::Darken, if is_zh { "变暗" } else { "Dark" }),
                        (BlendMode::Lighten, if is_zh { "变亮" } else { "Light" }),
                        (BlendMode::Difference, if is_zh { "差值" } else { "Diff" }),
                        (BlendMode::Add, t(I18nKey::Add)),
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
                        RichText::new(t(I18nKey::ColorGrade))
                            .size(LayoutMetrics::CAPTION_SIZE)
                            .color(FluentPalette::TEXT_SECONDARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(t(I18nKey::ResetGrade)).clicked()
                            && clip.transform.color_grade != ColorGradeParams::default()
                        {
                            self.emit(UiCommand::SetClipColorGrade {
                                clip_id: clip.id,
                                color_grade: ColorGradeParams::default(),
                            });
                        }
                    });
                });

                let mut grade = clip.transform.color_grade.clone();
                let mut changed = false;

                for (label, vals, range) in [
                    (t(I18nKey::Lift), &mut grade.lift, -1.0_f32..=1.0_f32),
                    (t(I18nKey::Gamma), &mut grade.gamma, 0.1_f32..=3.0_f32),
                    (t(I18nKey::Gain), &mut grade.gain, 0.0_f32..=3.0_f32),
                ] {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.add_sized(
                            [72.0, 18.0],
                            egui::Label::new(
                                RichText::new(label)
                                    .size(LayoutMetrics::CAPTION_SIZE)
                                    .color(FluentPalette::TEXT_MUTED),
                            ),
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
                    t(I18nKey::Saturation),
                    &mut grade.saturation,
                    0.0..=2.0,
                    1.0,
                    "",
                    2,
                );
                changed |= inspector_slider(
                    ui,
                    "grade_temp",
                    t(I18nKey::Temp),
                    &mut grade.temperature,
                    -1.0..=1.0,
                    0.0,
                    "",
                    2,
                );
                changed |= inspector_slider(
                    ui,
                    "grade_exp",
                    t(I18nKey::ExposureLabel),
                    &mut grade.exposure,
                    -4.0..=4.0,
                    0.0,
                    " EV",
                    2,
                );
                changed |= inspector_slider(
                    ui,
                    "grade_con",
                    t(I18nKey::ContrastLabel),
                    &mut grade.contrast,
                    -1.0..=1.0,
                    0.0,
                    "",
                    2,
                );
                changed |= inspector_slider(
                    ui,
                    "grade_sharpen",
                    t(I18nKey::SharpenLabel),
                    &mut grade.sharpen,
                    0.0..=1.0,
                    0.0,
                    "",
                    2,
                );

                if changed && grade != clip.transform.color_grade {
                    self.emit(UiCommand::ClipSetColorFull {
                        clip_id: clip.id,
                        color: grade,
                    });
                }

                // Transform + Keyframes + Collapsible Speed & FX Stack
                hairline_divider(ui);
                let local_pts = (snap.sequence.playhead - clip.timeline_start).max(0);
                let mut xform = clip.transform.clone();
                let mut xform_changed = false;
                xform_changed |= inspector_slider(ui, "xf_px", if is_zh { "位置 X" } else { "Pos X" }, &mut xform.pos_x, -1.0..=1.0, 0.0, "", 3);
                xform_changed |= inspector_slider(ui, "xf_py", if is_zh { "位置 Y" } else { "Pos Y" }, &mut xform.pos_y, -1.0..=1.0, 0.0, "", 3);
                xform_changed |= inspector_slider(ui, "xf_sx", if is_zh { "缩放 X" } else { "Scale X" }, &mut xform.scale_x, 0.1..=4.0, 1.0, "x", 2);
                if !xform.scale_locked {
                    xform_changed |= inspector_slider(ui, "xf_sy", if is_zh { "缩放 Y" } else { "Scale Y" }, &mut xform.scale_y, 0.1..=4.0, 1.0, "x", 2);
                }
                xform_changed |= inspector_slider(ui, "xf_rot", if is_zh { "旋转" } else { "Rotate" }, &mut xform.rotation_deg, -360.0..=360.0, 0.0, "°", 1);
                xform_changed |= inspector_slider(ui, "xf_op", if is_zh { "不透明度" } else { "Opacity" }, &mut xform.opacity, 0.0..=1.0, 1.0, "", 2);
                if xform_changed {
                    if xform.scale_locked {
                        xform.scale_y = xform.scale_x;
                    }
                    self.emit(UiCommand::ClipSetTransformFull {
                        clip_id: clip.id,
                        transform: xform.clone(),
                    });
                }

                // Keyframe interpolation + Add / Prev / Next / Remove controls
                ui.horizontal_wrapped(|ui| {
                    for (mode, lbl) in [
                        (nle_core::InterpolationMode::Linear, if is_zh { "线性" } else { "Lin" }),
                        (
                            nle_core::InterpolationMode::Bezier {
                                in_tangent: (0.42, 0.0),
                                out_tangent: (0.58, 1.0),
                            },
                            if is_zh { "缓动" } else { "Ease" },
                        ),
                        (nle_core::InterpolationMode::Hold, if is_zh { "定格" } else { "Hold" }),
                    ] {
                        if ui.selectable_label(self.keyframe_interp_mode == mode, lbl).clicked() {
                            self.keyframe_interp_mode = mode;
                        }
                    }
                    if ui.small_button("◆ PosX").clicked() {
                        self.emit(UiCommand::ClipUpsertKeyframe {
                            clip_id: clip.id,
                            param_name: "pos_x".into(),
                            time_ticks: local_pts,
                            value: xform.pos_x,
                            interpolation: self.keyframe_interp_mode,
                        });
                    }
                    if ui.small_button("◆ Scale").clicked() {
                        self.emit(UiCommand::ClipUpsertKeyframe {
                            clip_id: clip.id,
                            param_name: "scale_x".into(),
                            time_ticks: local_pts,
                            value: xform.scale_x,
                            interpolation: self.keyframe_interp_mode,
                        });
                    }
                    if ui.small_button("◆ Opacity").clicked() {
                        self.emit(UiCommand::ClipUpsertKeyframe {
                            clip_id: clip.id,
                            param_name: "opacity".into(),
                            time_ticks: local_pts,
                            value: xform.opacity,
                            interpolation: self.keyframe_interp_mode,
                        });
                    }
                    if ui.small_button("× ◆").clicked() {
                        self.emit(UiCommand::ClipRemoveKeyframe {
                            clip_id: clip.id,
                            param_name: "pos_x".into(),
                            time_ticks: local_pts,
                        });
                    }
                    let mut all_kf_times: Vec<TimeTicks> = clip
                        .transform
                        .pos_x_keyframes
                        .keyframes
                        .iter()
                        .chain(clip.transform.scale_x_keyframes.keyframes.iter())
                        .chain(clip.transform.opacity_keyframes.keyframes.iter())
                        .map(|k| k.time)
                        .collect();
                    all_kf_times.sort_unstable();
                    all_kf_times.dedup();
                    if ui.small_button("◀ ◆").clicked() {
                        if let Some(prev) = all_kf_times.iter().rev().find(|&&t| t < local_pts) {
                            self.emit(UiCommand::Seek(clip.timeline_start + *prev));
                        }
                    }
                    if ui.small_button("◆ ▶").clicked() {
                        if let Some(next) = all_kf_times.iter().find(|&&t| t > local_pts) {
                            self.emit(UiCommand::Seek(clip.timeline_start + *next));
                        }
                    }
                });

                egui::CollapsingHeader::new(t(I18nKey::SpeedRate))
                    .id_salt(("insp_speed", clip.id))
                    .default_open(false)
                    .show(ui, |ui| {
                        let mut spd = clip.speed.clone();
                        let mut spd_changed = inspector_slider(
                            ui,
                            "clip_spd",
                            t(I18nKey::SpeedRate),
                            &mut spd.rate,
                            0.1..=10.0,
                            1.0,
                            "x",
                            2,
                        );
                        ui.horizontal(|ui| {
                            spd_changed |= ui.checkbox(&mut spd.reversed, t(I18nKey::ReverseClip)).changed();
                            let mut frozen = spd.freeze_frame_ticks.is_some();
                            if ui.checkbox(&mut frozen, t(I18nKey::FreezeFrame)).changed() {
                                spd.freeze_frame_ticks = if frozen { Some(local_pts) } else { None };
                                spd_changed = true;
                            }
                        });
                        if spd_changed {
                            self.emit(UiCommand::ClipSetSpeed {
                                clip_id: clip.id,
                                speed: spd,
                            });
                        }
                    });

                egui::CollapsingHeader::new("FX")
                    .id_salt(("insp_fx", clip.id))
                    .default_open(!clip.effects.is_empty())
                    .show(ui, |ui| {
                        if clip.effects.is_empty() {
                            ui.label(
                                RichText::new(if is_zh { "暂无特效" } else { "No FX" })
                                    .size(LayoutMetrics::CAPTION_SIZE)
                                    .color(FluentPalette::TEXT_MUTED),
                            );
                        }
                        for (idx, fx) in clip.effects.iter().enumerate() {
                            ui.horizontal(|ui| {
                                let mut enabled = fx.enabled;
                                if ui.checkbox(&mut enabled, &fx.name).changed() {
                                    self.emit(UiCommand::ClipToggleEffectBypass {
                                        clip_id: clip.id,
                                        effect_id: fx.id,
                                    });
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("×").clicked() {
                                        self.emit(UiCommand::ClipRemoveEffect {
                                            clip_id: clip.id,
                                            effect_id: fx.id,
                                        });
                                    }
                                    if idx > 0 && ui.small_button("↑").clicked() {
                                        self.emit(UiCommand::ClipReorderEffect {
                                            clip_id: clip.id,
                                            from_index: idx,
                                            to_index: idx - 1,
                                        });
                                    }
                                });
                            });
                            for (p_key, p_val) in &fx.params {
                                let mut val = *p_val;
                                let max_r = if p_key.contains("radius") || p_key.contains("px") || p_key.contains("distance") {
                                    40.0
                                } else {
                                    2.0
                                };
                                if inspector_slider(
                                    ui,
                                    &format!("fx_{}_{}", fx.id, p_key),
                                    p_key,
                                    &mut val,
                                    0.0..=max_r,
                                    *p_val,
                                    "",
                                    2,
                                ) {
                                    self.emit(UiCommand::ClipUpdateEffectParam {
                                        clip_id: clip.id,
                                        effect_id: fx.id,
                                        param_key: p_key.clone(),
                                        value: val,
                                    });
                                }
                            }
                        }
                    });

                hairline_divider(ui);

                // Phase 3: HSL Secondary Qualification & Grading
                let mut hsl = clip.transform.hsl_secondary;
                let mut hsl_changed = false;
                ui.horizontal(|ui| {
                    hsl_changed |= ui.checkbox(&mut hsl.enabled, t(I18nKey::HslSecondary)).changed();
                    if hsl.enabled {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button(t(I18nKey::ResetHsl)).clicked() {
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
                        t(I18nKey::Hue),
                        &mut hsl.hue_center_deg,
                        0.0..=360.0,
                        0.0,
                        "°",
                        0,
                    );
                    hsl_changed |= inspector_slider(
                        ui,
                        "hsl_rng",
                        t(I18nKey::Range),
                        &mut hsl.hue_width_deg,
                        5.0..=120.0,
                        30.0,
                        "°",
                        0,
                    );
                    hsl_changed |= inspector_slider(
                        ui,
                        "hsl_shf",
                        t(I18nKey::Shift),
                        &mut hsl.hue_shift_deg,
                        -180.0..=180.0,
                        0.0,
                        "°",
                        0,
                    );
                    hsl_changed |= inspector_slider(
                        ui,
                        "hsl_sat",
                        t(I18nKey::Sat),
                        &mut hsl.sat_scale,
                        0.0..=2.5,
                        1.0,
                        "×",
                        2,
                    );
                    hsl_changed |= inspector_slider(
                        ui,
                        "hsl_lum",
                        t(I18nKey::Luma),
                        &mut hsl.lum_offset,
                        -0.5..=0.5,
                        0.0,
                        "",
                        2,
                    );
                    hsl_changed |= ui.checkbox(&mut hsl.show_mask, t(I18nKey::ShowMatte)).changed();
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
                mask_changed |= ui.checkbox(&mut mask.enabled, t(I18nKey::BezierMask)).changed();
                if mask.enabled {
                    mask_changed |= inspector_slider(
                        ui,
                        "mask_fth",
                        t(I18nKey::Feather),
                        &mut mask.feather_px,
                        0.0..=24.0,
                        4.0,
                        " px",
                        1,
                    );
                    mask_changed |= ui.checkbox(&mut mask.invert, t(I18nKey::InvertMask)).changed();
                    if secondary_button(ui, None, t(I18nKey::TrackFrame), true).clicked() {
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
                matte_changed |= ui.checkbox(&mut matte.enabled, t(I18nKey::SmartMatte)).changed();
                if matte.enabled {
                    matte_changed |= inspector_slider(
                        ui,
                        "matte_thr",
                        t(I18nKey::Threshold),
                        &mut matte.threshold,
                        0.05..=0.80,
                        0.30,
                        "",
                        2,
                    );
                    matte_changed |= inspector_slider(
                        ui,
                        "matte_sft",
                        t(I18nKey::Softness),
                        &mut matte.softness,
                        0.02..=0.40,
                        0.12,
                        "",
                        2,
                    );
                    matte_changed |= ui.checkbox(&mut matte.invert, t(I18nKey::InvertMask)).changed();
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
                        t(I18nKey::RegenProxy)
                    } else {
                        t(I18nKey::GenProxy)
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
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new(t(I18nKey::I2vTitle))
                        .strong()
                        .size(LayoutMetrics::BODY_SIZE),
                );
                ui.add_space(4.0);

                ui.horizontal(|ui| {
                    if ui.small_button(t(I18nKey::CaptureFirstFrame)).clicked() {
                        self.emit(UiCommand::CaptureAiReferenceFrame {
                            slot: AiFrameSlot::First,
                        });
                    }
                    let (badge, col) = if snap.i2v_first_frame_ready {
                        (t(I18nKey::FirstReady), FluentPalette::CLIP_AUDIO_ACCENT)
                    } else {
                        (t(I18nKey::FirstEmpty), FluentPalette::CLIP_AI_PENDING_ACCENT)
                    };
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(badge).size(11.0).color(col));
                    });
                });

                if self.ai_mode == AiGenerationMode::FirstLastFrame {
                    ui.horizontal(|ui| {
                        if ui.small_button(t(I18nKey::CaptureLastFrame)).clicked() {
                            self.emit(UiCommand::CaptureAiReferenceFrame {
                                slot: AiFrameSlot::Last,
                            });
                        }
                        let (badge, col) = if snap.i2v_last_frame_ready {
                            (t(I18nKey::LastReady), FluentPalette::CLIP_AUDIO_ACCENT)
                        } else {
                            (t(I18nKey::LastEmpty), FluentPalette::CLIP_AI_PENDING_ACCENT)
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
            .default_width(260.0)
            .min_width(240.0)
            .frame(
                Frame::new()
                    .fill(FluentPalette::SURFACE_LAYER1)
                    .inner_margin(egui::Margin::same(LayoutMetrics::PANEL_PADDING)),
            )
            .show_separator_line(true)
            .show(ctx, |ui| {
                // 2-row Recessed Segmented Control for right-panel tabs (no horizontal scroll/clipping)
                ui.horizontal(|ui| {
                    segmented_control(
                        ui,
                        "right_panel_tabs_r1",
                        &mut self.right_tab,
                        &[
                            (RightPanelTab::AiPlugins, None, t(I18nKey::AiTab)),
                            (RightPanelTab::AiControl, None, t(I18nKey::AiControlTab)),
                            (RightPanelTab::Effects, None, t(I18nKey::EffectsTab)),
                            (RightPanelTab::AudioMixer, None, t(I18nKey::Mixer)),
                        ],
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ghost_icon_button(ui, Icon::Close, false, true, t(I18nKey::ClosePanel))
                            .clicked()
                        {
                            self.show_right_panel = false;
                        }
                    });
                });
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    segmented_control(
                        ui,
                        "right_panel_tabs_r2",
                        &mut self.right_tab,
                        &[
                            (RightPanelTab::Subtitles, None, t(I18nKey::CaptionsTab)),
                            (RightPanelTab::SmartCut, None, t(I18nKey::SmartCut)),
                            (RightPanelTab::Scopes, None, if crate::i18n::active_locale() == Locale::ZhCn { "示波器" } else { "Scopes" }),
                            (RightPanelTab::Ecosystem, None, t(I18nKey::EcosystemTab)),
                        ],
                    );
                });
                hairline_divider(ui);

                match self.right_tab {
                    RightPanelTab::AiControl => {
                        crate::ai_control_panel::render_ai_control_panel(
                            ui,
                            &mut self.ai_control,
                            snap,
                            &self.cmd_tx,
                        );
                        return;
                    }
                    RightPanelTab::Effects => {
                        crate::fx_browser::render_fx_browser(
                            ui,
                            &mut self.fx_browser,
                            snap,
                            self.selected_clip,
                            &self.cmd_tx,
                        );
                        return;
                    }
                    RightPanelTab::AudioMixer => {
                        self.render_audio_mixer_tab(ui, snap);
                        return;
                    }
                    RightPanelTab::Subtitles => {
                        self.render_subtitles_tab(ui, snap);
                        return;
                    }
                    RightPanelTab::SmartCut => {
                        self.render_smart_cut_panel(ui, snap);
                        return;
                    }
                    RightPanelTab::Scopes => {
                        crate::video_pro_panel::render_video_pro_panel(
                            ui,
                            &mut self.video_pro,
                            snap,
                            self.selected_clip,
                            &self.cmd_tx,
                        );
                        return;
                    }
                    RightPanelTab::Ecosystem => {
                        self.render_ecosystem_tab(ui, snap);
                        return;
                    }
                    RightPanelTab::AiPlugins => {}
                }

                panel_section_header(ui, t(I18nKey::AiVideo));
                ui.label(
                    RichText::new(t(I18nKey::ManifestNote))
                        .size(LayoutMetrics::CAPTION_SIZE)
                        .color(FluentPalette::TEXT_MUTED),
                );
                ui.add_space(4.0);

                egui::ScrollArea::vertical().show(ui, |ui| {
                    // Generation Mode segmented switcher
                    segmented_control(
                        ui,
                        "ai_mode_seg",
                        &mut self.ai_mode,
                        &[
                            (AiGenerationMode::TextToVideo, None, t(I18nKey::T2v)),
                            (AiGenerationMode::ImageToVideo, None, t(I18nKey::I2v)),
                            (AiGenerationMode::FirstLastFrame, None, t(I18nKey::FirstLast)),
                        ],
                    );

                    ui.add_space(6.0);
                    self.render_ai_reference_frame_controls(ui, snap);
                    ui.add_space(8.0);

                    if snap.plugins.is_empty() {
                        ui.label(t(I18nKey::NoPlugins));
                        return;
                    }
                    if self.selected_plugin_idx >= snap.plugins.len() {
                        self.selected_plugin_idx = 0;
                    }
                    let plugin: PluginSummaryView = snap.plugins[self.selected_plugin_idx].clone();

                    // Provider dropdown
                    egui::ComboBox::from_label(t(I18nKey::Provider))
                        .selected_text(&plugin.name)
                        .show_ui(ui, |ui| {
                            for (idx, p) in snap.plugins.iter().enumerate() {
                                ui.selectable_value(&mut self.selected_plugin_idx, idx, &p.name);
                            }
                        });

                    ui.add_space(8.0);

                    // Borderless elevated API Key section (scales fluidly with side panel width)
                    Frame::new()
                        .fill(FluentPalette::SURFACE_LAYER2)
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(t(I18nKey::ApiKeyLabel))
                                        .strong()
                                        .size(LayoutMetrics::BODY_SIZE),
                                );
                                let (status_txt, status_color) = if plugin.has_api_key {
                                    (t(I18nKey::Configured), FluentPalette::CLIP_AUDIO_ACCENT)
                                } else {
                                    (t(I18nKey::NotSet), FluentPalette::CLIP_AI_PENDING_ACCENT)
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
                                    .desired_width(ui.available_width())
                                    .hint_text(t(I18nKey::KeyHint)),
                            );
                            ui.horizontal(|ui| {
                                if secondary_button(
                                    ui,
                                    Some(Icon::Key),
                                    t(I18nKey::SaveKey),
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
                                if secondary_button(ui, None, t(I18nKey::Clear), plugin.has_api_key).clicked()
                                {
                                    self.emit(UiCommand::DeletePluginApiKey {
                                        plugin_id: plugin.id.clone(),
                                    });
                                }
                            });

                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(t(I18nKey::BaseUrl))
                                    .size(LayoutMetrics::CAPTION_SIZE)
                                    .color(FluentPalette::TEXT_MUTED),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut self.base_url_draft)
                                    .desired_width(ui.available_width())
                                    .hint_text(&plugin.default_base_url),
                            );
                        });

                    ui.add_space(8.0);

                    ui.checkbox(
                        &mut self.use_mock_transport,
                        t(I18nKey::MockProvider),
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
                        t(I18nKey::GenerateInsert),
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
                            RichText::new(t(I18nKey::NeedApiKey))
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::CLIP_AI_PENDING_ACCENT),
                        );
                    }
                });
            });
    }

    fn render_smart_cut_panel(&mut self, ui: &mut Ui, snap: &UiSnapshot) {
        panel_section_header(ui, t(I18nKey::SmartCut));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.smart_cut_subtab, 0, t(I18nKey::BeatSyncTab));
            ui.selectable_value(&mut self.smart_cut_subtab, 1, t(I18nKey::SilenceCutTab));
            ui.selectable_value(&mut self.smart_cut_subtab, 2, t(I18nKey::TextRoughCutTab));
        });
        hairline_divider(ui);

        egui::ScrollArea::vertical().show(ui, |ui| match self.smart_cut_subtab {
            0 => {
                ui.checkbox(&mut self.smart_cut_use_midi, t(I18nKey::UseMidiTrack));
                ui.add_space(6.0);
                if secondary_button(ui, None, t(I18nKey::AnalyzeBeats), true).clicked() {
                    self.emit(UiCommand::SmartCutAnalyzeBeats {
                        use_midi_track: self.smart_cut_use_midi,
                    });
                }
                ui.add_space(6.0);
                let is_zh = i18n::active_locale() == Locale::ZhCn;
                ui.label(
                    RichText::new(if is_zh {
                        format!("{:.1} BPM · {} 个节拍", snap.detected_bpm, snap.beat_markers.len())
                    } else {
                        format!("{:.1} BPM · {} beats", snap.detected_bpm, snap.beat_markers.len())
                    })
                    .monospace()
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::TEXT_SECONDARY),
                );
                ui.add_space(8.0);
                let interval_label = |iv: nle_core::BeatSyncInterval| -> &'static str {
                    match (iv, is_zh) {
                        (nle_core::BeatSyncInterval::Every1Beat, true) => "每 1 拍",
                        (nle_core::BeatSyncInterval::Every2Beats, true) => "每 2 拍",
                        (nle_core::BeatSyncInterval::Every4Beats, true) => "每 4 拍",
                        (nle_core::BeatSyncInterval::DownbeatsOnly, true) => "仅重拍",
                        (nle_core::BeatSyncInterval::Every1Beat, false) => "Every 1 Beat",
                        (nle_core::BeatSyncInterval::Every2Beats, false) => "Every 2 Beats",
                        (nle_core::BeatSyncInterval::Every4Beats, false) => "Every 4 Beats",
                        (nle_core::BeatSyncInterval::DownbeatsOnly, false) => "Downbeats Only",
                    }
                };
                egui::ComboBox::from_id_salt("smart_cut_beat_interval")
                    .selected_text(interval_label(self.smart_cut_interval))
                    .show_ui(ui, |ui| {
                        for iv in [
                            nle_core::BeatSyncInterval::Every1Beat,
                            nle_core::BeatSyncInterval::Every2Beats,
                            nle_core::BeatSyncInterval::Every4Beats,
                            nle_core::BeatSyncInterval::DownbeatsOnly,
                        ] {
                            ui.selectable_value(&mut self.smart_cut_interval, iv, interval_label(iv));
                        }
                    });
                ui.add_space(8.0);
                if primary_cta_button(ui, None, t(I18nKey::AssembleToBeats), true, false).clicked()
                {
                    self.emit(UiCommand::SmartCutAssembleToBeats {
                        interval: self.smart_cut_interval,
                    });
                }
            }
            1 => {
                inspector_slider(
                    ui,
                    "sil_thresh",
                    t(I18nKey::SilenceThresholdDb),
                    &mut self.silence_threshold_db,
                    -65.0..=-18.0,
                    -42.0,
                    "dB",
                    1,
                );
                inspector_slider(
                    ui,
                    "sil_min_ms",
                    t(I18nKey::MinSilenceMs),
                    &mut self.silence_min_ms,
                    120.0..=1500.0,
                    350.0,
                    "ms",
                    0,
                );
                inspector_slider(
                    ui,
                    "sil_pad_ms",
                    t(I18nKey::SilencePaddingMs),
                    &mut self.silence_padding_ms,
                    0.0..=200.0,
                    60.0,
                    "ms",
                    0,
                );
                ui.add_space(6.0);
                if secondary_button(ui, None, t(I18nKey::ScanSilences), true).clicked() {
                    self.emit(UiCommand::SmartCutScanSilences {
                        threshold_db: self.silence_threshold_db,
                        min_silence_ms: self.silence_min_ms,
                        padding_ms: self.silence_padding_ms,
                    });
                }
                ui.add_space(6.0);
                let saved_sec: f64 = snap
                    .detected_silences
                    .iter()
                    .map(|(s, e)| seconds_from_ticks((e - s).max(0)))
                    .sum();
                let is_zh = i18n::active_locale() == Locale::ZhCn;
                ui.label(
                    RichText::new(if is_zh {
                        format!("{} 段静音 · 节省 {saved_sec:.2}s", snap.detected_silences.len())
                    } else {
                        format!("{} silences · -{saved_sec:.2}s", snap.detected_silences.len())
                    })
                    .monospace()
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::TEXT_SECONDARY),
                );
                ui.add_space(8.0);
                if primary_cta_button(
                    ui,
                    None,
                    t(I18nKey::RippleDeleteSilences),
                    !snap.detected_silences.is_empty(),
                    false,
                )
                .clicked()
                {
                    self.emit(UiCommand::SmartCutApplySilenceRipple);
                }
            }
            _ => {
                ui.checkbox(&mut self.text_cut_link_ripple, t(I18nKey::LinkTimelineRipple));
                ui.add_space(6.0);
                ui.label(t(I18nKey::FillerKeywords));
                ui.text_edit_singleline(&mut self.filler_keywords_draft);
                ui.add_space(6.0);
                if secondary_button(ui, None, t(I18nKey::DeleteFillerCues), true).clicked() {
                    let kws: Vec<String> = self
                        .filler_keywords_draft
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    self.emit(UiCommand::SmartCutBatchDeleteFillerCues {
                        keywords: kws,
                        ripple_timeline: self.text_cut_link_ripple,
                    });
                }
                ui.add_space(8.0);
                for cue in &snap.sequence.subtitles.cues {
                    ui.horizontal(|ui| {
                        if ui.selectable_label(false, &cue.text).clicked() {
                            self.emit(UiCommand::Seek(cue.start_ticks));
                        }
                        if ui.small_button("×").clicked() {
                            self.emit(UiCommand::SmartCutDeleteSubtitleCue {
                                cue_id: cue.id,
                                ripple_timeline: self.text_cut_link_ripple,
                            });
                        }
                    });
                }
            }
        });
    }

    fn render_audio_mixer_tab(&self, ui: &mut Ui, snap: &UiSnapshot) {
        panel_section_header(ui, t(I18nKey::AudioMixer));
        let is_zh = i18n::active_locale() == Locale::ZhCn;
        ui.label(
            RichText::new(if is_zh {
                "48 kHz 无锁 C++20 · 三段均衡 · 压缩 · 降噪"
            } else {
                "48 kHz Lock-Free C++20 · 3-Band EQ · Comp · Denoise"
            })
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
                    RichText::new(t(I18nKey::MasterVu))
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
                                    t(I18nKey::Solo),
                                    mixer.solo,
                                    t(I18nKey::SoloTip),
                                )
                                .clicked()
                                {
                                    mixer.solo = !mixer.solo;
                                    changed = true;
                                }
                                if ghost_icon_text_button(
                                    ui,
                                    if track.muted { Icon::Mute } else { Icon::Volume },
                                    t(I18nKey::Mute),
                                    track.muted,
                                    t(I18nKey::MuteTip),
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
                            t(I18nKey::Gain),
                            &mut mixer.gain_db,
                            -48.0..=12.0,
                            0.0,
                            " dB",
                            1,
                        );
                        changed |= inspector_slider(
                            ui,
                            &format!("pan_{tid}"),
                            t(I18nKey::Pan),
                            &mut mixer.pan,
                            -1.0..=1.0,
                            0.0,
                            "",
                            2,
                        );

                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(t(I18nKey::Eq3))
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::TEXT_MUTED),
                        );
                        changed |= inspector_slider(
                            ui,
                            &format!("eql_{tid}"),
                            t(I18nKey::LowEq),
                            &mut mixer.eq_low_db,
                            -12.0..=12.0,
                            0.0,
                            " dB",
                            1,
                        );
                        changed |= inspector_slider(
                            ui,
                            &format!("eqm_{tid}"),
                            t(I18nKey::MidEq),
                            &mut mixer.eq_mid_db,
                            -12.0..=12.0,
                            0.0,
                            " dB",
                            1,
                        );
                        changed |= inspector_slider(
                            ui,
                            &format!("eqh_{tid}"),
                            t(I18nKey::HighEq),
                            &mut mixer.eq_high_db,
                            -12.0..=12.0,
                            0.0,
                            " dB",
                            1,
                        );

                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(t(I18nKey::Dynamics))
                                .size(LayoutMetrics::CAPTION_SIZE)
                                .color(FluentPalette::TEXT_MUTED),
                        );
                        changed |= inspector_slider(
                            ui,
                            &format!("cmp_{tid}"),
                            t(I18nKey::CompRatio),
                            &mut mixer.comp_ratio,
                            1.0..=12.0,
                            2.0,
                            ":1",
                            1,
                        );
                        changed |= inspector_slider(
                            ui,
                            &format!("dn_{tid}"),
                            t(I18nKey::Denoise),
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
        panel_section_header(ui, t(I18nKey::Captions));
        let engine_label = if snap.whisper_enabled {
            t(I18nKey::WhisperOn)
        } else {
            t(I18nKey::WhisperOff)
        };
        ui.label(
            RichText::new(engine_label)
                .size(LayoutMetrics::CAPTION_SIZE)
                .color(FluentPalette::TEXT_MUTED),
        );
        ui.add_space(8.0);

        let mut enabled = snap.sequence.subtitles.enabled;
        if ui.checkbox(&mut enabled, t(I18nKey::ShowCaptions)).changed() {
            self.emit(UiCommand::ToggleSubtitlesEnabled);
        }

        ui.add_space(6.0);
        if primary_cta_button(
            ui,
            Some(Icon::Audio),
            t(I18nKey::AutoTranscribe),
            true,
            true,
        )
        .clicked()
        {
            self.emit(UiCommand::AutoTranscribeSubtitles);
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if secondary_button(ui, Some(Icon::Export), t(I18nKey::ExportSrt), true).clicked() {
                self.emit(UiCommand::ExportSubtitlesSrt);
            }
            if secondary_button(ui, Some(Icon::Export), t(I18nKey::ExportAss), true).clicked() {
                self.emit(UiCommand::ExportSubtitlesAss);
            }
        });

        hairline_divider(ui);
        ui.label(
            RichText::new(format!("{} ({})", t(I18nKey::SubtitleCues), snap.sequence.subtitles.cues.len()))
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
                        ui.set_min_width(ui.available_width());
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
        panel_section_header(ui, t(I18nKey::Ecosystem));
        let onnx_status = if snap.onnx_enabled {
            t(I18nKey::OnnxOn)
        } else {
            t(I18nKey::OnnxOff)
        };
        ui.label(
            RichText::new(onnx_status)
                .size(LayoutMetrics::CAPTION_SIZE)
                .color(FluentPalette::TEXT_MUTED),
        );
        ui.add_space(8.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            // 1. On-Demand Local AI Models (borderless fluid card)
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER2)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(t(I18nKey::LocalModels))
                            .strong()
                            .size(LayoutMetrics::BODY_SIZE),
                    );
                    ui.label(
                        RichText::new(t(I18nKey::ModelCacheNote))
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
                                    RichText::new(t(I18nKey::Installed))
                                        .size(LayoutMetrics::CAPTION_SIZE)
                                        .color(FluentPalette::CLIP_AUDIO_ACCENT),
                                );
                                if secondary_button(ui, Some(Icon::Trash), t(I18nKey::Remove), true).clicked()
                                {
                                    self.emit(UiCommand::DeleteAiModel {
                                        model_id: m.id.clone(),
                                    });
                                }
                            } else if let Some(pct) = m.download_progress {
                                ui.label(
                                    RichText::new(format!("{} {:.0}%...", t(I18nKey::Downloading), pct * 100.0))
                                        .monospace()
                                        .size(LayoutMetrics::CAPTION_SIZE)
                                        .color(FluentPalette::CLIP_AI_PENDING_ACCENT),
                                );
                            } else if secondary_button(ui, Some(Icon::Import), t(I18nKey::DownloadModel), true)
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

            // 2. VST3 Audio Plugin Host (borderless fluid card)
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER2)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(t(I18nKey::Vst3Host))
                                .strong()
                                .size(LayoutMetrics::BODY_SIZE),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if secondary_button(ui, None, t(I18nKey::ScanVst3), true).clicked() {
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

            // 3. Sandboxed Script Effects (borderless fluid card)
            Frame::new()
                .fill(FluentPalette::SURFACE_LAYER2)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(t(I18nKey::ScriptEffects))
                            .strong()
                            .size(LayoutMetrics::BODY_SIZE),
                    );
                    let none_sel = snap.active_script_effect.is_none();
                    if ui.selectable_label(none_sel, t(I18nKey::Bypass)).clicked() {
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
                        if inspector_slider(ui, "script_fx_mix", t(I18nKey::Mix), &mut mix, 0.0..=1.0, 0.75, "", 2) {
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

                // Interactive 8-point Transform Gizmo for selected Video/Adjustment clip
                if let Some((tid, clip)) = self.selected_clip.and_then(|id| snap.sequence.find_clip(id)) {
                    if snap.sequence.track(tid).is_some_and(|t| matches!(t.kind, TrackKind::Video | TrackKind::Adjustment)) {
                        let cx = video_rect.center().x + clip.transform.pos_x * (video_rect.width() * 0.5);
                        let cy = video_rect.center().y + clip.transform.pos_y * (video_rect.height() * 0.5);
                        let gw = (video_rect.width() * clip.transform.scale_x.abs()).clamp(24.0, video_rect.width() * 2.0);
                        let gh = (video_rect.height() * clip.transform.scale_y.abs()).clamp(18.0, video_rect.height() * 2.0);
                        let gizmo_rect = Rect::from_center_size(Pos2::new(cx, cy), Vec2::new(gw, gh))
                            .intersect(video_rect.expand(4.0));
                        painter.rect_stroke(
                            gizmo_rect,
                            CornerRadius::ZERO,
                            Stroke::new(1.0_f32, FluentPalette::ACCENT_LIGHT),
                            egui::StrokeKind::Outside,
                        );
                        for pt in [
                            gizmo_rect.left_top(),
                            gizmo_rect.center_top(),
                            gizmo_rect.right_top(),
                            gizmo_rect.right_center(),
                            gizmo_rect.right_bottom(),
                            gizmo_rect.center_bottom(),
                            gizmo_rect.left_bottom(),
                            gizmo_rect.left_center(),
                        ] {
                            painter.rect_filled(
                                Rect::from_center_size(pt, Vec2::splat(6.0)),
                                CornerRadius::same(1),
                                FluentPalette::ACCENT_LIGHT,
                            );
                        }
                        let gizmo_resp = ui.interact(gizmo_rect, ui.id().with("monitor_gizmo"), Sense::drag());
                        if gizmo_resp.drag_started() {
                            if let Some(pos) = gizmo_resp.interact_pointer_pos() {
                                self.gizmo_drag_start = Some((clip.id, pos, clip.transform.clone()));
                            }
                        } else if gizmo_resp.dragged() {
                            if let (Some((cid, start_pos, orig)), Some(pos)) = (&self.gizmo_drag_start, gizmo_resp.interact_pointer_pos()) {
                                if *cid == clip.id {
                                    let mut next = orig.clone();
                                    next.pos_x = orig.pos_x + (pos.x - start_pos.x) / (video_rect.width() * 0.5).max(1.0);
                                    next.pos_y = orig.pos_y + (pos.y - start_pos.y) / (video_rect.height() * 0.5).max(1.0);
                                    self.emit(UiCommand::ClipSetTransformFull { clip_id: clip.id, transform: next });
                                }
                            }
                        } else if gizmo_resp.drag_stopped() {
                            self.gizmo_drag_start = None;
                        }
                    }
                }
                } else {
                    painter.text(
                        video_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        t(I18nKey::NoClipPlayhead),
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
                        Color32::from_rgb(20, 20, 24),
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
                if snap.safe_guides.show_title_action_safe {
                    let action_r = video_rect.shrink2(video_rect.size() * 0.05);
                    let title_r = video_rect.shrink2(video_rect.size() * 0.10);
                    painter.rect_stroke(action_r, 0.0, Stroke::new(1.0_f32, Color32::from_rgb(120, 120, 128)), egui::StrokeKind::Inside);
                    painter.rect_stroke(title_r, 0.0, Stroke::new(1.0_f32, Color32::from_rgb(90, 90, 98)), egui::StrokeKind::Inside);
                }
                if snap.safe_guides.show_rule_of_thirds {
                    for f in [1.0_f32 / 3.0_f32, 2.0_f32 / 3.0_f32] {
                        let x = video_rect.left() + video_rect.width() * f;
                        let y = video_rect.top() + video_rect.height() * f;
                        painter.line_segment([Pos2::new(x, video_rect.top()), Pos2::new(x, video_rect.bottom())], Stroke::new(1.0_f32, Color32::from_rgb(80, 80, 88)));
                        painter.line_segment([Pos2::new(video_rect.left(), y), Pos2::new(video_rect.right(), y)], Stroke::new(1.0_f32, Color32::from_rgb(80, 80, 88)));
                    }
                }
                if let Some(sub_text) = &snap.active_subtitle {
                    let sub_center = Pos2::new(video_rect.center().x, video_rect.bottom() - 28.0);
                    let pill_w = (video_rect.width() * 0.86).clamp(180.0, 620.0);
                    let pill_rect = Rect::from_center_size(sub_center, Vec2::new(pill_w, 30.0));
                    painter.rect_filled(
                        pill_rect,
                        CornerRadius::same(5),
                        Color32::from_rgb(12, 12, 14),
                    );
                    painter.rect_stroke(
                        pill_rect,
                        CornerRadius::same(5),
                        Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE),
                        egui::StrokeKind::Inside,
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
                    if ghost_icon_button(ui, Icon::JumpStart, false, true, t(I18nKey::JumpStart)).clicked()
                    {
                        self.emit(UiCommand::Seek(0));
                    }
                    if ghost_icon_button(
                        ui,
                        Icon::StepBack,
                        false,
                        true,
                        t(I18nKey::StepBack),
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
                        t(I18nKey::PlayPauseSpace),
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
                        t(I18nKey::StepForward),
                    )
                    .clicked()
                    {
                        self.emit(UiCommand::Seek(snap.sequence.playhead + frame_step));
                    }
                    if ghost_icon_button(ui, Icon::JumpEnd, false, true, t(I18nKey::JumpEnd)).clicked() {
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
                let is_zh_tl = i18n::active_locale() == Locale::ZhCn;
                ui.horizontal(|ui| {
                    panel_section_header(ui, t(I18nKey::Timeline));
                    ui.add_space(6.0);
                    ui.menu_button(if is_zh_tl { "+ 轨道" } else { "+ Track" }, |ui| {
                        if ui.button(if is_zh_tl { "+ 视频轨" } else { "+ Video Track" }).clicked() {
                            self.emit(UiCommand::TrackInsertAt {
                                index: 0,
                                name: "V+".into(),
                                kind: TrackKind::Video,
                            });
                            ui.close_menu();
                        }
                        if ui.button(if is_zh_tl { "+ 音频轨" } else { "+ Audio Track" }).clicked() {
                            self.emit(UiCommand::TrackInsertAt {
                                index: snap.sequence.tracks.len(),
                                name: "A+".into(),
                                kind: TrackKind::Audio,
                            });
                            ui.close_menu();
                        }
                        if ui.button(t(I18nKey::AddAdjustmentTrack)).clicked() {
                            self.emit(UiCommand::TrackInsertAt {
                                index: 0,
                                name: "Adj".into(),
                                kind: TrackKind::Adjustment,
                            });
                            ui.close_menu();
                        }
                        if ui.button(t(I18nKey::AddSubtitleTrack)).clicked() {
                            self.emit(UiCommand::TrackInsertAt {
                                index: snap.sequence.tracks.len(),
                                name: "Sub".into(),
                                kind: TrackKind::Subtitle,
                            });
                            ui.close_menu();
                        }
                    });
                    ui.add_space(8.0);
                    let frame_ticks = snap.sequence.fps.frame_duration_ticks().max(1);
                    let current_frame = (snap.sequence.playhead / frame_ticks).max(0);
                    let frame_str = if is_zh_tl {
                        format!("{} · 第 {} 帧", format_timecode(snap.sequence.playhead, snap.sequence.fps), current_frame)
                    } else {
                        format!("{} · F {}", format_timecode(snap.sequence.playhead, snap.sequence.fps), current_frame)
                    };
                    ui.label(
                        RichText::new(frame_str)
                            .monospace()
                            .size(crate::layout::CAPTION_FONT)
                            .color(FluentPalette::TEXT_SECONDARY),
                    );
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
                            ui.label(RichText::new(t(I18nKey::Edge)).size(11.0).color(FluentPalette::TEXT_SECONDARY));
                            ui.selectable_value(&mut self.ripple_edge, TrimEdge::In, "In");
                            ui.selectable_value(&mut self.ripple_edge, TrimEdge::Out, "Out");
                            ui.checkbox(&mut self.ripple_all_unlocked_tracks, t(I18nKey::AllTracks));
                            ui.separator();
                        }
                        let frame_ticks = snap.sequence.fps.frame_duration_ticks();
                        if let Some((track_id, clip)) =
                            self.selected_clip.and_then(|id| snap.sequence.find_clip(id))
                        {
                            if let Some(track) = snap.sequence.track(track_id) {
                                if !track.locked {
                                    ui.label(RichText::new(t(I18nKey::TrimNudge)).size(11.0).color(FluentPalette::TEXT_SECONDARY));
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
                                RichText::new(t(I18nKey::SelectClipNudge))
                                    .size(11.0)
                                    .color(FluentPalette::TEXT_MUTED),
                            );
                        }
                    });
                }

                ui.add_space(4.0);

                let header_w = 152.0;
                let ruler_h = 26.0;
                // Mouse-wheel zoom over the timeline area (Shift+Wheel still scrolls horizontally)
                let timeline_area_rect = ui.available_rect_before_wrap();
                let pointer_in_timeline = ui
                    .ctx()
                    .input(|i| i.pointer.hover_pos().is_some_and(|p| timeline_area_rect.contains(p)));
                if pointer_in_timeline && !ui.ctx().wants_keyboard_input() {
                    let wheel_y = ui.ctx().input_mut(|i| {
                        let dy = if !i.modifiers.shift {
                            if i.smooth_scroll_delta.y.abs() > 0.01 {
                                i.smooth_scroll_delta.y
                            } else {
                                i.raw_scroll_delta.y
                            }
                        } else {
                            0.0
                        };
                        if dy.abs() > 0.01 {
                            i.smooth_scroll_delta.y = 0.0;
                            i.raw_scroll_delta.y = 0.0;
                        }
                        dy
                    });
                    if wheel_y.abs() > 0.01 {
                        let zoom_factor = 1.12_f32.powf((wheel_y / 40.0).clamp(-3.0, 3.0));
                        self.pixels_per_second = (self.pixels_per_second * zoom_factor).clamp(12.0, 260.0);
                    }
                }
                let total_secs = (seconds_from_ticks(snap.sequence.duration_ticks()) as f32 + 6.0).max(16.0);
                let content_w = (total_secs * self.pixels_per_second).max(ui.available_width() - header_w);

                egui::ScrollArea::both().show(ui, |ui| {
                    let tracks_total_h: f32 = snap
                        .sequence
                        .tracks
                        .iter()
                        .map(|t| t.height_px.clamp(32.0, 140.0))
                        .sum();
                    let total_h = ruler_h + tracks_total_h + 12.0;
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
                    let visible_secs = ((content_w / self.pixels_per_second.max(8.0)).ceil() as i32)
                        .max(total_secs.ceil() as i32);
                    let tick_step: usize = if self.pixels_per_second >= 44.0 {
                        1
                    } else if self.pixels_per_second >= 22.0 {
                        2
                    } else if self.pixels_per_second >= 10.0 {
                        5
                    } else {
                        10
                    };
                    for s in (0..=visible_secs).step_by(tick_step) {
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
                    let mut y_cursor = full_rect.top() + ruler_h;
                    let track_count = snap.sequence.tracks.len();
                    for (t_idx, track) in snap.sequence.tracks.iter().enumerate() {
                        let track_h = track.height_px.clamp(32.0, 140.0);
                        let y_top = y_cursor;
                        y_cursor += track_h;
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
                                        TrackKind::Adjustment => FluentPalette::CLIP_AI_PENDING_ACCENT,
                                        TrackKind::Audio => FluentPalette::CLIP_AUDIO_ACCENT,
                                        TrackKind::Midi => FluentPalette::CLIP_MIDI_ACCENT,
                                        TrackKind::Subtitle => Color32::from_rgb(164, 164, 172),
                                    }),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                if ghost_icon_button(
                                    ui,
                                    if track.locked { Icon::Lock } else { Icon::Unlock },
                                    track.locked,
                                    true,
                                    t(I18nKey::LockTrack),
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
                                    t(I18nKey::MuteTrack),
                                )
                                .clicked()
                                {
                                    self.emit(UiCommand::ToggleTrackMute(track.id));
                                }
                            });
                        });
                        // Track header context menu & bottom-edge drag height resize
                        let hdr_resp = ui.interact(header_rect, ui.id().with(("track_hdr_ctx", track.id)), Sense::click());
                        let is_zh_ctx = i18n::active_locale() == Locale::ZhCn;
                        hdr_resp.context_menu(|ui| {
                            if ui.button(if is_zh_ctx { "上方插入视频轨" } else { "Insert Video Above" }).clicked() {
                                self.emit(UiCommand::TrackInsertAt { index: t_idx, name: "V+".into(), kind: TrackKind::Video });
                                ui.close_menu();
                            }
                            if ui.button(if is_zh_ctx { "下方插入音频轨" } else { "Insert Audio Below" }).clicked() {
                                self.emit(UiCommand::TrackInsertAt { index: t_idx + 1, name: "A+".into(), kind: TrackKind::Audio });
                                ui.close_menu();
                            }
                            if t_idx > 0 && ui.button(if is_zh_ctx { "上移轨道" } else { "Move Up" }).clicked() {
                                self.emit(UiCommand::TrackReorder { from_index: t_idx, to_index: t_idx - 1 });
                                ui.close_menu();
                            }
                            if t_idx + 1 < track_count && ui.button(if is_zh_ctx { "下移轨道" } else { "Move Down" }).clicked() {
                                self.emit(UiCommand::TrackReorder { from_index: t_idx, to_index: t_idx + 1 });
                                ui.close_menu();
                            }
                            if ui.button(if is_zh_ctx { "切换显隐" } else { "Toggle Visible" }).clicked() {
                                self.emit(UiCommand::TrackSetState {
                                    track_id: track.id,
                                    visible: Some(!track.visible),
                                    muted: None,
                                    solo: None,
                                    locked: None,
                                    sync_locked: None,
                                    patch_target: None,
                                    height_px: None,
                                });
                                ui.close_menu();
                            }
                            if ui.button(t(I18nKey::TrackRename)).clicked() {
                                self.emit(UiCommand::TrackRename {
                                    track_id: track.id,
                                    new_name: format!("{} *", track.name),
                                });
                                ui.close_menu();
                            }
                            if ui.button(if is_zh_ctx { "删除轨道" } else { "Delete Track" }).clicked() {
                                self.emit(UiCommand::TrackDelete { track_id: track.id, force: true });
                                ui.close_menu();
                            }
                        });
                        let resize_rect = Rect::from_min_max(
                            Pos2::new(header_rect.left(), header_rect.bottom() - 4.0),
                            Pos2::new(header_rect.right(), header_rect.bottom() + 2.0),
                        );
                        let resize_resp = ui.interact(resize_rect, ui.id().with(("track_resize", track.id)), Sense::drag());
                        if resize_resp.dragged() {
                            let new_h = (track_h + resize_resp.drag_delta().y).clamp(32.0, 140.0);
                            self.emit(UiCommand::TrackSetState {
                                track_id: track.id,
                                visible: None,
                                muted: None,
                                solo: None,
                                locked: None,
                                sync_locked: None,
                                patch_target: None,
                                height_px: Some(new_h),
                            });
                        }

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
                                _ if track.kind == TrackKind::Adjustment => (
                                    Color32::from_rgb(40, 40, 45),
                                    FluentPalette::CLIP_AI_PENDING_ACCENT,
                                ),
                                _ if track.kind == TrackKind::Subtitle => (
                                    Color32::from_rgb(40, 40, 45),
                                    Color32::from_rgb(164, 164, 172),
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

                            // Audio waveform bars inside expanded Audio clips
                            if track.kind == TrackKind::Audio
                                && track_h >= 48.0
                                && !snap.audio_waveform_peaks.is_empty()
                                && clip_w >= 28.0
                            {
                                let bar_count = ((clip_w / 4.0) as usize).clamp(4, 48);
                                let wave_top = clip_rect.top() + 24.0;
                                let wave_h = (clip_rect.bottom() - wave_top - 4.0).max(6.0);
                                let step_x = (clip_w - 8.0) / bar_count as f32;
                                let col = Color32::from_rgba_unmultiplied(48, 209, 88, 115);
                                for i in 0..bar_count {
                                    let peak_idx = (i * snap.audio_waveform_peaks.len()) / bar_count;
                                    let amp = snap.audio_waveform_peaks[peak_idx].clamp(0.08, 1.0);
                                    let bh = wave_h * amp;
                                    let bx = clip_rect.left() + 4.0 + (i as f32) * step_x;
                                    painter.rect_filled(
                                        Rect::from_min_size(
                                            Pos2::new(bx, clip_rect.bottom() - 4.0 - bh),
                                            Vec2::new((step_x - 1.0).max(1.5), bh),
                                        ),
                                        CornerRadius::ZERO,
                                        col,
                                    );
                                }
                            }

                            // Compact clip status badges (FX / Speed / Reverse / Transition)
                            if clip_w >= 64.0 {
                                let mut badges: Vec<String> = Vec::new();
                                if clip.effects.iter().any(|e| e.enabled) {
                                    badges.push("FX".into());
                                }
                                if (clip.speed.rate - 1.0).abs() > 0.05 {
                                    badges.push(format!("{:.1}x", clip.speed.rate));
                                }
                                if clip.speed.reversed {
                                    badges.push("REV".into());
                                }
                                if clip.transition_in.is_some() || clip.transition_out.is_some() {
                                    badges.push("T".into());
                                }
                                if !badges.is_empty() {
                                    painter.text(
                                        clip_rect.right_top() + Vec2::new(-6.0, 8.0),
                                        egui::Align2::RIGHT_TOP,
                                        badges.join("·"),
                                        FontId::monospace(9.5),
                                        accent,
                                    );
                                }
                            }

                            // Accept FX drag-and-drop onto this clip
                            if ui.input(|i| i.pointer.any_released()) {
                                if let Some(ptr) = ui.input(|i| i.pointer.interact_pos()) {
                                    if clip_rect.contains(ptr) {
                                        if let Some(fx_id) = egui::DragAndDrop::payload::<String>(ui.ctx()) {
                                            self.emit(UiCommand::ClipAddEffect {
                                                clip_id: clip.id,
                                                fx_id: (*fx_id).clone(),
                                            });
                                            egui::DragAndDrop::clear_payload(ui.ctx());
                                        }
                                    }
                                }
                            }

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
                                if ui.button(t(I18nKey::SplitPlayhead)).clicked() {
                                    self.emit(UiCommand::SplitClip {
                                        clip_id: clip.id,
                                        split_pts: snap.sequence.playhead,
                                    });
                                    ui.close_menu();
                                }
                                if has_ai_meta && ui.button(t(I18nKey::RegenAi)).clicked() {
                                    self.emit(UiCommand::RegenerateAiClip {
                                        clip_id: clip.id,
                                        use_mock: self.use_mock_transport,
                                    });
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button(t(I18nKey::DeleteClip)).clicked() {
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
                .selected_text(if current.is_empty() { t(I18nKey::SelectEllipsis) } else { &current })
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
                        .desired_width(ui.available_width())
                        .hint_text(t(I18nKey::CustomModelId)),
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
            let mut edit = egui::TextEdit::singleline(&mut text)
                .desired_width(ui.available_width());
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
            let mut edit = egui::TextEdit::multiline(&mut text)
                .desired_rows(3)
                .desired_width(ui.available_width());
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
            ui.add(egui::TextEdit::singleline(&mut raw).hint_text(t(I18nKey::RandomEmpty)));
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
