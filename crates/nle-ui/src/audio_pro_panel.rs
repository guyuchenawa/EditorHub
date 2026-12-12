use crossbeam_channel::Sender;
use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use nle_core::audio_pro::LoudnessTarget;
use nle_core::TrackKind;

use crate::commands::{UiCommand, UiSnapshot};
use crate::i18n::{active_locale, Locale};
use crate::theme::FluentPalette;
use crate::widgets::{hairline_divider, inspector_slider, panel_section_header, secondary_button};

#[derive(Debug)]
pub struct AudioProPanelState {
    pub selected_track_idx: usize,
    pub duck_db: f32,
    pub target_lufs: LoudnessTarget,
}

impl Default for AudioProPanelState {
    fn default() -> Self {
        Self {
            selected_track_idx: 0,
            duck_db: -12.0,
            target_lufs: LoudnessTarget::YouTubeMinus14,
        }
    }
}

pub fn render_audio_pro_panel(
    ui: &mut Ui,
    state: &mut AudioProPanelState,
    snap: &UiSnapshot,
    cmd_tx: &Sender<UiCommand>,
) {
    let is_zh = active_locale() == Locale::ZhCn;
    panel_section_header(ui, if is_zh { "专业音频机架" } else { "Audio Pro Rack" });
    ui.add_space(4.0);

    let audio_tracks: Vec<&nle_core::Track> = snap
        .sequence
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio)
        .collect();
    if audio_tracks.is_empty() {
        ui.label(
            RichText::new(if is_zh { "暂无音频轨" } else { "No audio tracks" })
                .color(FluentPalette::TEXT_MUTED),
        );
        return;
    }
    if state.selected_track_idx >= audio_tracks.len() {
        state.selected_track_idx = 0;
    }
    let track = audio_tracks[state.selected_track_idx];

    egui::ScrollArea::vertical().show(ui, |ui| {
        // Track selector + Record Arm + Mic Capture
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("audio_pro_track_sel")
                .selected_text(&track.name)
                .width(100.0)
                .show_ui(ui, |ui| {
                    for (i, t) in audio_tracks.iter().enumerate() {
                        ui.selectable_value(&mut state.selected_track_idx, i, &t.name);
                    }
                });
            if secondary_button(
                ui,
                None,
                if track.record_armed {
                    if is_zh { "武装中 (R)" } else { "Armed (R)" }
                } else if is_zh {
                    "录音武装 (R)"
                } else {
                    "Rec Arm"
                },
                true,
            )
            .clicked()
            {
                let _ = cmd_tx.send(UiCommand::ToggleTrackRecordArm { track_id: track.id });
            }
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let rec_lbl = if snap.mic_capture_running {
                if is_zh { "停止麦克风录音" } else { "Stop Mic Rec" }
            } else if is_zh {
                "开始麦克风录音"
            } else {
                "Start Mic Rec"
            };
            if secondary_button(ui, None, rec_lbl, true).clicked() {
                let _ = cmd_tx.send(UiCommand::ToggleMicCapture {
                    start: !snap.mic_capture_running,
                });
            }
            ui.label(
                RichText::new(format!("{:.1} dB", snap.mic_input_level_db))
                    .monospace()
                    .small()
                    .color(FluentPalette::TEXT_SECONDARY),
            );
        });

        hairline_divider(ui);

        // 8-Band Parametric EQ curve preview
        ui.label(RichText::new(if is_zh { "8 段参数均衡器 (EQ)" } else { "8-Band Parametric EQ" }).strong());
        let (eq_rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 72.0), Sense::hover());
        ui.painter()
            .rect_filled(eq_rect, CornerRadius::same(4), FluentPalette::WELL_BG);
        ui.painter().rect_stroke(
            eq_rect,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE),
            egui::StrokeKind::Inside,
        );
        let mid_y = eq_rect.center().y;
        ui.painter().line_segment(
            [Pos2::new(eq_rect.left(), mid_y), Pos2::new(eq_rect.right(), mid_y)],
            Stroke::new(1.0_f32, FluentPalette::STROKE_SUBTLE),
        );
        for (idx, b) in track.pro_rack.eq_bands.iter().enumerate() {
            let nx = (idx as f32 + 0.5) / 8.0;
            let px = eq_rect.left() + nx * eq_rect.width();
            let py = mid_y - (b.gain_db.clamp(-18.0, 18.0) / 18.0) * (eq_rect.height() * 0.42);
            ui.painter().rect_filled(
                Rect::from_center_size(Pos2::new(px, py), Vec2::splat(6.0)),
                CornerRadius::same(1),
                if b.enabled {
                    Color32::from_rgb(220, 220, 228)
                } else {
                    FluentPalette::TEXT_MUTED
                },
            );
        }

        // Dynamics & Space Rack
        let mut rack = track.pro_rack.clone();
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            changed |= ui.checkbox(&mut rack.comp_enabled, if is_zh { "压缩器" } else { "Comp" }).changed();
            changed |= ui.checkbox(&mut rack.limiter_enabled, if is_zh { "限制器" } else { "Limiter" }).changed();
            changed |= ui.checkbox(&mut rack.deesser_enabled, "De-Esser").changed();
            changed |= ui.checkbox(&mut rack.reverb_enabled, if is_zh { "混响" } else { "Reverb" }).changed();
            changed |= ui.checkbox(&mut rack.delay_enabled, if is_zh { "延迟" } else { "Delay" }).changed();
        });
        ui.label(
            RichText::new(format!("GR: -{:.1} dB", snap.audio_pro_gr_db))
                .monospace()
                .small()
                .color(FluentPalette::TEXT_SECONDARY),
        );
        changed |= inspector_slider(
            ui,
            "ap_comp_thr",
            if is_zh { "压缩阈值" } else { "Thresh" },
            &mut rack.comp_threshold_db,
            -48.0..=0.0,
            -16.0,
            " dB",
            1,
        );
        changed |= inspector_slider(
            ui,
            "ap_lim_ceil",
            if is_zh { "限制上限" } else { "Ceiling" },
            &mut rack.limiter_ceiling_db,
            -12.0..=0.0,
            -1.0,
            " dB",
            1,
        );
        if changed {
            let _ = cmd_tx.send(UiCommand::SetTrackAudioProRack {
                track_id: track.id,
                rack,
            });
        }

        hairline_divider(ui);

        // Auto-Ducking
        ui.label(RichText::new(if is_zh { "智能音乐闪避 (Auto-Ducking)" } else { "Auto-Ducking" }).strong());
        inspector_slider(
            ui,
            "ap_duck_db",
            if is_zh { "闪避衰减" } else { "Duck" },
            &mut state.duck_db,
            -30.0..=-2.0,
            -12.0,
            " dB",
            1,
        );
        if secondary_button(ui, None, if is_zh { "生成闪避包络" } else { "Generate Ducking" }, true).clicked() {
            let voice_id = audio_tracks.first().map(|t| t.id).unwrap_or(track.id);
            let _ = cmd_tx.send(UiCommand::ApplyAutoDucking {
                voice_track_id: voice_id,
                target_track_id: track.id,
                duck_db: state.duck_db,
                attack_sec: 0.12,
                release_sec: 0.35,
            });
        }

        hairline_divider(ui);

        // One-Click Vocal Polish & Loudness Normalize
        ui.label(RichText::new(if is_zh { "一键人声精修与响度标准化" } else { "Vocal Polish & Normalize" }).strong());
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut state.target_lufs, LoudnessTarget::YouTubeMinus14, "-14 LUFS");
            ui.selectable_value(&mut state.target_lufs, LoudnessTarget::PodcastMinus16, "-16 LUFS");
            ui.selectable_value(&mut state.target_lufs, LoudnessTarget::BroadcastMinus23, "-23 LUFS");
        });
        if secondary_button(ui, None, if is_zh { "一键精修并标准化" } else { "Polish & Normalize" }, true).clicked() {
            let _ = cmd_tx.send(UiCommand::ApplyVocalPolishNormalize {
                track_id: track.id,
                target: state.target_lufs,
            });
        }
    });
}
