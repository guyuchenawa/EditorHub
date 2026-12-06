//! Interactive Piano Roll panel for 960 PPQ MIDI clips (Classic Apple HIG Solid Dark).
//!
//! Features:
//! - Left clickable audition keyboard (C3..C6) sending live Note On/Off to C++20 audio engine
//! - Snap/Quantize grid selector (1/4, 1/8, 1/16, 1/32, 1/8T, 1/16T)
//! - Mouse draw, select, move, resize, and right-click/button delete of MIDI notes
//! - Velocity lane bar editing (1..127)
//! - Synth source selector (PolySynth / SoundFont `.sf2` / VSTi), MIDI input device selector,
//!   `.mid` import/export, and one-click Bounce to Audio

use crossbeam_channel::Sender;
use egui::{
    Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2,
};
use nle_core::{
    ClipId, ClipKind, MidiNote, MidiNoteId, MidiQuantizeGrid, TrackKind, MIDI_PPQ,
};

use crate::commands::{UiCommand, UiSnapshot};
use crate::i18n::{t, Key as I18nKey};
use crate::icons::Icon;
use crate::theme::{FluentPalette, LayoutMetrics};
use crate::widgets::{panel_section_header, secondary_button};

const PITCH_MIN: u8 = 48; // C3
const PITCH_MAX: u8 = 84; // C6 (37 rows)

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PianoRollLane {
    Velocity,
    Cc(u8),
}

impl PianoRollLane {
    pub fn label(self) -> &'static str {
        match self {
            Self::Velocity => t(I18nKey::Vel),
            Self::Cc(1) => t(I18nKey::CcMod),
            Self::Cc(7) => t(I18nKey::CcVol),
            Self::Cc(10) => t(I18nKey::CcPan),
            Self::Cc(64) => t(I18nKey::CcSus),
            Self::Cc(_) => "CC",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Velocity => "VEL",
            Self::Cc(1) => "CC1",
            Self::Cc(7) => "CC7",
            Self::Cc(10) => "CC10",
            Self::Cc(64) => "CC64",
            Self::Cc(_) => "CC",
        }
    }
}

pub struct PianoRollState {
    pub active_clip: Option<ClipId>,
    pub selected_note: Option<MidiNoteId>,
    pub quantize_grid: MidiQuantizeGrid,
    pub active_lane: PianoRollLane,
    pub pixels_per_beat: f32,
    pub auditioning_pitch: Option<u8>,
    pub sf2_path_draft: String,
    pub mid_path_draft: String,
    dragging_note: Option<(MidiNoteId, DragMode, i64, i64, u8, u8)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragMode {
    Move,
    ResizeRight,
}

impl Default for PianoRollState {
    fn default() -> Self {
        Self {
            active_clip: None,
            selected_note: None,
            quantize_grid: MidiQuantizeGrid::Sixteenth,
            active_lane: PianoRollLane::Velocity,
            pixels_per_beat: 76.0,
            auditioning_pitch: None,
            sf2_path_draft: String::new(),
            mid_path_draft: String::new(),
            dragging_note: None,
        }
    }
}

fn is_black_key(pitch: u8) -> bool {
    matches!(pitch % 12, 1 | 3 | 6 | 8 | 10)
}

fn pitch_name(pitch: u8) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let octave = (pitch as i32 / 12) - 1;
    format!("{}{}", NAMES[(pitch % 12) as usize], octave)
}

impl PianoRollState {
    pub fn render(
        &mut self,
        ui: &mut Ui,
        snap: &UiSnapshot,
        selected_timeline_clip: Option<ClipId>,
        cmd_tx: &Sender<UiCommand>,
    ) {
        // Resolve active MIDI clip (selected timeline clip if MIDI, else first MIDI clip in sequence)
        let mut midi_clips: Vec<(ClipId, String, nle_core::TrackId)> = Vec::new();
        for track in &snap.sequence.tracks {
            if track.kind == TrackKind::Midi {
                for clip in &track.clips {
                    if matches!(clip.kind, ClipKind::Midi(_)) {
                        midi_clips.push((clip.id, clip.name.clone(), track.id));
                    }
                }
            }
        }

        if let Some(sel) = selected_timeline_clip {
            if midi_clips.iter().any(|(id, _, _)| *id == sel) {
                self.active_clip = Some(sel);
            }
        }
        if self
            .active_clip
            .is_none_or(|id| !midi_clips.iter().any(|(cid, _, _)| *cid == id))
        {
            self.active_clip = midi_clips.first().map(|(id, _, _)| *id);
        }

        let first_midi_track_id = snap
            .sequence
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Midi)
            .map(|t| t.id);

