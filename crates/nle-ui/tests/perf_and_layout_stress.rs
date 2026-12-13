use crossbeam_channel::unbounded;
use nle_core::{BuiltinEffectKind, Clip, EffectInstance, Project, Track, TrackKind, TICKS_PER_SECOND};
use nle_ui::{AppScreen, NleWorkspaceUi, UiSnapshot, WorkspaceMode};

#[test]
fn ui_stress_renders_20_tracks_50_clips_and_settings_at_720p_and_1080p() {
    let mut project = Project::new("Stress Project");
    let seq = project.active_sequence_mut();
    for i in 0..16 {
        seq.tracks.push(Track::new(format!("V_Extra_{i}"), TrackKind::Video));
    }
    for i in 0..50 {
        let t_idx = i % seq.tracks.len();
        let mut c = Clip::new_media(
            format!("Clip_{i}"),
            "synthetic://bars",
            (i as i64) * TICKS_PER_SECOND,
            TICKS_PER_SECOND,
        );
        c.effects.push(EffectInstance::new(BuiltinEffectKind::Vignette, "Vignette"));
        seq.tracks[t_idx].clips.push(c);
    }

    let (tx, _rx) = unbounded();
    let mut ui = NleWorkspaceUi::new(tx);
    let snap = UiSnapshot {
        app_screen: AppScreen::Workspace(WorkspaceMode::Video),
        recent_projects: vec![],
        project_name: project.name.clone(),
        sequence: project.active_sequence().clone(),
        is_playing: false,
        can_undo: false,
        can_redo: false,
        undo_label: None,
        redo_label: None,
        engine_version: (1, 0, 1),
        ffmpeg_enabled: true,
        cache_hits: 0,
        lut_enabled: false,
        lut_intensity: 0.75,
        active_lut_name: "Built-in".into(),
        available_luts: vec!["Built-in".into()],
        status_banner: "Stress".into(),
        plugins: vec![],
        preview_frame: None,
        gpu_preview: None,
        preview_scale: nle_ui::PreviewScale::Full,
        preview_scale_filter: nle_ui::PreviewScaleFilter::Bilinear,
        preview_tone_map: nle_ui::PreviewToneMap::None,
        active_placeholder_overlay: None,
        i2v_first_frame_ready: false,
        i2v_last_frame_ready: false,
        audio_meters: Default::default(),
        whisper_enabled: false,
        active_subtitle: None,
        audio_waveform_peaks: vec![0.2, 0.8, 0.5, 0.9],
        proxy_playback_enabled: false,
        vram_pool: nle_ui::VramPoolView {
            allocated_mb: 64.0,
            budget_mb: 512.0,
            reuse_pct: 90.0,
        },
        gpu_info: nle_ui::GpuInfoView::default(),
        local_subtitle_model_path: "models/ggml-base.bin".into(),
        active_midi_preset: 0,
        onnx_enabled: false,
        models: vec![],
        vst3_plugins: vec![],
        script_effects: vec![],
        active_script_effect: None,
        script_effect_mix: 0.5,
        midi_devices: vec![],
        active_midi_input_device: None,
        tsf_enabled: true,
        soundfont_loaded: false,
        midi_synth_mode: 0,
        polysynth_waveform: 1,
        pocketfft_enabled: true,
        spectrogram_frame: None,
        loudness: nle_ui::LoudnessMetricsView {
            momentary_lufs: -14.0,
            short_term_lufs: -14.0,
            integrated_lufs: -14.0,
            true_peak_dbtp: -1.0,
        },
        noise_print_captured: false,
        photo_frame: None,
        photo_layers: vec![],
        photo_allocated_tiles: 0,
        photo_overlay_on_video: false,
        encoder_presets: vec![],
        encoder_jobs: vec![],
        encoder_summary: Default::default(),
        encoder_concurrency: 2,
        encoder_watch_folders: vec![],
        encoder_hw_summary: "HW".into(),
        settings: Default::default(),
        settings_diag: Default::default(),
        last_interop_report: None,
        photo_histogram: None,
        photo_history: vec![],
        photo_selection_contours: vec![],
        photo_has_selection: false,
        photo_sampled_rgba: None,
        current_project_path: None,
        default_projects_dir: ".".into(),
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
    };

    ui.open_settings(&snap.settings);
    let ctx = egui::Context::default();
    for (w, h) in [(1280.0_f32, 720.0_f32), (1920.0_f32, 1080.0_f32)] {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
            ..Default::default()
        };
        for _ in 0..10 {
            let out = ctx.run(raw.clone(), |ctx| ui.render(ctx, &snap));
            assert!(!out.shapes.is_empty());
        }
    }
}
