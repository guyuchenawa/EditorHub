use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::commands::{CoreError, EditCommand};
use crate::model::Project;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ParamEqFilterKind {
    #[default]
    Peak,
    LowShelf,
    HighShelf,
    HighPass,
    LowPass,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamEqBandConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub filter_type: ParamEqFilterKind,
    #[serde(default = "default_freq")]
    pub freq_hz: f32,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default = "default_q")]
    pub q: f32,
}

fn default_freq() -> f32 {
    1000.0
}
fn default_q() -> f32 {
    1.0
}

impl Default for ParamEqBandConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            filter_type: ParamEqFilterKind::Peak,
            freq_hz: 1000.0,
            gain_db: 0.0,
            q: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioProRackState {
    #[serde(default = "default_eq_bands")]
    pub eq_bands: [ParamEqBandConfig; 8],
    #[serde(default)]
    pub comp_enabled: bool,
    #[serde(default = "default_comp_thresh")]
    pub comp_threshold_db: f32,
    #[serde(default = "default_comp_ratio")]
    pub comp_ratio: f32,
    #[serde(default = "default_comp_attack")]
    pub comp_attack_ms: f32,
    #[serde(default = "default_comp_release")]
    pub comp_release_ms: f32,
    #[serde(default)]
    pub comp_makeup_db: f32,
    #[serde(default)]
    pub limiter_enabled: bool,
    #[serde(default = "default_lim_ceil")]
    pub limiter_ceiling_db: f32,
    #[serde(default)]
    pub deesser_enabled: bool,
    #[serde(default = "default_deess_freq")]
    pub deesser_freq_hz: f32,
    #[serde(default = "default_deess_thresh")]
    pub deesser_threshold_db: f32,
    #[serde(default = "default_deess_amt")]
    pub deesser_amount: f32,
    #[serde(default)]
    pub reverb_enabled: bool,
    #[serde(default = "default_half")]
    pub reverb_room_size: f32,
    #[serde(default = "default_half")]
    pub reverb_damping: f32,
    #[serde(default = "default_mix")]
    pub reverb_mix: f32,
    #[serde(default)]
    pub delay_enabled: bool,
    #[serde(default = "default_delay_ms")]
    pub delay_time_ms: f32,
    #[serde(default = "default_delay_fb")]
    pub delay_feedback: f32,
    #[serde(default = "default_mix")]
    pub delay_mix: f32,
}

fn default_eq_bands() -> [ParamEqBandConfig; 8] {
    let freqs = [60.0, 140.0, 350.0, 800.0, 1800.0, 4000.0, 8000.0, 14000.0];
    std::array::from_fn(|i| ParamEqBandConfig {
        enabled: i == 0 || i == 7,
        filter_type: if i == 0 {
            ParamEqFilterKind::HighPass
        } else if i == 7 {
            ParamEqFilterKind::HighShelf
        } else {
            ParamEqFilterKind::Peak
        },
        freq_hz: freqs[i],
        gain_db: 0.0,
        q: 1.0,
    })
}
fn default_comp_thresh() -> f32 { -16.0 }
fn default_comp_ratio() -> f32 { 3.0 }
fn default_comp_attack() -> f32 { 10.0 }
fn default_comp_release() -> f32 { 100.0 }
fn default_lim_ceil() -> f32 { -1.0 }
fn default_deess_freq() -> f32 { 6500.0 }
fn default_deess_thresh() -> f32 { -20.0 }
fn default_deess_amt() -> f32 { 0.45 }
fn default_half() -> f32 { 0.45 }
fn default_mix() -> f32 { 0.15 }
fn default_delay_ms() -> f32 { 240.0 }
fn default_delay_fb() -> f32 { 0.25 }