        // Row 1: MIDI Clip, Quantize, Bounce & SMF Controls
        ui.horizontal_wrapped(|ui| {
            panel_section_header(ui, t(I18nKey::PianoRoll));

            if !midi_clips.is_empty() {
                let current_name = self
                    .active_clip
                    .and_then(|id| midi_clips.iter().find(|(cid, _, _)| *cid == id))
                    .map(|(_, n, _)| n.as_str())
                    .unwrap_or(t(I18nKey::MidiClip));
                egui::ComboBox::from_id_salt("pr_clip_sel")
                    .selected_text(current_name)
                    .width(168.0)
                    .show_ui(ui, |ui| {
                        for (cid, name, _) in &midi_clips {
                            ui.selectable_value(&mut self.active_clip, Some(*cid), name);
                        }
                    });
            } else if let Some(tid) = first_midi_track_id {
                if secondary_button(ui, Some(Icon::Plus), t(I18nKey::CreateMidiClip), true).clicked() {
                    let _ = cmd_tx.send(UiCommand::AddDemoMidiClip {
                        track_id: tid,
                        start: 0,
                    });
                }
            }

            ui.separator();
            ui.label(
                RichText::new(t(I18nKey::Grid))
                    .size(LayoutMetrics::CAPTION_SIZE)
                    .color(FluentPalette::TEXT_MUTED),
            );
            egui::ComboBox::from_id_salt("pr_quantize_grid")
                .selected_text(RichText::new(self.quantize_grid.label()).monospace())
                .width(56.0)
                .show_ui(ui, |ui| {
                    for g in [
                        MidiQuantizeGrid::Quarter,
                        MidiQuantizeGrid::Eighth,
                        MidiQuantizeGrid::Sixteenth,
                        MidiQuantizeGrid::ThirtySecond,
                        MidiQuantizeGrid::TripletEighth,
                        MidiQuantizeGrid::TripletSixteenth,
                    ] {
                        ui.selectable_value(&mut self.quantize_grid, g, g.label());
                    }
                });

            if let Some(cid) = self.active_clip {
                egui::ComboBox::from_id_salt("pr_bottom_lane")
                    .selected_text(RichText::new(self.active_lane.label()).monospace())
                    .width(86.0)
                    .show_ui(ui, |ui| {
                        for lane in [
                            PianoRollLane::Velocity,
                            PianoRollLane::Cc(1),
                            PianoRollLane::Cc(7),
                            PianoRollLane::Cc(10),
                            PianoRollLane::Cc(64),
                        ] {
                            ui.selectable_value(&mut self.active_lane, lane, lane.label());
                        }
                    });
                if secondary_button(ui, None, t(I18nKey::Quantize), true).clicked() {
                    let _ = cmd_tx.send(UiCommand::QuantizeMidiClip {
                        clip_id: cid,
                        grid: self.quantize_grid,
                        strength: 1.0,
                    });
                }
                if secondary_button(ui, Some(Icon::Audio), t(I18nKey::BounceAudio), true).clicked() {
                    let _ = cmd_tx.send(UiCommand::BounceMidiClipToAudio { clip_id: cid });
                }
                if secondary_button(ui, Some(Icon::Export), t(I18nKey::ExportMid), true).clicked() {
                    let _ = cmd_tx.send(UiCommand::ExportMidiFile { clip_id: cid });
                }
                if let Some(nid) = self.selected_note {
                    if secondary_button(ui, Some(Icon::Trash), t(I18nKey::DelNote), true).clicked() {
                        let _ = cmd_tx.send(UiCommand::DeleteMidiNote {
                            clip_id: cid,
                            note_id: nid,
                        });
                        self.selected_note = None;
                    }
                }
            }

            ui.separator();

            // Synth Engine selector (PolySynth / SoundFont / VSTi)
            let synth_labels = [t(I18nKey::PolySynth), t(I18nKey::SoundFont), t(I18nKey::Vsti)];
            let mut mode = snap.midi_synth_mode.min(2);
            egui::ComboBox::from_id_salt("pr_synth_mode")
                .selected_text(synth_labels[mode as usize])
                .width(148.0)
                .show_ui(ui, |ui| {
                    for (idx, lbl) in synth_labels.iter().enumerate() {
                        if ui.selectable_value(&mut mode, idx as u32, *lbl).changed() {
                            let _ = cmd_tx.send(UiCommand::SetMidiSynthMode {
                                mode,
                                waveform: snap.polysynth_waveform,
                            });
                        }
                    }
                });

            if mode == 0 {
                let wf_labels = [t(I18nKey::Sine), t(I18nKey::Saw), t(I18nKey::SquareWave), t(I18nKey::Triangle)];
                let mut wf = snap.polysynth_waveform.min(3);
                egui::ComboBox::from_id_salt("pr_poly_wf")
                    .selected_text(wf_labels[wf as usize])
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        for (idx, lbl) in wf_labels.iter().enumerate() {
                            if ui.selectable_value(&mut wf, idx as u32, *lbl).changed() {
                                let _ = cmd_tx.send(UiCommand::SetMidiSynthMode {
                                    mode: 0,
                                    waveform: wf,
                                });
                            }
                        }
                    });
            } else if mode == 1 {
                ui.add(
                    egui::TextEdit::singleline(&mut self.sf2_path_draft)
                        .hint_text("path/to/soundfont.sf2")
                        .desired_width(120.0),
                );
                if secondary_button(ui, Some(Icon::Import), t(I18nKey::LoadSf2), true).clicked()
                    && !self.sf2_path_draft.trim().is_empty()
                {
                    let _ = cmd_tx.send(UiCommand::LoadSoundFont {
                        path: self.sf2_path_draft.trim().to_string(),
                    });
                }
            }

