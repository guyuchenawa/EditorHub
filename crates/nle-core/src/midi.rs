//! MIDI domain structures (960 PPQ), Tempo Map, Quantization grids, and Undoable MIDI Commands.
//!
//! Strictly pure Rust with zero GPU, UI, FFI, audio, or network dependencies.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::commands::{CoreError, EditCommand};
use crate::model::{Clip, ClipId, ClipKind, Project, Track, TrackId, TrackKind};
use crate::time::{TimeTicks, TICKS_PER_SECOND};

pub const MIDI_PPQ: i64 = 960;

pub type MidiNoteId = Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiNote {
    pub id: MidiNoteId,
    pub start_tick: i64,
    pub duration_tick: i64,
    pub pitch: u8,
    pub velocity: u8,
    pub channel: u8,
}

impl MidiNote {
    pub fn new(start_tick: i64, duration_tick: i64, pitch: u8, velocity: u8, channel: u8) -> Self {
        Self {
            id: Uuid::new_v4(),
            start_tick: start_tick.max(0),
            duration_tick: duration_tick.max(1),
            pitch: pitch.min(127),
            velocity: velocity.clamp(1, 127),
            channel: channel & 0x0F,
        }
    }

    pub fn end_tick(&self) -> i64 {
        self.start_tick + self.duration_tick
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiCcEvent {
    pub tick: i64,
    pub controller: u8,
    pub value: u8,
    pub channel: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiPitchBendEvent {
    pub tick: i64,
    pub value: i16,
    pub channel: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MidiQuantizeGrid {
    Quarter,
    Eighth,
    #[default]
    Sixteenth,
    ThirtySecond,
    TripletEighth,
    TripletSixteenth,
}

impl MidiQuantizeGrid {
    pub fn ticks(self) -> i64 {
        match self {
            Self::Quarter => MIDI_PPQ,
            Self::Eighth => MIDI_PPQ / 2,
            Self::Sixteenth => MIDI_PPQ / 4,
            Self::ThirtySecond => MIDI_PPQ / 8,
            Self::TripletEighth => MIDI_PPQ / 3,
            Self::TripletSixteenth => MIDI_PPQ / 6,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Quarter => "1/4",
            Self::Eighth => "1/8",
            Self::Sixteenth => "1/16",
            Self::ThirtySecond => "1/32",
            Self::TripletEighth => "1/8T",
            Self::TripletSixteenth => "1/16T",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MidiInstrumentSource {
    PolySynth { waveform: u32 },
    SoundFont { path: String, preset: u32 },
    Vst3Instrument { plugin_path: String, name: String },
}

impl Default for MidiInstrumentSource {
    fn default() -> Self {
        Self::PolySynth { waveform: 1 } // Saw
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MidiClipData {
    #[serde(default)]
    pub notes: Vec<MidiNote>,
    #[serde(default)]
    pub cc_events: Vec<MidiCcEvent>,
    #[serde(default)]
    pub pitch_bends: Vec<MidiPitchBendEvent>,
    #[serde(default)]
    pub instrument: MidiInstrumentSource,
    #[serde(default)]
    pub midi_input_device: Option<u32>,
}

impl Default for MidiClipData {
    fn default() -> Self {
        Self {
            notes: vec![
                MidiNote::new(0, MIDI_PPQ, 60, 100, 0),
                MidiNote::new(MIDI_PPQ, MIDI_PPQ, 64, 96, 0),
                MidiNote::new(MIDI_PPQ * 2, MIDI_PPQ, 67, 104, 0),
                MidiNote::new(MIDI_PPQ * 3, MIDI_PPQ, 72, 110, 0),
            ],
            cc_events: Vec::new(),
            pitch_bends: Vec::new(),
            instrument: MidiInstrumentSource::default(),
            midi_input_device: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TempoChange {
    pub tick: i64,
    pub bpm: f64,
    pub numerator: u32,
    pub denominator: u32,
}

impl Default for TempoChange {
    fn default() -> Self {
        Self {
            tick: 0,
            bpm: 120.0,
            numerator: 4,
            denominator: 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TempoMap {
    pub changes: Vec<TempoChange>,
    #[serde(default)]
    pub metronome_enabled: bool,
}

impl Default for TempoMap {
    fn default() -> Self {
        Self {
            changes: vec![TempoChange::default()],
            metronome_enabled: false,
        }
    }
}

impl TempoMap {
    pub fn primary_bpm(&self) -> f64 {
        self.changes.first().map(|c| c.bpm).unwrap_or(120.0)
    }

    pub fn primary_time_signature(&self) -> (u32, u32) {
        self.changes
            .first()
            .map(|c| (c.numerator.max(1), c.denominator.max(1)))
            .unwrap_or((4, 4))
    }

    pub fn set_primary_tempo(&mut self, bpm: f64, numerator: u32, denominator: u32) {
        let clamped_bpm = if bpm.is_finite() {
            bpm.clamp(20.0, 400.0)
        } else {
            120.0
        };
        let num = numerator.clamp(1, 32);
        let den = match denominator {
            2 | 4 | 8 | 16 => denominator,
            _ => 4,
        };
        if let Some(first) = self.changes.first_mut() {
            first.bpm = clamped_bpm;
            first.numerator = num;
            first.denominator = den;
        } else {
            self.changes.push(TempoChange {
                tick: 0,
                bpm: clamped_bpm,
                numerator: num,
                denominator: den,
            });
        }
    }

    pub fn midi_tick_to_seconds(&self, midi_tick: i64) -> f64 {
        let bpm = self.primary_bpm();
        if self.changes.len() <= 1 || midi_tick <= 0 {
            return (midi_tick as f64 / MIDI_PPQ as f64) * (60.0 / bpm);
        }
        let mut seconds = 0.0_f64;
        let mut prev_tick = 0_i64;
        let mut cur_bpm = bpm;
        for c in &self.changes {
            if c.tick >= midi_tick {
                break;
            }
            if c.tick > prev_tick {
                seconds += ((c.tick - prev_tick) as f64 / MIDI_PPQ as f64) * (60.0 / cur_bpm);
                prev_tick = c.tick;
            }
            cur_bpm = c.bpm.clamp(20.0, 400.0);
        }
        if midi_tick > prev_tick {
            seconds += ((midi_tick - prev_tick) as f64 / MIDI_PPQ as f64) * (60.0 / cur_bpm);
        }
        seconds
    }

    pub fn midi_tick_to_timeline_ticks(&self, midi_tick: i64) -> TimeTicks {
        (self.midi_tick_to_seconds(midi_tick) * TICKS_PER_SECOND as f64).round() as TimeTicks
    }

    pub fn timeline_ticks_to_midi_tick(&self, tl_ticks: TimeTicks) -> i64 {
        let sec = tl_ticks as f64 / TICKS_PER_SECOND as f64;
        let bpm = self.primary_bpm();
        (sec * (bpm / 60.0) * MIDI_PPQ as f64).round() as i64
    }
}

/* ==================== Undoable MIDI & Track Commands ==================== */

pub struct AddTrackCommand {
    track: Track,
}

impl AddTrackCommand {
    pub fn new(name: impl Into<String>, kind: TrackKind) -> Self {
        Self {
            track: Track::new(name, kind),
        }
    }

    pub fn track_id(&self) -> TrackId {
        self.track.id
    }
}

impl EditCommand for AddTrackCommand {
    fn description(&self) -> &str {
        "Add Track"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        project.active_sequence_mut().tracks.push(self.track.clone());
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        project
            .active_sequence_mut()
            .tracks
            .retain(|t| t.id != self.track.id);
        Ok(())
    }
}

pub struct AddMidiNoteCommand {
    clip_id: ClipId,
    note: MidiNote,
}

impl AddMidiNoteCommand {
    pub fn new(clip_id: ClipId, note: MidiNote) -> Self {
        Self { clip_id, note }
    }

    pub fn note_id(&self) -> MidiNoteId {
        self.note.id
    }
}

impl EditCommand for AddMidiNoteCommand {
    fn description(&self) -> &str {
        "Add MIDI Note"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        let ClipKind::Midi(ref mut midi) = clip.kind else {
            return Err(CoreError::UntrimmableClip(self.clip_id));
        };
        midi.notes.push(self.note.clone());
        midi.notes.sort_by_key(|n| (n.start_tick, n.pitch));
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if let ClipKind::Midi(ref mut midi) = clip.kind {
            midi.notes.retain(|n| n.id != self.note.id);
        }
        Ok(())
    }
}

pub struct MoveResizeMidiNoteCommand {
    clip_id: ClipId,
    note_id: MidiNoteId,
    new_start_tick: i64,
    new_duration_tick: i64,
    new_pitch: u8,
    new_velocity: u8,
    prev_state: Option<(i64, i64, u8, u8)>,
}

impl MoveResizeMidiNoteCommand {
    pub fn new(
        clip_id: ClipId,
        note_id: MidiNoteId,
        new_start_tick: i64,
        new_duration_tick: i64,
        new_pitch: u8,
        new_velocity: u8,
    ) -> Self {
        Self {
            clip_id,
            note_id,
            new_start_tick: new_start_tick.max(0),
            new_duration_tick: new_duration_tick.max(1),
            new_pitch: new_pitch.min(127),
            new_velocity: new_velocity.clamp(1, 127),
            prev_state: None,
        }
    }
}

impl EditCommand for MoveResizeMidiNoteCommand {
    fn description(&self) -> &str {
        "Edit MIDI Note"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        let ClipKind::Midi(ref mut midi) = clip.kind else {
            return Err(CoreError::UntrimmableClip(self.clip_id));
        };
        let note = midi
            .notes
            .iter_mut()
            .find(|n| n.id == self.note_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        self.prev_state = Some((note.start_tick, note.duration_tick, note.pitch, note.velocity));
        note.start_tick = self.new_start_tick;
        note.duration_tick = self.new_duration_tick;
        note.pitch = self.new_pitch;
        note.velocity = self.new_velocity;
        midi.notes.sort_by_key(|n| (n.start_tick, n.pitch));
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some((st, dur, pitch, vel)) = self.prev_state else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if let ClipKind::Midi(ref mut midi) = clip.kind {
            if let Some(note) = midi.notes.iter_mut().find(|n| n.id == self.note_id) {
                note.start_tick = st;
                note.duration_tick = dur;
                note.pitch = pitch;
                note.velocity = vel;
            }
            midi.notes.sort_by_key(|n| (n.start_tick, n.pitch));
        }
        Ok(())
    }
}

pub struct DeleteMidiNoteCommand {
    clip_id: ClipId,
    note_id: MidiNoteId,
    removed: Option<MidiNote>,
}

impl DeleteMidiNoteCommand {
    pub fn new(clip_id: ClipId, note_id: MidiNoteId) -> Self {
        Self {
            clip_id,
            note_id,
            removed: None,
        }
    }
}

impl EditCommand for DeleteMidiNoteCommand {
    fn description(&self) -> &str {
        "Delete MIDI Note"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        let ClipKind::Midi(ref mut midi) = clip.kind else {
            return Err(CoreError::UntrimmableClip(self.clip_id));
        };
        let pos = midi
            .notes
            .iter()
            .position(|n| n.id == self.note_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        self.removed = Some(midi.notes.remove(pos));
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(note) = self.removed.clone() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if let ClipKind::Midi(ref mut midi) = clip.kind {
            midi.notes.push(note);
            midi.notes.sort_by_key(|n| (n.start_tick, n.pitch));
        }
        Ok(())
    }
}

pub struct QuantizeMidiClipCommand {
    clip_id: ClipId,
    grid: MidiQuantizeGrid,
    strength: f32,
    prev_notes: Option<Vec<MidiNote>>,
}

impl QuantizeMidiClipCommand {
    pub fn new(clip_id: ClipId, grid: MidiQuantizeGrid, strength: f32) -> Self {
        Self {
            clip_id,
            grid,
            strength: strength.clamp(0.0, 1.0),
            prev_notes: None,
        }
    }
}

impl EditCommand for QuantizeMidiClipCommand {
    fn description(&self) -> &str {
        "Quantize MIDI Clip"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        let ClipKind::Midi(ref mut midi) = clip.kind else {
            return Err(CoreError::UntrimmableClip(self.clip_id));
        };
        self.prev_notes = Some(midi.notes.clone());
        let g = self.grid.ticks() as f64;
        let s = self.strength as f64;
        for n in &mut midi.notes {
            let orig = n.start_tick.max(0) as f64;
            let snapped = (orig / g).round() * g;
            n.start_tick = (orig + (snapped - orig) * s).round().max(0.0) as i64;
        }
        midi.notes.sort_by_key(|n| (n.start_tick, n.pitch));
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(prev) = self.prev_notes.clone() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if let ClipKind::Midi(ref mut midi) = clip.kind {
            midi.notes = prev;
        }
        Ok(())
    }
}

pub struct ImportMidiFileCommand {
    track_id: TrackId,
    clip: Clip,
    imported_tempos: Vec<TempoChange>,
    prev_tempos: Option<Vec<TempoChange>>,
}

impl ImportMidiFileCommand {
    pub fn new(
        track_id: TrackId,
        name: impl Into<String>,
        timeline_start: TimeTicks,
        duration: TimeTicks,
        midi_data: MidiClipData,
        imported_tempos: Vec<TempoChange>,
    ) -> Self {
        Self {
            track_id,
            clip: Clip::new_midi(name, timeline_start, duration, midi_data),
            imported_tempos,
            prev_tempos: None,
        }
    }

    pub fn clip_id(&self) -> ClipId {
        self.clip.id
    }
}

impl EditCommand for ImportMidiFileCommand {
    fn description(&self) -> &str {
        "Import MIDI File"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        if !self.imported_tempos.is_empty() {
            self.prev_tempos = Some(seq.tempo_map.changes.clone());
            seq.tempo_map.changes = self.imported_tempos.clone();
        }
        let track = seq
            .track_mut(self.track_id)
            .ok_or(CoreError::TrackNotFound(self.track_id))?;
        track.clips.push(self.clip.clone());
        track.sort_clips();
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let seq = project.active_sequence_mut();
        if let Some(prev) = self.prev_tempos.take() {
            seq.tempo_map.changes = prev;
        }
        if let Some(track) = seq.track_mut(self.track_id) {
            track.clips.retain(|c| c.id != self.clip.id);
        }
        Ok(())
    }
}

/// Inserts or updates a MIDI CC event (snapping/replacing within `±60` ticks on the same controller & channel).
pub struct UpsertMidiCcEventCommand {
    clip_id: ClipId,
    event: MidiCcEvent,
    prev_events: Option<Vec<MidiCcEvent>>,
}

impl UpsertMidiCcEventCommand {
    pub fn new(clip_id: ClipId, event: MidiCcEvent) -> Self {
        Self {
            clip_id,
            event: MidiCcEvent {
                tick: event.tick.max(0),
                controller: event.controller.min(127),
                value: event.value.min(127),
                channel: event.channel & 0x0F,
            },
            prev_events: None,
        }
    }
}

impl EditCommand for UpsertMidiCcEventCommand {
    fn description(&self) -> &str {
        "Edit MIDI CC Automation"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        let ClipKind::Midi(ref mut midi) = clip.kind else {
            return Err(CoreError::UntrimmableClip(self.clip_id));
        };
        self.prev_events = Some(midi.cc_events.clone());
        if let Some(existing) = midi.cc_events.iter_mut().find(|e| {
            e.controller == self.event.controller
                && e.channel == self.event.channel
                && (e.tick - self.event.tick).abs() <= 60
        }) {
            existing.tick = self.event.tick;
            existing.value = self.event.value;
        } else {
            midi.cc_events.push(self.event);
        }
        midi.cc_events.sort_by_key(|e| (e.tick, e.controller));
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(prev) = self.prev_events.clone() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if let ClipKind::Midi(ref mut midi) = clip.kind {
            midi.cc_events = prev;
        }
        Ok(())
    }
}

/// Removes the nearest MIDI CC event matching controller & tick within `±120` ticks.
pub struct DeleteMidiCcEventCommand {
    clip_id: ClipId,
    controller: u8,
    tick: i64,
    prev_events: Option<Vec<MidiCcEvent>>,
}

impl DeleteMidiCcEventCommand {
    pub fn new(clip_id: ClipId, controller: u8, tick: i64) -> Self {
        Self {
            clip_id,
            controller: controller.min(127),
            tick: tick.max(0),
            prev_events: None,
        }
    }
}

impl EditCommand for DeleteMidiCcEventCommand {
    fn description(&self) -> &str {
        "Delete MIDI CC Automation"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        let ClipKind::Midi(ref mut midi) = clip.kind else {
            return Err(CoreError::UntrimmableClip(self.clip_id));
        };
        self.prev_events = Some(midi.cc_events.clone());
        let mut best_idx: Option<usize> = None;
        let mut best_dist: i64 = 121;
        for (idx, ev) in midi.cc_events.iter().enumerate() {
            if ev.controller == self.controller {
                let d = (ev.tick - self.tick).abs();
                if d < best_dist {
                    best_dist = d;
                    best_idx = Some(idx);
                }
            }
        }
        if let Some(idx) = best_idx {
            midi.cc_events.remove(idx);
        }
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let Some(prev) = self.prev_events.clone() else {
            return Err(CoreError::ClipNotFound(self.clip_id));
        };
        let (_, clip) = project
            .active_sequence_mut()
            .find_clip_mut(self.clip_id)
            .ok_or(CoreError::ClipNotFound(self.clip_id))?;
        if let ClipKind::Midi(ref mut midi) = clip.kind {
            midi.cc_events = prev;
        }
        Ok(())
    }
}
