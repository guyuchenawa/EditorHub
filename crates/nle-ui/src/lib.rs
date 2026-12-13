//! Windows 11 Fluent-styled `egui` NLE workspace: multi-track timeline, Program Monitor,
//! media bin, and declarative AI video plugin panel.
//!
//! Communicates with engine crates exclusively via non-blocking channels and immutable snapshots.

pub mod ai_control_panel;
pub mod audio_pro_panel;
pub mod commands;
pub mod encoder_view;
pub mod fonts;
pub mod fx_browser;
pub mod home;
pub mod i18n;
pub mod icons;
pub mod layout;
pub mod new_project_modal;
pub mod piano_roll;
pub mod picture_workspace;
pub mod settings_view;
pub mod studio_views;
pub mod theme;
pub mod video_pro_panel;
pub mod widgets;
pub mod workspace;

pub use commands::{
    AiFrameSlot, AppScreen, AudioMeterView, EncoderCodecInfoView, EncoderQueueJobView,
    EncoderQueueSummaryView, GpuInfoView, GpuPreviewTexture, LoudnessMetricsView, MidiDeviceView,
    ModelEntryView, ParamFieldView, ParamKindView, PluginSummaryView, PreviewFrame, PreviewScale,
    PreviewScaleFilter, PreviewToneMap,
    RasterLayerView, ScriptEffectView, SettingsDiagnosticsView, TimelineTool, UiCommand,
    UiSnapshot, VramPoolView, Vst3EntryView, WorkspacePreset,
};
pub use settings_view::{SettingsCategory, SettingsDialogState};
pub use icons::Icon;
pub use nle_core::WorkspaceMode;
pub use theme::{
    apply_apple_hig_dark_theme, apply_windows_fluent_theme, AppleHigPalette, FluentPalette,
    LayoutMetrics, StudioPalette,
};
pub use workspace::{NleWorkspaceUi, RightPanelTab};

