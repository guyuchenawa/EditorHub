//! CURSOR_08: headless workspace render stays panic-free with a large timeline and settings open.

use std::time::Instant;

use crossbeam_channel::unbounded;
use nle_core::{AppSettings, BuiltinEffectKind, Clip, EffectInstance, Project, Track, TrackKind, TICKS_PER_SECOND};
use nle_ui::{
    AppScreen, AudioMeterView, EncoderCodecInfoView, EncoderQueueSummaryView, LoudnessMetricsView,
    MidiDeviceView, ModelEntryView, NleWorkspaceUi, PreviewFrame, RasterLayerView, ScriptEffectView,
    SettingsDiagnosticsView, UiSnapshot, VramPoolView, Vst3EntryView, WorkspaceMode,
};

fn heavy_project() -> Project {
    let mut project = Project::new("layout-stress");
    let seq = project.active_sequence_mut();
    while seq.tracks.len() < 22 {
        let index = seq.tracks.len() + 1;
        seq.tracks.push(Track::new(format!("V{index}"), TrackKind::Video));
    }
    for (track_index, track) in seq.tracks.iter_mut().enumerate() {
        if track.kind != TrackKind::Video {
            continue;
        }
        for clip_index in 0..3 {
            let mut clip = Clip::new_media(
                format!("shot-{track_index}-{clip_index}"),
                "synthetic://bars",
                (clip_index as i64) * 2 * TICKS_PER_SECOND,
                TICKS_PER_SECOND,
            );
            clip.effects.push(EffectInstance::new(BuiltinEffectKind::Vignette, "Vignette"));
            clip.effects.push(EffectInstance::new(BuiltinEffectKind::UsmSharpen, "Sharpen"));
            track.clips.push(clip);
        }
    }
    project
}

fn snapshot(project: &Project) -> UiSnapshot {
    UiSnapshot {
        app_screen: AppScreen::Workspace(WorkspaceMode::Video),
        recent_projects: vec![],
        project_name: project.name.clone(),
        sequence: project.active_sequence().clone(),
        is_playing: false,
        can_undo: true,
        can_redo: false,
        undo_label: Some("Add FX".into()),
        redo_label: None,
        engine_version: (1, 0, 1),
        ffmpeg_enabled: true,
        cache_hits: 4,
        lut_enabled: true,
        lut_intensity: 0.75,
        active_lut_name: "Built-in Cinema".into(),
        available_luts: vec!["Built-in Cinema".into()],
        status_banner: "Ready".into(),
        plugins: vec![],
        preview_frame: None,
        active_placeholder_overlay: None,
        i2v_first_frame_ready: false,
        i2v_last_frame_ready: false,
        audio_meters: AudioMeterView::default(),
        whisper_enabled: false,
        active_subtitle: None,
        audio_waveform_peaks: vec![0.2, 0.6, 0.9, 0.4],
        proxy_playback_enabled: false,
        vram_pool: VramPoolView {
            allocated_mb: 128.0,
            budget_mb: 512.0,
            reuse_pct: 90.0,
        },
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
        photo_layers: vec![RasterLayerView {
            id: 1,
            name: "Background".into(),
            kind: nle_core::PhotoLayerKind::Raster,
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
        }],
        photo_allocated_tiles: 1,
        photo_overlay_on_video: false,
        encoder_presets: vec![],
        encoder_jobs: vec![],
        encoder_summary: EncoderQueueSummaryView::default(),
        encoder_concurrency: 1,
        encoder_watch_folders: vec![],
        encoder_hw_summary: "HW/SW Ready".into(),
        settings: AppSettings::default(),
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
        photo_histogram: None,
        photo_history: vec![],
        photo_selection_contours: vec![],
        photo_has_selection: false,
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
    }
}

fn render_frames(ui: &mut NleWorkspaceUi, snap: &UiSnapshot, width: f32, height: f32, frames: u32) -> f64 {
    let ctx = egui::Context::default();
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height))),
        ..Default::default()
    };
    let _ = ctx.run(raw.clone(), |ctx| ui.render(ctx, snap));
    let start = Instant::now();
    for _ in 0..frames {
        let _ = ctx.run(raw.clone(), |ctx| ui.render(ctx, snap));
    }
    start.elapsed().as_secs_f64() * 1000.0 / f64::from(frames)
}

#[test]
fn heavy_timeline_and_open_settings_stay_bounded() {
    let project = heavy_project();
    let clip_count = project
        .active_sequence()
        .tracks
        .iter()
        .map(|track| track.clips.len())
        .sum::<usize>();
    let fx_count = project
        .active_sequence()
        .tracks
        .iter()
        .flat_map(|track| track.clips.iter())
        .map(|clip| clip.effects.len())
        .sum::<usize>();
    assert!(project.active_sequence().tracks.len() >= 20);
    assert!(clip_count >= 50, "clips={clip_count}");
    assert!(fx_count >= 50, "fx={fx_count}");

    let snap = snapshot(&project);
    let (tx, _rx) = unbounded();
    let mut ui = NleWorkspaceUi::new(tx);
    ui.set_panels_visible(true, true);
    ui.open_settings(&AppSettings::default());
    assert!(ui.is_settings_open());

    let hd = render_frames(&mut ui, &snap, 1280.0, 720.0, 50);
    let fhd = render_frames(&mut ui, &snap, 1920.0, 1080.0, 50);
    assert!(hd.is_finite() && hd < 400.0, "720p frame {hd:.2} ms");
    assert!(fhd.is_finite() && fhd < 400.0, "1080p frame {fhd:.2} ms");
    assert!(ui.is_settings_open());
}