            // Hardware MIDI Input device dropdown
            let dev_label = snap
                .active_midi_input_device
                .and_then(|idx| snap.midi_devices.iter().find(|d| d.device_index == idx))
                .map(|d| d.name.as_str())
                .unwrap_or(t(I18nKey::MidiInNone));
            let mut sel_dev = snap.active_midi_input_device;
            egui::ComboBox::from_id_salt("pr_midi_in")
                .selected_text(dev_label)
                .width(115.0)
                .show_ui(ui, |ui| {
                    if ui.selectable_value(&mut sel_dev, None, "None").changed() {
                        let _ = cmd_tx.send(UiCommand::SelectMidiInputDevice { device_index: None });
                    }
                    for d in &snap.midi_devices {
                        if ui
                            .selectable_value(&mut sel_dev, Some(d.device_index), &d.name)
                            .changed()
                        {
                            let _ = cmd_tx.send(UiCommand::SelectMidiInputDevice {
                                device_index: Some(d.device_index),
                            });
                        }
                    }
                });

            // Quick .mid Import
            if let Some(tid) = first_midi_track_id {
                ui.add(
                    egui::TextEdit::singleline(&mut self.mid_path_draft)
                        .hint_text("demo or path.mid")
                        .desired_width(105.0),
                );
                if secondary_button(ui, Some(Icon::Import), t(I18nKey::ImportMid), true).clicked() {
                    let path = if self.mid_path_draft.trim().is_empty() {
                        "demo".to_string()
                    } else {
                        self.mid_path_draft.trim().to_string()
                    };
                    let _ = cmd_tx.send(UiCommand::ImportMidiFile { track_id: tid, path });
                }
            }
        });

        ui.add_space(4.0);

        let Some(clip_id) = self.active_clip else {
            ui.label(
                RichText::new(t(I18nKey::NoMidiClip))
                    .color(FluentPalette::TEXT_SECONDARY),
            );
            return;
        };

        let Some(clip) = snap.sequence.clip(clip_id) else {
            return;
        };
        let ClipKind::Midi(ref midi_data) = clip.kind else {
            return;
        };

        let key_w = 54.0_f32;
        let row_h = 11.0_f32;
        let num_rows = (PITCH_MAX - PITCH_MIN + 1) as usize;
        let grid_h = (num_rows as f32) * row_h;
        let vel_h = 48.0_f32;
        let total_beats = 8.0_f32;
        let grid_w = (total_beats * self.pixels_per_beat).max(ui.available_width() - key_w - 12.0);
        let grid_step_ticks = self.quantize_grid.ticks().max(60);

        egui::ScrollArea::both()
            .id_salt("piano_roll_scroll")
            .max_height(245.0)
            .show(ui, |ui| {
                let total_size = Vec2::new(key_w + grid_w, grid_h + vel_h + 6.0);
                let (full_rect, response) =
                    ui.allocate_exact_size(total_size, Sense::click_and_drag());
                let painter = ui.painter_at(full_rect);

                let keys_rect = Rect::from_min_size(full_rect.min, Vec2::new(key_w, grid_h));
                let notes_rect = Rect::from_min_size(
                    Pos2::new(full_rect.left() + key_w, full_rect.top()),
                    Vec2::new(grid_w, grid_h),
                );
                let vel_rect = Rect::from_min_size(
                    Pos2::new(full_rect.left() + key_w, full_rect.top() + grid_h + 4.0),
                    Vec2::new(grid_w, vel_h),
                );

                // Background wells
                painter.rect_filled(notes_rect, CornerRadius::ZERO, FluentPalette::PIANO_ROW_DARK);
                painter.rect_filled(vel_rect, CornerRadius::ZERO, FluentPalette::WELL_BG);

                // Draw piano keys & horizontal pitch rows
                for row in 0..num_rows {
                    let pitch = PITCH_MAX - row as u8;
                    let y = full_rect.top() + (row as f32) * row_h;
                    let black = is_black_key(pitch);

                    let row_rect = Rect::from_min_size(
                        Pos2::new(notes_rect.left(), y),
                        Vec2::new(notes_rect.width(), row_h),
                    );
                    painter.rect_filled(
                        row_rect,
                        CornerRadius::ZERO,
                        if black {
                            FluentPalette::PIANO_ROW_DARK
                        } else {
                            FluentPalette::PIANO_ROW_LIGHT
                        },
                    );
                    painter.line_segment(
                        [Pos2::new(notes_rect.left(), y + row_h), Pos2::new(notes_rect.right(), y + row_h)],
                        Stroke::new(0.5_f32, FluentPalette::PIANO_GRID_SUB),
                    );

                    // Left piano key
                    let key_rect = Rect::from_min_size(
                        Pos2::new(keys_rect.left(), y),
                        Vec2::new(key_w - 1.0, row_h),
                    );
                    let is_pressed = self.auditioning_pitch == Some(pitch);
                    let key_fill = if is_pressed {
                        FluentPalette::ACCENT_PRIMARY
                    } else if black {
                        FluentPalette::PIANO_BLACK_KEY
                    } else {
                        FluentPalette::PIANO_WHITE_KEY
                    };
                    painter.rect_filled(key_rect, CornerRadius::same(1), key_fill);
                    painter.rect_stroke(
                        key_rect,
                        CornerRadius::ZERO,
                        Stroke::new(0.5_f32, FluentPalette::STROKE_SUBTLE),
                        egui::StrokeKind::Inside,
                    );
                    if pitch % 12 == 0 || is_pressed {
                        painter.text(
                            Pos2::new(key_rect.right() - 4.0, key_rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            pitch_name(pitch),
                            FontId::monospace(8.5),
                            if black || is_pressed {
                                Color32::WHITE
                            } else {
                                Color32::from_rgb(30, 30, 32)
                            },
                        );
                    }
                }

                // Vertical beat & quantize grid lines
                let steps_per_beat = (MIDI_PPQ as f32 / grid_step_ticks as f32).max(1.0);
                let total_steps = (total_beats * steps_per_beat).ceil() as usize;
                for s in 0..=total_steps {
                    let tick = (s as i64) * grid_step_ticks;
                    let x = notes_rect.left()
                        + (tick as f32 / MIDI_PPQ as f32) * self.pixels_per_beat;
                    if x > notes_rect.right() {
                        break;
                    }
                    let is_beat = tick % MIDI_PPQ == 0;
                    painter.line_segment(
                        [Pos2::new(x, notes_rect.top()), Pos2::new(x, vel_rect.bottom())],
                        Stroke::new(
                            if is_beat { 1.0_f32 } else { 0.5_f32 },
                            if is_beat {
                                FluentPalette::PIANO_GRID_BEAT
                            } else {
                                FluentPalette::PIANO_GRID_SUB
                            },
                        ),
                    );
                }

                // Draw existing MIDI notes & velocity bars
                let mut hit_rects: Vec<(MidiNote, Rect, Rect)> = Vec::with_capacity(midi_data.notes.len());
                for note in &midi_data.notes {
                    if note.pitch < PITCH_MIN || note.pitch > PITCH_MAX {
                        continue;
                    }
                    let row = (PITCH_MAX - note.pitch) as f32;
                    let x0 = notes_rect.left()
                        + (note.start_tick as f32 / MIDI_PPQ as f32) * self.pixels_per_beat;
                    let w = ((note.duration_tick as f32 / MIDI_PPQ as f32) * self.pixels_per_beat)
                        .max(8.0);
                    let y0 = notes_rect.top() + row * row_h + 1.0;
                    let nrect = Rect::from_min_size(Pos2::new(x0, y0), Vec2::new(w, row_h - 2.0));
                    let is_sel = self.selected_note == Some(note.id);
                    let fill = if is_sel {
                        FluentPalette::ACCENT_LIGHT
                    } else {
                        FluentPalette::CLIP_MIDI_ACCENT
                    };
                    painter.rect_filled(nrect, CornerRadius::same(2), fill);
                    painter.rect_stroke(
                        nrect,
                        CornerRadius::same(2),
                        Stroke::new(1.0_f32, if is_sel { Color32::WHITE } else { FluentPalette::CLIP_MIDI_BG }),
                        egui::StrokeKind::Inside,
                    );

                    // Velocity bar in bottom lane (when Velocity lane active)
                    let v_norm = (note.velocity as f32 / 127.0).clamp(0.05, 1.0);
                    let bar_h = v_norm * (vel_h - 6.0);
                    let vrect = Rect::from_min_max(
                        Pos2::new(x0, vel_rect.bottom() - bar_h),
                        Pos2::new(x0 + 7.0, vel_rect.bottom() - 1.0),
                    );
                    if self.active_lane == PianoRollLane::Velocity {
                        painter.rect_filled(vrect, CornerRadius::same(1), fill);
                    }
                    hit_rects.push((note.clone(), nrect, vrect));
                }

                // Draw CC automation points/bars when a CC lane is active
                if let PianoRollLane::Cc(cc_num) = self.active_lane {
                    let mut cc_pts: Vec<Pos2> = Vec::new();
                    for ev in &midi_data.cc_events {
                        if ev.controller != cc_num {
                            continue;
                        }
                        let cx = notes_rect.left()
                            + (ev.tick as f32 / MIDI_PPQ as f32) * self.pixels_per_beat;
                        let norm = (ev.value as f32 / 127.0).clamp(0.0, 1.0);
                        let cy = vel_rect.bottom() - 3.0 - norm * (vel_h - 6.0);
                        let stem = Rect::from_min_max(
                            Pos2::new(cx - 2.0, cy),
                            Pos2::new(cx + 2.0, vel_rect.bottom() - 1.0),
                        );
                        painter.rect_filled(stem, CornerRadius::same(1), FluentPalette::ACCENT_FILL);
                        painter.circle_filled(Pos2::new(cx, cy), 3.0, FluentPalette::ACCENT_LIGHT);
                        cc_pts.push(Pos2::new(cx, cy));
                    }
                    for pair in cc_pts.windows(2) {
                        painter.line_segment(
                            [pair[0], pair[1]],
                            Stroke::new(1.25_f32, FluentPalette::ACCENT_LIGHT),
                        );
                    }
                }

                // Bottom lane label
                painter.text(
                    Pos2::new(full_rect.left() + 6.0, vel_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    self.active_lane.short_label(),
                    FontId::monospace(9.5),
                    FluentPalette::TEXT_MUTED,
                );

                // Playhead vertical line
                let local_tl_ticks = (snap.sequence.playhead - clip.timeline_start).max(0);
                let local_midi_tick = snap.sequence.tempo_map.timeline_ticks_to_midi_tick(local_tl_ticks);
                let ph_x = notes_rect.left()
                    + (local_midi_tick as f32 / MIDI_PPQ as f32) * self.pixels_per_beat;
                if ph_x >= notes_rect.left() && ph_x <= notes_rect.right() {
                    painter.line_segment(
                        [Pos2::new(ph_x, notes_rect.top()), Pos2::new(ph_x, vel_rect.bottom())],
                        Stroke::new(1.5_f32, FluentPalette::PLAYHEAD_RED),
                    );
                }

                // Pointer interactions: clickable piano audition, draw/move/resize/delete notes, velocity edit
                if let Some(pos) = response.interact_pointer_pos() {
                    // 1. Piano key audition (left keyboard column)
                    if keys_rect.contains(pos) && (response.is_pointer_button_down_on() || response.clicked()) {
                        let row = ((pos.y - keys_rect.top()) / row_h).floor() as i32;
                        let pitch = (PITCH_MAX as i32 - row).clamp(PITCH_MIN as i32, PITCH_MAX as i32) as u8;
                        if self.auditioning_pitch != Some(pitch) {
                            if let Some(prev) = self.auditioning_pitch {
                                let _ = cmd_tx.send(UiCommand::MidiAuditionNoteOff { channel: 0, pitch: prev });
                            }
                            self.auditioning_pitch = Some(pitch);
                            let _ = cmd_tx.send(UiCommand::MidiAuditionNoteOn {
                                channel: 0,
                                pitch,
                                velocity: 108,
                            });
                        }
                    }

                    // 2. Right-click note deletion
                    if response.secondary_clicked() && notes_rect.contains(pos) {
                        if let Some((note, _, _)) = hit_rects.iter().find(|(_, r, _)| r.contains(pos)) {
                            let _ = cmd_tx.send(UiCommand::DeleteMidiNote {
                                clip_id,
                                note_id: note.id,
                            });
                            if self.selected_note == Some(note.id) {
                                self.selected_note = None;
                            }
                        }
                    }

                    // 3. Bottom lane editing (Velocity bars or MIDI CC automation)
                    if vel_rect.contains(pos) {
                        match self.active_lane {
                            PianoRollLane::Velocity => {
                                if response.clicked() || response.dragged() {
                                    if let Some((note, _, _)) = hit_rects.iter().min_by(|(_, _, ra), (_, _, rb)| {
                                        (ra.center().x - pos.x)
                                            .abs()
                                            .partial_cmp(&(rb.center().x - pos.x).abs())
                                            .unwrap_or(std::cmp::Ordering::Equal)
                                    }) {
                                        let dist = (note.start_tick as f32 / MIDI_PPQ as f32)
                                            * self.pixels_per_beat
                                            + notes_rect.left()
                                            - pos.x;
                                        if dist.abs() <= 20.0 {
                                            let ratio = ((vel_rect.bottom() - pos.y) / (vel_h - 4.0))
                                                .clamp(0.05, 1.0);
                                            let new_vel =
                                                (ratio * 127.0).round().clamp(1.0, 127.0) as u8;
                                            if new_vel != note.velocity {
                                                let _ = cmd_tx.send(UiCommand::MoveResizeMidiNote {
                                                    clip_id,
                                                    note_id: note.id,
                                                    start_tick: note.start_tick,
                                                    duration_tick: note.duration_tick,
                                                    pitch: note.pitch,
                                                    velocity: new_vel,
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                            PianoRollLane::Cc(cc_num) => {
                                let raw_beats = ((pos.x - notes_rect.left()) / self.pixels_per_beat).max(0.0);
                                let raw_tick = (raw_beats * MIDI_PPQ as f32).round() as i64;
                                let snapped_tick =
                                    ((raw_tick + grid_step_ticks / 2) / grid_step_ticks) * grid_step_ticks;
                                if response.secondary_clicked() {
                                    let _ = cmd_tx.send(UiCommand::DeleteMidiCcEvent {
                                        clip_id,
                                        controller: cc_num,
                                        tick: snapped_tick,
                                    });
                                } else if response.clicked() || response.dragged() {
                                    let ratio = ((vel_rect.bottom() - pos.y) / (vel_h - 4.0))
                                        .clamp(0.0, 1.0);
                                    let val = (ratio * 127.0).round().clamp(0.0, 127.0) as u8;
                                    let _ = cmd_tx.send(UiCommand::UpsertMidiCcEvent {
                                        clip_id,
                                        controller: cc_num,
                                        tick: snapped_tick,
                                        value: val,
                                    });
                                }
                            }
                        }
                    }

                    // 4. Note drag start (Move or ResizeRight)
                    if response.drag_started() && notes_rect.contains(pos) {
                        if let Some((note, rect, _)) = hit_rects.iter().find(|(_, r, _)| r.contains(pos)) {
                            self.selected_note = Some(note.id);
                            let mode = if pos.x >= rect.right() - 7.0 {
                                DragMode::ResizeRight
                            } else {
                                DragMode::Move
                            };
                            self.dragging_note = Some((
                                note.id,
                                mode,
                                note.start_tick,
                                note.duration_tick,
                                note.pitch,
                                note.velocity,
                            ));
                        }
                    }

                    // 5. Left-click on empty grid draws a new note snapped to quantize grid
                    if response.clicked() && notes_rect.contains(pos) {
                        if let Some((note, _, _)) = hit_rects.iter().find(|(_, r, _)| r.contains(pos)) {
                            self.selected_note = Some(note.id);
                            let _ = cmd_tx.send(UiCommand::MidiAuditionNoteOn {
                                channel: note.channel,
                                pitch: note.pitch,
                                velocity: note.velocity,
                            });
                        } else {
                            let raw_tick = (((pos.x - notes_rect.left()) / self.pixels_per_beat)
                                * MIDI_PPQ as f32)
                                .max(0.0) as i64;
                            let snapped_tick = (raw_tick / grid_step_ticks) * grid_step_ticks;
                            let row = ((pos.y - notes_rect.top()) / row_h).floor() as i32;
                            let pitch = (PITCH_MAX as i32 - row)
                                .clamp(PITCH_MIN as i32, PITCH_MAX as i32) as u8;
                            let new_note = MidiNote::new(snapped_tick, grid_step_ticks, pitch, 100, 0);
                            self.selected_note = Some(new_note.id);
                            let _ = cmd_tx.send(UiCommand::AddMidiNote {
                                clip_id,
                                note: new_note,
                            });
                            let _ = cmd_tx.send(UiCommand::MidiAuditionNoteOn {
                                channel: 0,
                                pitch,
                                velocity: 100,
                            });
                        }
                    }

                    // 6. Drag commit on release
                    if response.drag_stopped() {
                        if let Some((nid, mode, orig_start, orig_dur, orig_pitch, orig_vel)) =
                            self.dragging_note.take()
                        {
                            let raw_tick = (((pos.x - notes_rect.left()) / self.pixels_per_beat)
                                * MIDI_PPQ as f32)
                                .max(0.0) as i64;
                            let snapped_tick = ((raw_tick as f64 / grid_step_ticks as f64).round()
                                as i64)
                                .max(0)
                                * grid_step_ticks;
                            let (new_start, new_dur, new_pitch) = match mode {
                                DragMode::Move => {
                                    let row = ((pos.y - notes_rect.top()) / row_h).floor() as i32;
                                    let p = (PITCH_MAX as i32 - row)
                                        .clamp(PITCH_MIN as i32, PITCH_MAX as i32) as u8;
                                    (snapped_tick, orig_dur, p)
                                }
                                DragMode::ResizeRight => {
                                    let dur = (snapped_tick - orig_start).max(grid_step_ticks);
                                    (orig_start, dur, orig_pitch)
                                }
                            };
                            let _ = cmd_tx.send(UiCommand::MoveResizeMidiNote {
                                clip_id,
                                note_id: nid,
                                start_tick: new_start,
                                duration_tick: new_dur,
                                pitch: new_pitch,
                                velocity: orig_vel,
                            });
                        }
                    }
                }

                // Release piano audition key when mouse button is up
                if !response.is_pointer_button_down_on() {
                    if let Some(pitch) = self.auditioning_pitch.take() {
                        let _ = cmd_tx.send(UiCommand::MidiAuditionNoteOff { channel: 0, pitch });
                    }
                }
            });
    }
}