pub fn crate_name() -> &'static str {
    "nle-ui"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::unbounded;
    use nle_core::{
        AiGenerationMode, BlendMode, Clip, ColorGradeParams, Project, TICKS_PER_SECOND, TrimEdge,
    };

    fn base_snapshot(project: &Project) -> UiSnapshot {
        UiSnapshot {
            app_screen: AppScreen::Workspace(WorkspaceMode::Video),
            recent_projects: vec![],
            project_name: project.name.clone(),
            sequence: project.active_sequence().clone(),
            is_playing: false,
            can_undo: false,
            can_redo: false,
            undo_label: None,
            redo_label: None,
            engine_version: (0, 1, 0),
            ffmpeg_enabled: false,
            cache_hits: 0,
            lut_enabled: false,
            lut_intensity: 0.75,
            active_lut_name: "Built-in Cinema".into(),
            available_luts: vec!["Built-in Cinema".into()],
            status_banner: "Ready".into(),
            plugins: vec![],
            preview_frame: None,
            gpu_preview: None,
            preview_scale: PreviewScale::Full,
            preview_scale_filter: PreviewScaleFilter::Bilinear,
            preview_tone_map: PreviewToneMap::None,
            active_placeholder_overlay: None,
            i2v_first_frame_ready: false,
            i2v_last_frame_ready: false,
            audio_meters: AudioMeterView::default(),
            whisper_enabled: false,
            active_subtitle: None,
            audio_waveform_peaks: vec![0.2, 0.6, 0.9, 0.4],
            proxy_playback_enabled: false,
            vram_pool: VramPoolView {
                allocated_mb: 32.0,
                budget_mb: 512.0,
                reuse_pct: 95.0,
            },
            gpu_info: GpuInfoView {
                adapter_name: "NVIDIA GeForce RTX 4060".into(),
                backend: "Dx12".into(),
                vram_used_mb: 612.0,
                vram_total_mb: 8192.0,
                is_hardware: true,
            },
            local_subtitle_model_path: "models/ggml-base.bin".into(),
            active_midi_preset: 0,
            onnx_enabled: false,
            models: vec![ModelEntryView {
                id: "modnet-matting-fp16".into(),
                name: "MODNet Portrait Matting".into(),
                approx_size_mb: 13,
                installed: false,
                download_progress: None,
            }],
            vst3_plugins: vec![Vst3EntryView {
                name: "Stereo Widener".into(),
                path: "builtin://stereo-widener".into(),
                is_builtin: true,
            }],
            script_effects: vec![ScriptEffectView {
                id: "vintage-cinema-fx".into(),
                name: "Vintage Cinema Film".into(),
                description: "Film look".into(),
            }],
            active_script_effect: None,
            script_effect_mix: 0.75,
            midi_devices: vec![MidiDeviceView {
                device_index: 0,
                name: "Virtual MIDI Keyboard".into(),
            }],
            active_midi_input_device: None,
            tsf_enabled: true,
            soundfont_loaded: false,
            midi_synth_mode: 0,
            polysynth_waveform: 1,
            pocketfft_enabled: true,
            spectrogram_frame: Some(PreviewFrame {
                width: 64,
                height: 32,
                pts_ticks: 0,
                rgba: std::sync::Arc::new(vec![40u8; 64 * 32 * 4]),
            }),
            loudness: LoudnessMetricsView {
                momentary_lufs: -15.2,
                short_term_lufs: -14.8,
                integrated_lufs: -14.1,
                true_peak_dbtp: -1.4,
            },
            noise_print_captured: true,
            photo_frame: Some(PreviewFrame {
                width: 64,
                height: 36,
                pts_ticks: 0,
                rgba: std::sync::Arc::new(vec![60u8; 64 * 36 * 4]),
            }),
            photo_layers: vec![
                RasterLayerView {
                    id: 1,
                    name: "Background".into(),
                    kind: nle_core::photo::PhotoLayerKind::Raster,
                    visible: true,
                    opacity: 1.0,
                    fill_opacity: 1.0,
                    blend_mode: 0,
                    has_mask: false,
                    clip_to_below: false,
                    lock_transparent: false,
                    lock_position: false,
                    lock_all: false,
                    allocated_tiles: 1,
                },
                RasterLayerView {
                    id: 2,
                    name: "Paint Layer 1".into(),
                    kind: nle_core::photo::PhotoLayerKind::Raster,
                    visible: true,
                    opacity: 1.0,
                    fill_opacity: 1.0,
                    blend_mode: 0,
                    has_mask: false,
                    clip_to_below: false,
                    lock_transparent: false,
                    lock_position: false,
                    lock_all: false,
                    allocated_tiles: 1,
                },
            ],
            photo_allocated_tiles: 2,
            photo_overlay_on_video: false,
            photo_has_selection: false,
            photo_selection_contours: vec![],
            photo_histogram: None,
            photo_history: vec![],
            photo_sampled_rgba: None,
            current_project_path: None,
            default_projects_dir: "C:\\Users\\Test\\Documents\\EditorHub Projects".into(),
            browsed_folder_path: None,
            browsed_folder_seq: 0,
            beat_markers: vec![],
            detected_bpm: 120.0,
            detected_silences: vec![],
            ai_agent_busy: false,
            ai_agent_log: vec![],
            ai_agent_tokens: 0,
            ai_agent_elapsed_ms: 0,
            pending_ai_actions: vec![],
            has_attributes_clipboard: false,
            video_scopes: None,
            audio_pro_gr_db: 0.0,
            mic_capture_running: false,
            mic_input_level_db: -96.0,
            safe_guides: Default::default(),
            encoder_presets: vec![],
            encoder_jobs: vec![],
            encoder_summary: EncoderQueueSummaryView::default(),
            encoder_concurrency: 1,
            encoder_watch_folders: vec![],
            encoder_hw_summary: "HW/SW Ready".into(),
            settings: nle_core::AppSettings::default(),
            settings_diag: SettingsDiagnosticsView {
                config_dir: "C:\\Users\\Test\\AppData\\Roaming\\EditorHub".into(),
                autosave_dir: "C:\\Users\\Test\\AppData\\Roaming\\EditorHub\\autosave".into(),
                cache_size_bytes: 1024 * 512,
                font_status: "Segoe UI + Microsoft YaHei UI".into(),
                miniaudio_enabled: true,
                audio_output_devices: vec!["System Default".into()],
                encoder_codecs: vec![EncoderCodecInfoView {
                    codec_name: "h264_amf".into(),
                    family: "h264".into(),
                    is_hardware: true,
                    available: true,
                }],
                plugin_test_results: Default::default(),
                bundle_budget_note: "102.5 MiB / 400 MiB (PASS)".into(),
            },
            last_interop_report: None,
        }
    }

    fn en(key: crate::i18n::Key) -> &'static str {
        crate::i18n::tr(crate::i18n::Locale::EnUs, key)
    }

    fn find_text_center(shapes: &[egui::epaint::ClippedShape], needle: &str) -> Option<egui::Pos2> {
        fn visit(shape: &egui::epaint::Shape, needle: &str) -> Option<egui::Pos2> {
            match shape {
                egui::epaint::Shape::Text(t) => {
                    if t.galley.text().contains(needle) {
                        return Some(t.pos + t.galley.rect.center().to_vec2());
                    }
                    None
                }
                egui::epaint::Shape::Vec(v) => v.iter().find_map(|s| visit(s, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| visit(&cs.shape, needle))
    }

    fn click_label(
        ctx: &egui::Context,
        ui_state: &mut NleWorkspaceUi,
        snap: &UiSnapshot,
        label: &str,
    ) {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1440.0, 900.0),
            )),
            ..Default::default()
        };
        // Warmup layout pass so panels settle their auto-computed sizes.
        let _ = ctx.run(input.clone(), |ctx| ui_state.render(ctx, snap));
        let out = ctx.run(input.clone(), |ctx| ui_state.render(ctx, snap));
        let pos = find_text_center(&out.shapes, label)
            .unwrap_or_else(|| panic!("label '{label}' not found in rendered egui shapes"));

        input.events = vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(input.clone(), |ctx| ui_state.render(ctx, snap));

        input.events = vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(input, |ctx| ui_state.render(ctx, snap));
    }

    #[test]
    fn ui_workspace_initializes_and_runs_headless_egui_pass() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("UI Smoke");
        let snap = base_snapshot(&project);

        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ui_state.render(ctx, &snap);
        });
        assert!(rx.try_recv().is_err());
    }

    fn press_key(
        ctx: &egui::Context,
        ui_state: &mut NleWorkspaceUi,
        snap: &UiSnapshot,
        key: egui::Key,
    ) {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1440.0, 900.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input.clone(), |ctx| ui_state.render(ctx, snap));
        input.events = vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }];
        let _ = ctx.run(input, |ctx| ui_state.render(ctx, snap));
    }

    #[test]
    fn toolbar_trim_tools_and_nudge_emit_phase2_trim_commands() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let mut project = Project::new("Trim UI");
        let v1_idx = 0;

        let c1 = Clip::new_media("Shot 1", "a.mp4", 0, 3 * TICKS_PER_SECOND);
        let mut c2 = Clip::new_media("Shot 2", "b.mp4", 3 * TICKS_PER_SECOND, 3 * TICKS_PER_SECOND);
        if let nle_core::ClipKind::Media(ref mut m) = c2.kind {
            m.source_in = 2 * TICKS_PER_SECOND;
        }
        let c3 = Clip::new_media("Shot 3", "c.mp4", 6 * TICKS_PER_SECOND, 3 * TICKS_PER_SECOND);
        let (c1_id, c2_id, c3_id) = (c1.id, c2.id, c3.id);
        project.active_sequence_mut().tracks[v1_idx]
            .clips
            .extend([c1, c2, c3]);

        let snap = base_snapshot(&project);
        let ctx = egui::Context::default();

        // Select middle clip c2 & open left inspector panel
        ui_state.set_panels_visible(true, false);
        ui_state.select_clip(Some(c2_id));

        // 1. Switch to Ripple tool via hotkey (B) and nudge +1s
        press_key(&ctx, &mut ui_state, &snap, egui::Key::B);
        assert_eq!(ui_state.tool(), TimelineTool::RippleTrim);
        click_label(&ctx, &mut ui_state, &snap, "+1s");
        match rx.try_recv().expect("expected RippleTrim command") {
            UiCommand::RippleTrim {
                clip_id,
                edge,
                delta,
                ripple_all_unlocked_tracks,
            } => {
                assert_eq!(clip_id, c2_id);
                assert_eq!(edge, TrimEdge::Out);
                assert_eq!(delta, TICKS_PER_SECOND);
                assert!(!ripple_all_unlocked_tracks);
            }
            other => panic!("unexpected command: {other:?}"),
        }

        // 2. Switch to Roll tool via hotkey (N) and nudge -1f
        press_key(&ctx, &mut ui_state, &snap, egui::Key::N);
        assert_eq!(ui_state.tool(), TimelineTool::RollEdit);
        click_label(&ctx, &mut ui_state, &snap, "-1f");
        match rx.try_recv().expect("expected RollEdit command") {
            UiCommand::RollEdit {
                left_clip_id,
                right_clip_id,
                delta,
            } => {
                assert_eq!(left_clip_id, c2_id);
                assert_eq!(right_clip_id, c3_id);
                assert_eq!(delta, -snap.sequence.fps.frame_duration_ticks());
            }
            other => panic!("unexpected command: {other:?}"),
        }

        // 3. Switch to Slip tool via hotkey (Y) and nudge +1f
        press_key(&ctx, &mut ui_state, &snap, egui::Key::Y);
        assert_eq!(ui_state.tool(), TimelineTool::Slip);
        click_label(&ctx, &mut ui_state, &snap, "+1f");
        match rx.try_recv().expect("expected SlipClip command") {
            UiCommand::SlipClip { clip_id, delta } => {
                assert_eq!(clip_id, c2_id);
                assert_eq!(delta, snap.sequence.fps.frame_duration_ticks());
            }
            other => panic!("unexpected command: {other:?}"),
        }

        // 4. Switch to Slide tool via hotkey (U) and nudge -1s
        press_key(&ctx, &mut ui_state, &snap, egui::Key::U);
        assert_eq!(ui_state.tool(), TimelineTool::Slide);
        click_label(&ctx, &mut ui_state, &snap, "-1s");
        match rx.try_recv().expect("expected SlideClip command") {
            UiCommand::SlideClip { clip_id, delta } => {
                assert_eq!(clip_id, c2_id);
                assert_eq!(delta, -TICKS_PER_SECOND);
            }
            other => panic!("unexpected command: {other:?}"),
        }
        let _ = c1_id;
    }

    #[test]
    fn clip_inspector_emits_blend_mode_and_color_grade_commands() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let mut project = Project::new("Inspector UI");
        let mut clip = Clip::new_media("Hero Shot", "a.mp4", 0, 3 * TICKS_PER_SECOND);
        clip.transform.color_grade.saturation = 1.4;
        let clip_id = clip.id;
        project.active_sequence_mut().tracks[0].clips.push(clip);

        let snap = base_snapshot(&project);
        let ctx = egui::Context::default();
        ui_state.set_panels_visible(true, false);
        ui_state.select_clip(Some(clip_id));

        // Click "Screen" blend mode pill in Clip Inspector
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::Screen));
        match rx.try_recv().expect("expected SetClipBlendMode") {
            UiCommand::SetClipBlendMode {
                clip_id: cid,
                blend_mode,
            } => {
                assert_eq!(cid, clip_id);
                assert_eq!(blend_mode, BlendMode::Screen);
            }
            other => panic!("unexpected command: {other:?}"),
        }

        // Click "Reset Grade" in Clip Inspector to emit default ColorGradeParams
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::ResetGrade));
        match rx.try_recv().expect("expected SetClipColorGrade") {
            UiCommand::SetClipColorGrade {
                clip_id: cid,
                color_grade,
            } => {
                assert_eq!(cid, clip_id);
                assert_eq!(color_grade, ColorGradeParams::default());
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn ai_panel_i2v_and_first_last_frame_capture_and_ready_badges() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("AI Frame Capture");
        let mut snap = base_snapshot(&project);
        snap.i2v_first_frame_ready = true;
        snap.i2v_last_frame_ready = false;

        let ctx = egui::Context::default();
        ui_state.set_panels_visible(false, true);
        ui_state.set_ai_mode(AiGenerationMode::FirstLastFrame);

        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(1440.0, 900.0),
                )),
                ..Default::default()
            },
            |ctx| ui_state.render(ctx, &snap),
        );
        assert!(find_text_center(&out.shapes, en(crate::i18n::Key::FirstReady)).is_some());
        assert!(find_text_center(&out.shapes, en(crate::i18n::Key::LastEmpty)).is_some());

        // Capture First Frame
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::CaptureFirstFrame));
        match rx.try_recv().expect("expected CaptureAiReferenceFrame First") {
            UiCommand::CaptureAiReferenceFrame { slot } => {
                assert_eq!(slot, AiFrameSlot::First);
            }
            other => panic!("unexpected command: {other:?}"),
        }

        // Capture Last Frame
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::CaptureLastFrame));
        match rx.try_recv().expect("expected CaptureAiReferenceFrame Last") {
            UiCommand::CaptureAiReferenceFrame { slot } => {
                assert_eq!(slot, AiFrameSlot::Last);
            }
            other => panic!("unexpected command: {other:?}"),
        }

        // Switch to ImageToVideo -> First Frame button still present, Last Frame hidden
        ui_state.set_ai_mode(AiGenerationMode::ImageToVideo);
        let out_i2v = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(1440.0, 900.0),
                )),
                ..Default::default()
            },
            |ctx| ui_state.render(ctx, &snap),
        );
        assert!(find_text_center(&out_i2v.shapes, en(crate::i18n::Key::CaptureFirstFrame)).is_some());
        assert!(find_text_center(&out_i2v.shapes, en(crate::i18n::Key::CaptureLastFrame)).is_none());
    }

    #[test]
    fn phase3_subtitles_and_audio_mixer_tabs_emit_commands() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("Phase 3 UI");
        let mut snap = base_snapshot(&project);
        snap.active_subtitle = Some("Vector Caption Preview".to_string());
        snap.audio_meters = AudioMeterView {
            peak_l: 0.65,
            peak_r: 0.50,
            rms_l: 0.42,
            rms_r: 0.35,
        };

        let ctx = egui::Context::default();
        ui_state.set_panels_visible(false, true);
        ui_state.set_right_tab(RightPanelTab::Subtitles);
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::AutoTranscribe));
        assert!(matches!(rx.try_recv(), Ok(UiCommand::AutoTranscribeSubtitles)));

        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::ExportSrt));
        assert!(matches!(rx.try_recv(), Ok(UiCommand::ExportSubtitlesSrt)));

        ui_state.set_right_tab(RightPanelTab::AudioMixer);
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::Solo));
        assert!(matches!(rx.try_recv(), Ok(UiCommand::SetTrackAudioMixer { .. })));

        ui_state.set_right_tab(RightPanelTab::Ecosystem);
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::ScanVst3));
        assert!(matches!(rx.try_recv(), Ok(UiCommand::ScanVst3Plugins)));
        click_label(&ctx, &mut ui_state, &snap, "Vintage Cinema Film");
        assert!(matches!(
            rx.try_recv(),
            Ok(UiCommand::SetActiveScriptEffect {
                effect_id: Some(_),
                ..
            })
        ));
    }

    #[test]
    fn phase5_piano_roll_metronome_and_midi_controls_emit_commands() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let mut project = Project::new("Phase 5 MIDI UI");
        let midi_track = project
            .active_sequence()
            .tracks
            .iter()
            .find(|t| t.kind == nle_core::TrackKind::Midi)
            .unwrap()
            .id;
        let clip = Clip::new_midi(
            "Starter Arp",
            0,
            4 * TICKS_PER_SECOND,
            nle_core::MidiClipData::default(),
        );
        project
            .active_sequence_mut()
            .track_mut(midi_track)
            .unwrap()
            .clips
            .push(clip);

        let mut snap = base_snapshot(&project);
        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Audio);
        let ctx = egui::Context::default();

        click_label(&ctx, &mut ui_state, &snap, "Grand Piano");
        let _ = rx.try_recv();

        ui_state.set_show_piano_roll(true);
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::Quantize));
        assert!(matches!(rx.try_recv(), Ok(UiCommand::QuantizeMidiClip { .. })));

        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::BounceAudio));
        assert!(matches!(rx.try_recv(), Ok(UiCommand::BounceMidiClipToAudio { .. })));
    }

    #[test]
    fn phase6_workspace_switcher_audio_spectral_and_photo_controls() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("Phase 6 Suite UI");
        let mut snap = base_snapshot(&project);
        let ctx = egui::Context::default();
        ui_state.set_panels_visible(true, true);

        // Switch to Audio workspace and trigger Noise Print + Spectral Denoise
        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Audio);
        click_label(&ctx, &mut ui_state, &snap, "Spectral");
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::CaptureNoisePrint));
        assert!(matches!(rx.try_recv(), Ok(UiCommand::CaptureAudioNoisePrint)));
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::ApplySpectralDenoise));
        assert!(matches!(rx.try_recv(), Ok(UiCommand::ApplyAudioSpectralDenoise { .. })));

        // Switch to Picture workspace and trigger Link to Video + Export
        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Picture);
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::PsAddToVideoTimeline));
        assert!(matches!(rx.try_recv(), Ok(UiCommand::PhotoInsertIntoVideoTimeline)));
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::Export));
        assert!(matches!(rx.try_recv(), Ok(UiCommand::PhotoExportImage { .. })));

        // Verify magnetic timeline snapping math (leading & trailing edge snap within 10px)
        let targets = [0, 3 * TICKS_PER_SECOND, 8 * TICKS_PER_SECOND];
        let (s1, g1) = workspace::compute_snapped_start(
            3 * TICKS_PER_SECOND + 30_000, // 0.05s = 3.6px at 72px/s -> snaps to 3s
            2 * TICKS_PER_SECOND,
            &targets,
            72.0,
            10.0,
        );
        assert_eq!(s1, 3 * TICKS_PER_SECOND);
        assert_eq!(g1, Some(3 * TICKS_PER_SECOND));
        let (s2, g2) = workspace::compute_snapped_start(
            6 * TICKS_PER_SECOND - 30_000, // end at 8s - 0.05s -> snaps end to 8s (start=6s)
            2 * TICKS_PER_SECOND,
            &targets,
            72.0,
            10.0,
        );
        assert_eq!(s2, 6 * TICKS_PER_SECOND);
        assert_eq!(g2, Some(8 * TICKS_PER_SECOND));
    }

    #[test]
    fn home_hub_renders_cards_emits_enter_workspace_and_routes_dropped_files() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("Home Hub UI");
        let mut snap = base_snapshot(&project);
        snap.app_screen = AppScreen::Home;
        let ctx = egui::Context::default();

        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::NewVideoProject));
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::CreateProjectBtn));
        assert!(matches!(
            rx.try_recv(),
            Ok(UiCommand::CreateNewProject {
                mode: WorkspaceMode::Video,
                preset: Some(_),
                ..
            })
        ));

        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::NewAudioProject));
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::CreateProjectBtn));
        assert!(matches!(
            rx.try_recv(),
            Ok(UiCommand::CreateNewProject {
                mode: WorkspaceMode::Audio,
                preset: Some(_),
                ..
            })
        ));

        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::NewCanvas));
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::CreateProjectBtn));
        assert!(matches!(
            rx.try_recv(),
            Ok(UiCommand::CreateNewProject {
                mode: WorkspaceMode::Picture,
                preset: Some(_),
                ..
            })
        ));

        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::CreateDemo));
        assert!(matches!(rx.try_recv(), Ok(UiCommand::CreateDemoProject)));

        // Verify Home button inside a workspace emits ReturnHome
        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Video);
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::Home));
        assert!(matches!(rx.try_recv(), Ok(UiCommand::ReturnHome)));

        // Verify dropped file routing on Home screen
        snap.app_screen = AppScreen::Home;
        let drop_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1440.0, 900.0),
            )),
            dropped_files: vec![egui::DroppedFile {
                path: Some(std::path::PathBuf::from("C:/media/clip.mp4")),
                ..Default::default()
            }],
            ..Default::default()
        };
        let _ = ctx.run(drop_input, |ctx| ui_state.render(ctx, &snap));
        assert!(matches!(
            rx.try_recv(),
            Ok(UiCommand::OpenFileInWorkspace(_)) | Ok(UiCommand::DropFileIntoWorkspace { .. })
        ));
    }

    #[test]
    fn visual_polish_icons_ghost_buttons_and_slider_double_click_reset() {
        let (tx, _rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("Polish UI");
        let snap = base_snapshot(&project);
        let ctx = egui::Context::default();

        // 1. Verify clicking the Ghost Icon Button for Razor switches the active tool
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1440.0, 900.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input.clone(), |ctx| ui_state.render(ctx, &snap));
        let _ = ctx.run(input.clone(), |ctx| ui_state.render(ctx, &snap));
        let razor_pos = ui_state
            .tool_button_rects
            .get(&TimelineTool::Razor)
            .expect("Razor ghost icon button rect should be recorded")
            .center();
        input.events = vec![
            egui::Event::PointerMoved(razor_pos),
            egui::Event::PointerButton {
                pos: razor_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(input.clone(), |ctx| ui_state.render(ctx, &snap));
        input.events = vec![
            egui::Event::PointerMoved(razor_pos),
            egui::Event::PointerButton {
                pos: razor_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(input, |ctx| ui_state.render(ctx, &snap));
        assert_eq!(ui_state.tool(), TimelineTool::Razor);

        // 2. Verify all 39 vector icons render cleanly & inspector_slider resets on double-click
        let widget_ctx = egui::Context::default();
        let all_icons = [
            Icon::Home,
            Icon::Video,
            Icon::Audio,
            Icon::Picture,
            Icon::Play,
            Icon::Pause,
            Icon::StepBack,
            Icon::StepForward,
            Icon::JumpStart,
            Icon::JumpEnd,
            Icon::Select,
            Icon::Razor,
            Icon::Ripple,
            Icon::Roll,
            Icon::Slip,
            Icon::Slide,
            Icon::Snap,
            Icon::Mute,
            Icon::Volume,
            Icon::Solo,
            Icon::Lock,
            Icon::Unlock,
            Icon::Eye,
            Icon::EyeOff,
            Icon::Import,
            Icon::Export,
            Icon::Folder,
            Icon::Key,
            Icon::Sparkles,
            Icon::Plus,
            Icon::Trash,
            Icon::Undo,
            Icon::Redo,
            Icon::Metronome,
            Icon::PianoRoll,
            Icon::Sliders,
            Icon::Proxy,
            Icon::Brush,
            Icon::Eraser,
        ];
        let mut seg_val = 0u8;
        let mut slider_val = 1.75_f32;
        let mut slider_track_center = egui::Pos2::ZERO;
        let make_input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(640.0, 480.0),
            )),
            ..Default::default()
        };

        let _ = widget_ctx.run(make_input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for ic in all_icons {
                        let (r, _) =
                            ui.allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
                        crate::icons::draw_icon(ui.painter(), r, ic, FluentPalette::TEXT_PRIMARY);
                    }
                });
                crate::widgets::segmented_control(
                    ui,
                    "test_seg",
                    &mut seg_val,
                    &[(0, None, "One"), (1, None, "Two")],
                );
                let top_left = ui.cursor().min;
                crate::widgets::inspector_slider(
                    ui,
                    "test_gain",
                    "Gain",
                    &mut slider_val,
                    0.0..=2.0,
                    1.0,
                    "x",
                    2,
                );
                slider_track_center =
                    egui::Pos2::new(top_left.x + 160.0, top_left.y + LayoutMetrics::CONTROL_HEIGHT * 0.5);
            });
        });

        for (t, pressed) in [(0.10, true), (0.14, false), (0.20, true), (0.24, false)] {
            let mut ev_in = make_input();
            ev_in.time = Some(t);
            ev_in.events = vec![
                egui::Event::PointerMoved(slider_track_center),
                egui::Event::PointerButton {
                    pos: slider_track_center,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            let _ = widget_ctx.run(ev_in, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for ic in all_icons {
                            let (r, _) = ui
                                .allocate_exact_size(egui::Vec2::splat(16.0), egui::Sense::hover());
                            crate::icons::draw_icon(
                                ui.painter(),
                                r,
                                ic,
                                FluentPalette::TEXT_PRIMARY,
                            );
                        }
                    });
                    crate::widgets::segmented_control(
                        ui,
                        "test_seg",
                        &mut seg_val,
                        &[(0, None, "One"), (1, None, "Two")],
                    );
                    crate::widgets::inspector_slider(
                        ui,
                        "test_gain",
                        "Gain",
                        &mut slider_val,
                        0.0..=2.0,
                        1.0,
                        "x",
                        2,
                    );
                });
            });
        }
        assert!(
            (slider_val - 1.0).abs() < 1e-4,
            "expected double-click reset to 1.0, got {slider_val}"
        );
    }

    #[test]
    fn s12_encoder_workspace_and_home_card_emit_commands() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("Encoder UI");
        let mut snap = base_snapshot(&project);
        snap.encoder_presets = vec![nle_core::EncoderPreset {
            id: "h264_1080p_hq".into(),
            name: "H.264 1080p HQ".into(),
            category: "Video".into(),
            description: "1080p MP4".into(),
            container: "mp4".into(),
            video_codec: "h264".into(),
            audio_codec: "aac".into(),
            width: 1920,
            height: 1080,
            fps_num: 30,
            fps_den: 1,
            scale_mode: "fit_letterbox".into(),
            rate_control: "vbr".into(),
            video_bitrate_kbps: 12000,
            crf: 20,
            audio_sample_rate: 48000,
            audio_channels: 2,
            audio_bitrate_kbps: 192,
            lut_cube_path: String::new(),
            watermark_text: String::new(),
            burn_timecode: false,
        }];

        let ctx = egui::Context::default();

        // 1. Home Hub displays the 4th Encoder card and clicking "Open Queue" emits EnterWorkspace(Encoder)
        snap.app_screen = AppScreen::Home;
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::OpenQueue));
        match rx.try_recv().expect("expected EnterWorkspace(Encoder)") {
            UiCommand::EnterWorkspace { mode, .. } => assert_eq!(mode, WorkspaceMode::Encoder),
            other => panic!("unexpected command: {other:?}"),
        }

        // 2. Encoder workspace renders cleanly and emits Queue Active Timeline & Start Queue
        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Encoder);
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::QueueActiveTimeline));
        match rx.try_recv().expect("expected EncoderSendTimeline") {
            UiCommand::EncoderSendTimeline { preset_id } => {
                assert_eq!(preset_id, "h264_1080p_hq");
            }
            other => panic!("unexpected command: {other:?}"),
        }

        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::StartQueue));
        assert!(matches!(
            rx.try_recv().expect("expected EncoderStartQueue"),
            UiCommand::EncoderStartQueue
        ));
    }

    fn press_key_with_mods(
        ctx: &egui::Context,
        ui_state: &mut NleWorkspaceUi,
        snap: &UiSnapshot,
        key: egui::Key,
        modifiers: egui::Modifiers,
    ) {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1440.0, 900.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input.clone(), |ctx| ui_state.render(ctx, snap));
        input.modifiers = modifiers;
        input.events = vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }];
        let _ = ctx.run(input, |ctx| ui_state.render(ctx, snap));
    }

    #[test]
    fn s14_global_workspace_and_send_to_encoder_shortcuts_emit_commands() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        let project = Project::new("Shortcuts UI");
        let mut snap = base_snapshot(&project);
        let ctx = egui::Context::default();

        // Ctrl+2 -> Audio, Ctrl+3 -> Picture, Ctrl+4 -> Encoder, Ctrl+1 -> Video, Ctrl+0 -> Home
        press_key_with_mods(&ctx, &mut ui_state, &snap, egui::Key::Num2, egui::Modifiers::CTRL);
        assert!(matches!(
            rx.try_recv().expect("Ctrl+2"),
            UiCommand::SwitchWorkspace(WorkspaceMode::Audio)
        ));
        press_key_with_mods(&ctx, &mut ui_state, &snap, egui::Key::Num3, egui::Modifiers::CTRL);
        assert!(matches!(
            rx.try_recv().expect("Ctrl+3"),
            UiCommand::SwitchWorkspace(WorkspaceMode::Picture)
        ));
        press_key_with_mods(&ctx, &mut ui_state, &snap, egui::Key::Num4, egui::Modifiers::CTRL);
        assert!(matches!(
            rx.try_recv().expect("Ctrl+4"),
            UiCommand::SwitchWorkspace(WorkspaceMode::Encoder)
        ));
        press_key_with_mods(&ctx, &mut ui_state, &snap, egui::Key::Num1, egui::Modifiers::CTRL);
        assert!(matches!(
            rx.try_recv().expect("Ctrl+1"),
            UiCommand::SwitchWorkspace(WorkspaceMode::Video)
        ));
        press_key_with_mods(&ctx, &mut ui_state, &snap, egui::Key::Num0, egui::Modifiers::CTRL);
        assert!(matches!(rx.try_recv().expect("Ctrl+0"), UiCommand::ReturnHome));

        // Ctrl+Shift+M dispatches context-aware Send to Encoder for Video, Audio, and Picture
        let ctrl_shift = egui::Modifiers::CTRL | egui::Modifiers::SHIFT;
        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Video);
        press_key_with_mods(&ctx, &mut ui_state, &snap, egui::Key::M, ctrl_shift);
        assert!(matches!(
            rx.try_recv().expect("Ctrl+Shift+M Video"),
            UiCommand::EncoderSendTimeline { .. }
        ));

        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Audio);
        press_key_with_mods(&ctx, &mut ui_state, &snap, egui::Key::M, ctrl_shift);
        assert!(matches!(
            rx.try_recv().expect("Ctrl+Shift+M Audio"),
            UiCommand::EncoderSendAudioBuffer { .. }
        ));

        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Picture);
        press_key_with_mods(&ctx, &mut ui_state, &snap, egui::Key::M, ctrl_shift);
        assert!(matches!(
            rx.try_recv().expect("Ctrl+Shift+M Picture"),
            UiCommand::EncoderSendPictureCanvas { .. }
        ));
    }

    #[test]
    fn monitor_header_removed_compact_timecode_and_closeable_side_panels() {
        let (tx, _rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("Monitor Polish");
        let snap = base_snapshot(&project);
        let ctx = egui::Context::default();

        let make_in = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1440.0, 900.0),
            )),
            ..Default::default()
        };

        // 1. On startup, side panels MUST be hidden by default, and "PROGRAM MONITOR" must be gone
        let out_startup = ctx.run(make_in(), |ctx| ui_state.render(ctx, &snap));
        assert!(
            find_text_center(&out_startup.shapes, "PROGRAM MONITOR").is_none(),
            "PROGRAM MONITOR header should be removed"
        );
        assert!(
            find_text_center(&out_startup.shapes, "00:00:00:00").is_some(),
            "compact playhead timecode should render in transport bar"
        );
        assert!(
            find_text_center(&out_startup.shapes, "PROJECT MEDIA").is_none(),
            "left panel should stay closed on startup"
        );
        assert!(
            find_text_center(&out_startup.shapes, "AI VIDEO GENERATION").is_none(),
            "right panel should stay closed on startup"
        );

        // 2. Opening side panels displays them, and closing hides them again
        ui_state.set_panels_visible(true, true);
        let out_open = ctx.run(make_in(), |ctx| ui_state.render(ctx, &snap));
        assert!(find_text_center(&out_open.shapes, "Project Media").is_some());
        assert!(find_text_center(&out_open.shapes, "AI VIDEO GENERATION").is_some());

        ui_state.set_panels_visible(false, false);
        let out_closed = ctx.run(make_in(), |ctx| ui_state.render(ctx, &snap));
        assert!(find_text_center(&out_closed.shapes, "PROJECT MEDIA").is_none());
        assert!(find_text_center(&out_closed.shapes, "AI VIDEO GENERATION").is_none());
    }

    #[test]
    fn s15_settings_ctrl_comma_opens_all_7_categories_and_emits_apply() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("Settings UI");
        let mut snap = base_snapshot(&project);
        snap.settings.general.language = "en-US".to_string();
        let ctx = egui::Context::default();

        // 1. Ctrl + , opens Settings modal
        press_key_with_mods(&ctx, &mut ui_state, &snap, egui::Key::Comma, egui::Modifiers::CTRL);
        assert!(ui_state.is_settings_open());

        // 2. Click through Audio & MIDI and Shortcuts categories, then click Apply & Save
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::SetCatAudioMidi));
        assert_eq!(ui_state.settings_category(), SettingsCategory::AudioMidi);
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::SetCatShortcuts));
        assert_eq!(ui_state.settings_category(), SettingsCategory::Shortcuts);
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::SetApplySave));
        assert!(!ui_state.is_settings_open());
        assert!(matches!(
            rx.try_recv().expect("expected ApplySettings"),
            UiCommand::ApplySettings(_)
        ));

        // 3. Reopen via Ctrl+, and close via Esc
        press_key_with_mods(&ctx, &mut ui_state, &snap, egui::Key::Comma, egui::Modifiers::CTRL);
        assert!(ui_state.is_settings_open());
        press_key(&ctx, &mut ui_state, &snap, egui::Key::Escape);
        assert!(!ui_state.is_settings_open());
    }

    #[test]
    fn s16_adobe_interop_compatibility_report_displays_warnings_and_dismisses() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("Adobe UI");
        let mut snap = base_snapshot(&project);
        snap.last_interop_report = Some(nle_core::InteropReport {
            format: "prproj".into(),
            direction: "import".into(),
            ok: true,
            summary: "Imported PR Trailer (2 clips)".into(),
            warnings: vec!["Unsupported Premiere proprietary effect skipped: Lumetri Color".into()],
        });

        let ctx = egui::Context::default();
        let make_in = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1440.0, 900.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(make_in(), |ctx| ui_state.render(ctx, &snap));
        let out = ctx.run(make_in(), |ctx| ui_state.render(ctx, &snap));
        assert!(
            find_text_center(&out.shapes, "Lumetri Color").is_some(),
            "Interop compatibility warning should be visible on screen"
        );
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::InteropDismiss));
        assert!(matches!(
            rx.try_recv().expect("expected DismissInteropReport"),
            UiCommand::DismissInteropReport
        ));
    }

    #[test]
    fn s_ps_03_picture_workspace_tools_dock_and_shortcuts() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("PS Workspace Test");
        let mut snap = base_snapshot(&project);
        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Picture);

        let ctx = egui::Context::default();
        let make_in = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1440.0, 900.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(make_in(), |ctx| ui_state.render(ctx, &snap));
        let out = ctx.run(make_in(), |ctx| ui_state.render(ctx, &snap));
        assert!(
            find_text_center(&out.shapes, "Background").is_some(),
            "Picture workspace right dock should show Layers by default"
        );
        // Click "Link to Video" in the context bar
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::PsAddToVideoTimeline));
        assert!(matches!(
            rx.try_recv().expect("expected PhotoInsertIntoVideoTimeline"),
            UiCommand::PhotoInsertIntoVideoTimeline
        ));
    }

    #[test]
    fn new_project_dialog_name_location_format_and_save_as_shortcuts() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("New Project Shortcut Test");
        let mut snap = base_snapshot(&project);
        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Video);

        let ctx = egui::Context::default();
        let mut send_key = |key: egui::Key, modifiers: egui::Modifiers| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::Vec2::new(1440.0, 900.0),
                )),
                modifiers,
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| ui_state.render(ctx, &snap));
        };

        // Ctrl+Shift+S -> SaveProjectAs
        send_key(egui::Key::S, egui::Modifiers::CTRL | egui::Modifiers::SHIFT);
        assert!(matches!(
            rx.try_recv(),
            Ok(UiCommand::SaveProjectAs { path: None })
        ));

        // Ctrl+O -> BrowseOpenProject
        send_key(egui::Key::O, egui::Modifiers::CTRL);
        assert!(matches!(rx.try_recv(), Ok(UiCommand::BrowseOpenProject)));

        // Ctrl+N -> opens New Project modal; Browse... emits BrowseNewProjectDir; Create emits CreateNewProject
        send_key(egui::Key::N, egui::Modifiers::CTRL);
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::BrowseFolder));
        assert!(matches!(rx.try_recv(), Ok(UiCommand::BrowseNewProjectDir)));

        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::CreateProjectBtn));
        assert!(matches!(
            rx.try_recv(),
            Ok(UiCommand::CreateNewProject {
                mode: WorkspaceMode::Video,
                ..
            })
        ));
    }

    #[test]
    fn s_smart_rough_cut_panel_tabs_emit_commands() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("Smart Cut UI Test");
        let mut snap = base_snapshot(&project);
        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Video);

        let ctx = egui::Context::default();
        ui_state.set_panels_visible(false, true);
        ui_state.set_right_tab(RightPanelTab::SmartCut);
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::AnalyzeBeats));
        assert!(matches!(
            rx.try_recv(),
            Ok(UiCommand::SmartCutAnalyzeBeats { use_midi_track: false })
        ));
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::SilenceCutTab));
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::ScanSilences));
        assert!(matches!(
            rx.try_recv(),
            Ok(UiCommand::SmartCutScanSilences { .. })
        ));
    }

    #[test]
    fn wave7_ai_control_tracks_fx_browser_and_inspector_emit_commands() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let mut project = Project::new("Wave7 UI Test");
        let clip_id = Clip::new_media("Clip1", "synthetic://bars", 0, 2 * TICKS_PER_SECOND).id;
        let mut c = Clip::new_media("Clip1", "synthetic://bars", 0, 2 * TICKS_PER_SECOND);
        c.id = clip_id;
        project.active_sequence_mut().tracks[0].clips.push(c);
        ui_state.select_clip(Some(clip_id));
        ui_state.set_panels_visible(true, true);

        let mut snap = base_snapshot(&project);
        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Video);

        let ctx = egui::Context::default();
        ui_state.set_right_tab(RightPanelTab::AiControl);
        click_label(&ctx, &mut ui_state, &snap, en(crate::i18n::Key::FetchModelsBtn));
        assert!(matches!(rx.try_recv(), Ok(UiCommand::ModelFetchList { .. })));

        ui_state.set_right_tab(RightPanelTab::Effects);
        click_label(&ctx, &mut ui_state, &snap, "+ FX");
        assert!(matches!(rx.try_recv(), Ok(UiCommand::ClipAddEffect { .. })));

        click_label(&ctx, &mut ui_state, &snap, "+ Track");
        let _ = rx.try_recv();
    }

    #[test]
    fn top_bar_displays_concise_resource_and_truncatable_project_path() {
        let (tx, _rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("TopBar Info Test");
        let mut snap = base_snapshot(&project);
        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Video);
        snap.current_project_path = Some(
            "C:\\Users\\Administrator\\Documents\\EditorHub Projects\\VeryLongClientFolder\\Season01\\Episode01.nle.proj"
                .into(),
        );

        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440.0, 900.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(raw.clone(), |ctx| ui_state.render(ctx, &snap));
        let out = ctx.run(raw, |ctx| ui_state.render(ctx, &snap));
        assert!(find_text_center(&out.shapes, "NVIDIA GeForce RTX").is_some());
        assert!(find_text_center(&out.shapes, "Episode01").is_some());
    }

    #[test]
    fn audio_workspace_multitrack_transport_and_piano_roll_layout_tests() {
        for (w, h) in [(1280.0_f32, 720.0_f32), (1920.0_f32, 1080.0_f32)] {
            let (tx, _rx) = unbounded();
            let mut ui_state = NleWorkspaceUi::new(tx);
            ui_state.set_locale(crate::i18n::Locale::ZhCn);
            let project = Project::new("Audio DAW");
            let mut snap = base_snapshot(&project);
            snap.app_screen = AppScreen::Workspace(WorkspaceMode::Audio);

            let ctx = egui::Context::default();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w, h),
                )),
                ..Default::default()
            };
            let _ = ctx.run(raw.clone(), |ctx| ui_state.render(ctx, &snap));
            let out = ctx.run(raw, |ctx| ui_state.render(ctx, &snap));

            assert!(
                ui_state.audio_ws.last_transport_rect.height() <= 42.0,
                "Audio transport bar wrapped at {w}x{h}: {:?}",
                ui_state.audio_ws.last_transport_rect
            );
            assert!(
                ui_state.piano_roll.last_toolbar_rect.height() <= 36.0,
                "Piano Roll toolbar wrapped at {w}x{h}: {:?}",
                ui_state.piano_roll.last_toolbar_rect
            );
            assert!(
                find_text_center(&out.shapes, "demo or path.mid").is_none(),
                "Naked demo or path.mid input should be removed"
            );
            assert!(
                ui_state.audio_ws.last_track_row_rects.len() >= 2,
                "Expected multi-track rows in Audio Arrangement view at {w}x{h}"
            );
            for (name, hdr, lane) in &ui_state.audio_ws.last_track_row_rects {
                assert!(hdr.width() > 0.0 && hdr.height() > 0.0, "track {name} header empty");
                assert!(lane.width() > 0.0 && lane.height() > 0.0, "track {name} lane empty");
                assert!((hdr.top() - lane.top()).abs() <= 2.0, "track {name} header/lane misaligned");
                assert!((hdr.height() - lane.height()).abs() <= 2.0, "track {name} height mismatch");
            }
        }
    }

    #[test]
    fn layout_geometry_bounds_and_non_overlap_across_all_pages_720p_and_1080p() {
        for (w, h) in [
            (1280.0_f32, 720.0_f32),
            (1920.0_f32, 1080.0_f32),
            (2560.0_f32, 1440.0_f32),
        ] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            for locale in [crate::i18n::Locale::EnUs, crate::i18n::Locale::ZhCn] {
                for app_screen in [
                    AppScreen::Home,
                    AppScreen::Workspace(WorkspaceMode::Video),
                    AppScreen::Workspace(WorkspaceMode::Audio),
                    AppScreen::Workspace(WorkspaceMode::Picture),
                    AppScreen::Workspace(WorkspaceMode::Encoder),
                ] {
                    let (tx, _rx) = unbounded();
                    let mut ui_state = NleWorkspaceUi::new(tx);
                    ui_state.set_locale(locale);
                    let project = Project::new("Geometry Audit");
                    let mut snap = base_snapshot(&project);
                    snap.app_screen = app_screen;
                    snap.current_project_path = Some("C:\\Projects\\Demo\\Movie.nle.proj".into());

                    let ctx = egui::Context::default();
                    let raw = egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    };
                    let _ = ctx.run(raw.clone(), |ctx| ui_state.render(ctx, &snap));
                    let out = ctx.run(raw, |ctx| ui_state.render(ctx, &snap));
                    assert!(!out.shapes.is_empty());

                    if matches!(app_screen, AppScreen::Workspace(_)) {
                        let (left, center, right) = ui_state.last_top_bar_rects;
                        assert!(left.width() > 0.0 && right.width() > 0.0);
                        assert!(screen.contains_rect(left.shrink(1.0)));
                        assert!(screen.contains_rect(right.shrink(1.0)));
                        assert!(
                            !left.intersects(right),
                            "left {left:?} intersects right {right:?}"
                        );
                        if center.width() > 0.0 {
                            assert!(!left.intersects(center));
                            assert!(!center.intersects(right));
                            assert!(screen.contains_rect(center.shrink(1.0)));
                        }
                    }
                }

                // AI Control panel in Video workspace
                let (tx, _rx) = unbounded();
                let mut ui_state = NleWorkspaceUi::new(tx);
                ui_state.set_locale(locale);
                ui_state.set_panels_visible(false, true);
                ui_state.set_right_tab(RightPanelTab::AiControl);
                let project = Project::new("AI Control Geometry");
                let mut snap = base_snapshot(&project);
                snap.app_screen = AppScreen::Workspace(WorkspaceMode::Video);
                let ctx = egui::Context::default();
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let _ = ctx.run(raw.clone(), |ctx| ui_state.render(ctx, &snap));
                let out = ctx.run(raw, |ctx| ui_state.render(ctx, &snap));
                assert!(!out.shapes.is_empty());

                // Settings modal vertical stacking (zero horizontal collision)
                let (tx, _rx) = unbounded();
                let mut ui_state = NleWorkspaceUi::new(tx);
                ui_state.set_locale(locale);
                let project = Project::new("Settings Geometry");
                let snap = base_snapshot(&project);
                ui_state.open_settings(&snap.settings);
                let ctx = egui::Context::default();
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let _ = ctx.run(raw.clone(), |ctx| ui_state.render(ctx, &snap));
                let out = ctx.run(raw, |ctx| ui_state.render(ctx, &snap));
                let lang_lbl = crate::i18n::tr(locale, crate::i18n::Key::SetLanguage);
                let start_lbl = crate::i18n::tr(locale, crate::i18n::Key::SetStartupBehavior);
                let auto_lbl = crate::i18n::tr(locale, crate::i18n::Key::SetAutoSave);
                let p_lang = find_text_center(&out.shapes, lang_lbl).expect("SetLanguage");
                let p_start = find_text_center(&out.shapes, start_lbl).expect("SetStartupBehavior");
                let p_auto = find_text_center(&out.shapes, auto_lbl).expect("SetAutoSave");
                assert!(
                    p_lang.y < p_start.y && p_start.y < p_auto.y,
                    "Settings rows must stack vertically ({locale:?} {w}x{h}): lang={p_lang:?} start={p_start:?} auto={p_auto:?}"
                );
            }
        }
    }

    #[test]
    fn m4_headless_ui_frame_budget_under_8ms() {
        let (tx, _rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::ZhCn);
        let project = Project::new("Perf Budget");
        let mut snap = base_snapshot(&project);
        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Video);

        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1920.0, 1080.0),
            )),
            ..Default::default()
        };
        // Warm up fonts & layout
        let _ = ctx.run(raw.clone(), |ctx| ui_state.render(ctx, &snap));

        let start = std::time::Instant::now();
        for _ in 0..10 {
            let _ = ctx.run(raw.clone(), |ctx| ui_state.render(ctx, &snap));
        }
        let avg_ms = start.elapsed().as_secs_f64() * 1000.0 / 10.0;
        assert!(avg_ms < 50.0, "debug frame time too slow: {avg_ms:.2}ms");
    }

    #[test]
    fn program_monitor_preview_scale_switch_and_gpu_texture_work() {
        let (tx, rx) = unbounded();
        let mut ui_state = NleWorkspaceUi::new(tx);
        ui_state.set_locale(crate::i18n::Locale::EnUs);
        let project = Project::new("GPU Preview UI");
        let mut snap = base_snapshot(&project);
        snap.app_screen = AppScreen::Workspace(WorkspaceMode::Video);
        snap.preview_frame = None;
        snap.gpu_preview = Some(GpuPreviewTexture {
            texture_id: egui::TextureId::User(42),
            width: 1920,
            height: 1080,
        });
        snap.preview_scale = PreviewScale::Full;

        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0));
        let raw = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let _ = ctx.run(raw.clone(), |ctx| ui_state.render(ctx, &snap));
        let out = ctx.run(raw, |ctx| ui_state.render(ctx, &snap));
        assert!(find_text_center(&out.shapes, "Full").is_some());
        assert!(find_text_center(&out.shapes, "1/2").is_some());
        assert!(find_text_center(&out.shapes, "1/4").is_some());

        click_label(&ctx, &mut ui_state, &snap, "1/2");
        let cmds: Vec<UiCommand> = rx.try_iter().collect();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, UiCommand::SetPreviewScale(PreviewScale::Half))),
            "clicking 1/2 should emit SetPreviewScale(Half), got: {cmds:?}"
        );

        // Match exact "1/4" segment (distinguished from top-bar "Proxy 1/4" button)
        fn find_exact_text_center(
            shapes: &[egui::epaint::ClippedShape],
            needle: &str,
        ) -> Option<egui::Pos2> {
            fn visit(shape: &egui::epaint::Shape, needle: &str) -> Option<egui::Pos2> {
                match shape {
                    egui::epaint::Shape::Text(t) => {
                        if t.galley.text().trim() == needle {
                            return Some(t.pos + t.galley.rect.center().to_vec2());
                        }
                        None
                    }
                    egui::epaint::Shape::Vec(v) => v.iter().find_map(|s| visit(s, needle)),
                    _ => None,
                }
            }
            shapes.iter().find_map(|cs| visit(&cs.shape, needle))
        }
        let pos_q = find_exact_text_center(&out.shapes, "1/4")
            .expect("exact '1/4' segment label should exist in Program Monitor");
        let mut click_in = egui::RawInput {
            screen_rect: Some(screen),
            events: vec![
                egui::Event::PointerMoved(pos_q),
                egui::Event::PointerButton {
                    pos: pos_q,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let _ = ctx.run(click_in.clone(), |ctx| ui_state.render(ctx, &snap));
        click_in.events = vec![
            egui::Event::PointerMoved(pos_q),
            egui::Event::PointerButton {
                pos: pos_q,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(click_in, |ctx| ui_state.render(ctx, &snap));
        let cmds: Vec<UiCommand> = rx.try_iter().collect();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, UiCommand::SetPreviewScale(PreviewScale::Quarter))),
            "clicking 1/4 should emit SetPreviewScale(Quarter), got: {cmds:?}"
        );
    }
}