impl Default for AudioProRackState {
    fn default() -> Self {
        Self {
            eq_bands: default_eq_bands(),
            comp_enabled: false,
            comp_threshold_db: -16.0,
            comp_ratio: 3.0,
            comp_attack_ms: 10.0,
            comp_release_ms: 100.0,
            comp_makeup_db: 0.0,
            limiter_enabled: true,
            limiter_ceiling_db: -1.0,
            deesser_enabled: false,
            deesser_freq_hz: 6500.0,
            deesser_threshold_db: -20.0,
            deesser_amount: 0.45,
            reverb_enabled: false,
            reverb_room_size: 0.45,
            reverb_damping: 0.45,
            reverb_mix: 0.15,
            delay_enabled: false,
            delay_time_ms: 240.0,
            delay_feedback: 0.25,
            delay_mix: 0.15,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutomationPoint {
    pub time_sec: f64,
    pub value: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TrackAutomationLanes {
    #[serde(default)]
    pub expanded: bool,
    #[serde(default)]
    pub volume_db: Vec<AutomationPoint>,
    #[serde(default)]
    pub pan: Vec<AutomationPoint>,
}

impl TrackAutomationLanes {
    pub fn evaluate_volume_db(&self, time_sec: f64) -> f32 {
        eval_points(&self.volume_db, time_sec, 0.0)
    }

    pub fn evaluate_pan(&self, time_sec: f64) -> f32 {
        eval_points(&self.pan, time_sec, 0.0)
    }
}

fn eval_points(pts: &[AutomationPoint], t: f64, fallback: f32) -> f32 {
    if pts.is_empty() {
        return fallback;
    }
    if t <= pts[0].time_sec {
        return pts[0].value;
    }
    if t >= pts[pts.len() - 1].time_sec {
        return pts[pts.len() - 1].value;
    }
    for w in pts.windows(2) {
        if t >= w[0].time_sec && t <= w[1].time_sec {
            let span = (w[1].time_sec - w[0].time_sec).max(1e-9);
            let u = ((t - w[0].time_sec) / span) as f32;
            return w[0].value + (w[1].value - w[0].value) * u;
        }
    }
    fallback
}

/// Generates smooth ducking automation points on a target BGM track from voice clip intervals.
pub fn generate_auto_ducking_points(
    voice_intervals_sec: &[(f64, f64)],
    duck_db: f32,
    attack_sec: f64,
    release_sec: f64,
) -> Vec<AutomationPoint> {
    let mut pts = Vec::new();
    let att = attack_sec.clamp(0.02, 1.0);
    let rel = release_sec.clamp(0.05, 2.0);
    let duck = duck_db.clamp(-36.0, 0.0);
    for &(s, e) in voice_intervals_sec {
        if e <= s {
            continue;
        }
        pts.push(AutomationPoint { time_sec: (s - att).max(0.0), value: 0.0 });
        pts.push(AutomationPoint { time_sec: s, value: duck });
        pts.push(AutomationPoint { time_sec: e, value: duck });
        pts.push(AutomationPoint { time_sec: e + rel, value: 0.0 });
    }
    pts.sort_by(|a, b| a.time_sec.total_cmp(&b.time_sec));
    pts
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LoudnessTarget {
    #[default]
    YouTubeMinus14,
    PodcastMinus16,
    BroadcastMinus23,
}

impl LoudnessTarget {
    pub fn lufs(self) -> f32 {
        match self {
            Self::YouTubeMinus14 => -14.0,
            Self::PodcastMinus16 => -16.0,
            Self::BroadcastMinus23 => -23.0,
        }
    }
}

#[derive(Debug)]
pub struct SetAudioProRackCommand {
    pub track_id: Uuid,
    pub next: AudioProRackState,
    prev: Option<AudioProRackState>,
}

impl SetAudioProRackCommand {
    pub fn new(track_id: Uuid, next: AudioProRackState) -> Self {
        Self {
            track_id,
            next,
            prev: None,
        }
    }
}

impl EditCommand for SetAudioProRackCommand {
    fn description(&self) -> &str {
        "Set Audio Pro Rack"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let track = project
            .active_sequence_mut()
            .tracks
            .iter_mut()
            .find(|t| t.id == self.track_id)
            .ok_or(CoreError::TrackNotFound(self.track_id))?;
        self.prev = Some(track.pro_rack.clone());
        track.pro_rack = self.next.clone();
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev.take() {
            if let Some(t) = project
                .active_sequence_mut()
                .tracks
                .iter_mut()
                .find(|t| t.id == self.track_id)
            {
                t.pro_rack = prev;
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct ApplyAutoDuckingCommand {
    pub target_track_id: Uuid,
    pub points: Vec<AutomationPoint>,
    prev_points: Option<Vec<AutomationPoint>>,
}

impl ApplyAutoDuckingCommand {
    pub fn new(target_track_id: Uuid, points: Vec<AutomationPoint>) -> Self {
        Self {
            target_track_id,
            points,
            prev_points: None,
        }
    }
}

impl EditCommand for ApplyAutoDuckingCommand {
    fn description(&self) -> &str {
        "Apply Auto-Ducking"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let track = project
            .active_sequence_mut()
            .tracks
            .iter_mut()
            .find(|t| t.id == self.target_track_id)
            .ok_or(CoreError::TrackNotFound(self.target_track_id))?;
        self.prev_points = Some(track.automation.volume_db.clone());
        track.automation.volume_db = self.points.clone();
        track.automation.expanded = true;
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.prev_points.take() {
            if let Some(t) = project
                .active_sequence_mut()
                .tracks
                .iter_mut()
                .find(|t| t.id == self.target_track_id)
            {
                t.automation.volume_db = prev;
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct ToggleTrackRecordArmCommand {
    pub track_id: Uuid,
}

impl EditCommand for ToggleTrackRecordArmCommand {
    fn description(&self) -> &str {
        "Toggle Track Record Arm"
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let track = project
            .active_sequence_mut()
            .tracks
            .iter_mut()
            .find(|t| t.id == self.track_id)
            .ok_or(CoreError::TrackNotFound(self.track_id))?;
        track.record_armed = !track.record_armed;
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        self.execute(project)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::UndoStack;
    use crate::model::TrackKind;

    #[test]
    fn audio_pro_rack_auto_ducking_and_record_arm_undo_redo() {
        let mut proj = Project::new("Audio Pro Test");
        let aid = proj
            .active_sequence()
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap()
            .id;

        let mut stack = UndoStack::default();
        let mut rack = AudioProRackState::default();
        rack.comp_enabled = true;
        rack.comp_threshold_db = -20.0;
        stack
            .execute(&mut proj, Box::new(SetAudioProRackCommand::new(aid, rack.clone())))
            .unwrap();
        assert!(proj.active_sequence().tracks.iter().find(|t| t.id == aid).unwrap().pro_rack.comp_enabled);

        let pts = generate_auto_ducking_points(&[(1.0, 3.0)], -12.0, 0.1, 0.3);
        assert_eq!(pts.len(), 4);
        stack
            .execute(&mut proj, Box::new(ApplyAutoDuckingCommand::new(aid, pts)))
            .unwrap();
        let tr = proj.active_sequence().tracks.iter().find(|t| t.id == aid).unwrap();
        assert!((tr.automation.evaluate_volume_db(2.0) - (-12.0)).abs() < 1e-4);
        stack.undo(&mut proj).unwrap();
        let tr2 = proj.active_sequence().tracks.iter().find(|t| t.id == aid).unwrap();
        assert!((tr2.automation.evaluate_volume_db(2.0) - 0.0).abs() < 1e-4);

        stack
            .execute(&mut proj, Box::new(ToggleTrackRecordArmCommand { track_id: aid }))
            .unwrap();
        assert!(proj.active_sequence().tracks.iter().find(|t| t.id == aid).unwrap().record_armed);
    }
}
