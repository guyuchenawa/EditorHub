//! Pure-Rust Adobe Creative Suite neutral interchange structures and undoable commands
//! (PS `.psd`, PR FCP7 `.xml` / `.edl` / `.prproj`, AU `.sesx`, ME `.epr`).
//!
//! Strictly pure Rust with zero GPU, UI, FFI, media, or network dependencies.

use serde::{Deserialize, Serialize};

use crate::commands::{CoreError, EditCommand};
use crate::encoder::EncoderPreset;
use crate::model::{
    Clip, ClipKind, InterpolationMode, Keyframe, KeyframeTrack, Project, Sequence, Track,
    TrackKind,
};
use crate::time::{FrameRate, TimeTicks, TICKS_PER_SECOND};

/// Compatibility & diagnostic report returned by every Adobe import/export operation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InteropReport {
    pub format: String,
    pub direction: String,
    pub ok: bool,
    pub summary: String,
    pub warnings: Vec<String>,
}

impl InteropReport {
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InteropKeyframe {
    pub time_ticks: TimeTicks,
    pub value: f64,
}

impl Default for InteropKeyframe {
    fn default() -> Self {
        Self {
            time_ticks: 0,
            value: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InteropClip {
    pub name: String,
    pub media_path: String,
    pub start_ticks: TimeTicks,
    pub duration_ticks: TimeTicks,
    pub source_in_ticks: TimeTicks,
    pub opacity: f64,
    pub pos_x: f64,
    pub pos_y: f64,
    pub scale_x: f64,
    pub scale_y: f64,
    pub rotation_deg: f64,
    pub opacity_keyframes: Vec<InteropKeyframe>,
    pub transition_in_ticks: TimeTicks,
    pub transition_out_ticks: TimeTicks,
}

impl Default for InteropClip {
    fn default() -> Self {
        Self {
            name: String::new(),
            media_path: String::new(),
            start_ticks: 0,
            duration_ticks: 0,
            source_in_ticks: 0,
            opacity: 1.0,
            pos_x: 0.0,
            pos_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_deg: 0.0,
            opacity_keyframes: Vec::new(),
            transition_in_ticks: 0,
            transition_out_ticks: 0,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InteropTrack {
    pub name: String,
    pub kind: String,
    pub muted: bool,
    pub locked: bool,
    pub clips: Vec<InteropClip>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InteropMarker {
    pub name: String,
    pub comment: String,
    pub time_ticks: TimeTicks,
    pub duration_ticks: TimeTicks,
}

/// Neutral timeline exchange payload matching the C++20 `nle::interop::InteropTimeline` JSON schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InteropTimeline {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub ntsc: bool,
    pub tracks: Vec<InteropTrack>,
    pub markers: Vec<InteropMarker>,
}

impl Default for InteropTimeline {
    fn default() -> Self {
        Self {
            name: "Imported Sequence".to_string(),
            width: 1920,
            height: 1080,
            fps_num: 30,
            fps_den: 1,
            ntsc: false,
            tracks: Vec::new(),
            markers: Vec::new(),
        }
    }
}

impl InteropTimeline {
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Exports an EditorHub `Sequence` into neutral `InteropTimeline` for FCP7 XML or EDL.
    pub fn from_sequence(seq: &Sequence) -> Self {
        let mut tracks = Vec::with_capacity(seq.tracks.len());
        for tr in &seq.tracks {
            if tr.kind == TrackKind::Midi {
                continue;
            }
            let kind = match tr.kind {
                TrackKind::Video | TrackKind::Adjustment => "video",
                TrackKind::Audio | TrackKind::Midi => "audio",
                TrackKind::Subtitle => "subtitle",
            }
            .to_string();
            let mut clips = Vec::new();
            for clip in &tr.clips {
                let (media_path, source_in) = match &clip.kind {
                    ClipKind::Media(m) => (m.asset_path.clone(), m.source_in),
                    ClipKind::Title(t) => (format!("title://{}", t.text), 0),
                    _ => continue,
                };
                let opacity_keyframes = clip
                    .transform
                    .opacity_keyframes
                    .keyframes
                    .iter()
                    .map(|kf| InteropKeyframe {
                        time_ticks: kf.time,
                        value: kf.value as f64,
                    })
                    .collect();
                clips.push(InteropClip {
                    name: clip.name.clone(),
                    media_path,
                    start_ticks: clip.timeline_start,
                    duration_ticks: clip.duration,
                    source_in_ticks: source_in,
                    opacity: clip.transform.opacity as f64,
                    pos_x: clip.transform.pos_x as f64,
                    pos_y: clip.transform.pos_y as f64,
                    scale_x: clip.transform.scale_x as f64,
                    scale_y: clip.transform.scale_y as f64,
                    rotation_deg: clip.transform.rotation_deg as f64,
                    opacity_keyframes,
                    transition_in_ticks: 0,
                    transition_out_ticks: 0,
                });
            }
            tracks.push(InteropTrack {
                name: tr.name.clone(),
                kind,
                muted: tr.muted,
                locked: tr.locked,
                clips,
            });
        }
        Self {
            name: seq.name.clone(),
            width: seq.width,
            height: seq.height,
            fps_num: seq.fps.num,
            fps_den: seq.fps.den,
            ntsc: seq.fps.den == 1001,
            tracks,
            markers: Vec::new(),
        }
    }

    /// Converts an imported `InteropTimeline` into an EditorHub `Sequence`.
    pub fn to_sequence(&self) -> Sequence {
        let mut seq = Sequence::new_default(if self.name.trim().is_empty() {
            "Imported Sequence"
        } else {
            self.name.trim()
        });
        seq.width = self.width.clamp(64, 8192);
        seq.height = self.height.clamp(64, 8192);
        seq.fps = FrameRate {
            num: self.fps_num.max(1),
            den: self.fps_den.max(1),
        };
        if !self.tracks.is_empty() {
            seq.tracks.clear();
            for (idx, tr) in self.tracks.iter().enumerate() {
                let kind = if tr.kind.eq_ignore_ascii_case("audio") {
                    TrackKind::Audio
                } else {
                    TrackKind::Video
                };
                let tname = if tr.name.trim().is_empty() {
                    format!("{}{}", if kind == TrackKind::Audio { "A" } else { "V" }, idx + 1)
                } else {
                    tr.name.clone()
                };
                let mut track = Track::new(tname, kind);
                track.muted = tr.muted;
                track.locked = tr.locked;
                for cl in &tr.clips {
                    if cl.duration_ticks <= 0 {
                        continue;
                    }
                    let uri = if cl.media_path.trim().is_empty() {
                        "synthetic://bars".to_string()
                    } else {
                        cl.media_path.clone()
                    };
                    let mut clip = Clip::new_media(
                        if cl.name.trim().is_empty() { "Clip" } else { cl.name.trim() },
                        uri,
                        cl.start_ticks.max(0),
                        cl.duration_ticks.max(1),
                    );
                    if let ClipKind::Media(ref mut m) = clip.kind {
                        m.source_in = cl.source_in_ticks.max(0);
                    }
                    clip.transform.pos_x = cl.pos_x as f32;
                    clip.transform.pos_y = cl.pos_y as f32;
                    clip.transform.scale_x = (cl.scale_x as f32).clamp(0.05, 8.0);
                    clip.transform.scale_y = (cl.scale_y as f32).clamp(0.05, 8.0);
                    clip.transform.rotation_deg = cl.rotation_deg as f32;
                    clip.transform.opacity = (cl.opacity as f32).clamp(0.0, 1.0);
                    if !cl.opacity_keyframes.is_empty() {
                        let kfs = cl
                            .opacity_keyframes
                            .iter()
                            .map(|k| Keyframe {
                                time: k.time_ticks.max(0),
                                value: (k.value as f32).clamp(0.0, 1.0),
                                interpolation: InterpolationMode::Linear,
                            })
                            .collect();
                        clip.transform.opacity_keyframes = KeyframeTrack { keyframes: kfs };
                    }
                    track.clips.push(clip);
                }
                seq.tracks.push(track);
            }
        }
        seq
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InteropAudioClip {
    pub name: String,
    pub file_path: String,
    pub start_sample: i64,
    pub length_samples: i64,
    pub source_in_sample: i64,
    pub gain_db: f64,
    pub fade_in_samples: i64,
    pub fade_out_samples: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InteropAudioTrack {
    pub name: String,
    pub muted: bool,
    pub solo: bool,
    pub gain_db: f64,
    pub pan: f64,
    pub clips: Vec<InteropAudioClip>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InteropAudioMarker {
    pub name: String,
    pub comment: String,
    pub sample_offset: i64,
    pub duration_samples: i64,
}

/// Neutral Audition `.sesx` multitrack session exchange payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InteropAudioSession {
    pub name: String,
    pub sample_rate: u32,
    pub bit_depth: u32,
    pub tracks: Vec<InteropAudioTrack>,
    pub markers: Vec<InteropAudioMarker>,
}

impl Default for InteropAudioSession {
    fn default() -> Self {
        Self {
            name: "Audio Session".to_string(),
            sample_rate: 48_000,
            bit_depth: 32,
            tracks: Vec::new(),
            markers: Vec::new(),
        }
    }
}

impl InteropAudioSession {
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Exports all audio tracks from a `Sequence` into an Audition `.sesx` session.
    pub fn from_sequence(seq: &Sequence, sample_rate: u32) -> Self {
        let sr = sample_rate.clamp(8_000, 192_000);
        let ticks_to_samples = |ticks: TimeTicks| -> i64 {
            ((ticks as f64 * sr as f64) / TICKS_PER_SECOND as f64).round() as i64
        };
        let mut tracks = Vec::new();
        for tr in &seq.tracks {
            if tr.kind != TrackKind::Audio {
                continue;
            }
            let mut clips = Vec::new();
            for clip in &tr.clips {
                if let ClipKind::Media(m) = &clip.kind {
                    clips.push(InteropAudioClip {
                        name: clip.name.clone(),
                        file_path: m.asset_path.clone(),
                        start_sample: ticks_to_samples(clip.timeline_start).max(0),
                        length_samples: ticks_to_samples(clip.duration).max(1),
                        source_in_sample: ticks_to_samples(m.source_in).max(0),
                        gain_db: tr.mixer.gain_db as f64,
                        fade_in_samples: 0,
                        fade_out_samples: 0,
                    });
                }
            }
            tracks.push(InteropAudioTrack {
                name: tr.name.clone(),
                muted: tr.muted,
                solo: tr.mixer.solo,
                gain_db: tr.mixer.gain_db as f64,
                pan: tr.mixer.pan as f64,
                clips,
            });
        }
        Self {
            name: seq.name.clone(),
            sample_rate: sr,
            bit_depth: 32,
            tracks,
            markers: Vec::new(),
        }
    }

    /// Converts an imported `.sesx` session into EditorHub audio `Track`s.
    pub fn to_audio_tracks(&self) -> Vec<Track> {
        let sr = self.sample_rate.clamp(8_000, 192_000) as f64;
        let samples_to_ticks = |s: i64| -> TimeTicks {
            ((s.max(0) as f64 * TICKS_PER_SECOND as f64) / sr).round() as TimeTicks
        };
        let mut out = Vec::with_capacity(self.tracks.len());
        for (idx, tr) in self.tracks.iter().enumerate() {
            let mut track = Track::new(
                if tr.name.trim().is_empty() {
                    format!("A{}", idx + 1)
                } else {
                    tr.name.clone()
                },
                TrackKind::Audio,
            );
            track.muted = tr.muted;
            track.mixer.solo = tr.solo;
            track.mixer.gain_db = (tr.gain_db as f32).clamp(-60.0, 24.0);
            track.mixer.pan = (tr.pan as f32).clamp(-1.0, 1.0);
            for cl in &tr.clips {
                if cl.length_samples <= 0 {
                    continue;
                }
                let mut clip = Clip::new_media(
                    if cl.name.trim().is_empty() { "Audio Clip" } else { cl.name.trim() },
                    cl.file_path.clone(),
                    samples_to_ticks(cl.start_sample),
                    samples_to_ticks(cl.length_samples).max(1),
                );
                if let ClipKind::Media(ref mut m) = clip.kind {
                    m.source_in = samples_to_ticks(cl.source_in_sample);
                }
                track.clips.push(clip);
            }
            out.push(track);
        }
        out
    }
}

/// Parses an `.epr`-imported JSON string into an `EncoderPreset`.
pub fn encoder_preset_from_json(json: &str) -> Result<EncoderPreset, serde_json::Error> {
    serde_json::from_str(json)
}

/// Undoable command replacing the active sequence with an imported Adobe timeline (FCP7 XML / EDL / .prproj)
/// or replacing audio tracks from an Audition `.sesx` session.
#[derive(Debug)]
pub struct ImportInteropSequenceCommand {
    new_sequence: Sequence,
    previous_sequence: Option<Sequence>,
    label: String,
}

impl ImportInteropSequenceCommand {
    pub fn new(label: impl Into<String>, new_sequence: Sequence) -> Self {
        Self {
            new_sequence,
            previous_sequence: None,
            label: label.into(),
        }
    }
}

impl EditCommand for ImportInteropSequenceCommand {
    fn description(&self) -> &str {
        &self.label
    }

    fn execute(&mut self, project: &mut Project) -> Result<(), CoreError> {
        let active = project.active_sequence_mut();
        self.previous_sequence = Some(active.clone());
        let preserved_id = active.id;
        let mut replacement = self.new_sequence.clone();
        replacement.id = preserved_id;
        *active = replacement;
        Ok(())
    }

    fn undo(&mut self, project: &mut Project) -> Result<(), CoreError> {
        if let Some(prev) = self.previous_sequence.take() {
            *project.active_sequence_mut() = prev;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::UndoStack;
    use crate::model::{route_file_extension, FileDropRoute, WorkspaceMode};

    #[test]
    fn interop_timeline_and_sesx_roundtrip_with_undo_redo() {
        let mut project = Project::new("Adobe Roundtrip");
        let mut history = UndoStack::default();

        let tl = InteropTimeline {
            name: "Imported Premiere Cut".into(),
            width: 1920,
            height: 1080,
            fps_num: 30,
            fps_den: 1,
            ntsc: false,
            tracks: vec![
                InteropTrack {
                    name: "V1".into(),
                    kind: "video".into(),
                    muted: false,
                    locked: false,
                    clips: vec![InteropClip {
                        name: "Shot 1".into(),
                        media_path: "D:/shot1.mp4".into(),
                        start_ticks: 0,
                        duration_ticks: 3 * TICKS_PER_SECOND,
                        source_in_ticks: TICKS_PER_SECOND,
                        opacity: 0.85,
                        ..Default::default()
                    }],
                },
                InteropTrack {
                    name: "A1".into(),
                    kind: "audio".into(),
                    muted: true,
                    locked: false,
                    clips: vec![InteropClip {
                        name: "Vox".into(),
                        media_path: "D:/vox.wav".into(),
                        start_ticks: 0,
                        duration_ticks: 3 * TICKS_PER_SECOND,
                        ..Default::default()
                    }],
                },
            ],
            markers: vec![InteropMarker {
                name: "Cue 1".into(),
                comment: "Cut".into(),
                time_ticks: TICKS_PER_SECOND,
                duration_ticks: 0,
            }],
        };

        let seq = tl.to_sequence();
        history
            .execute(
                &mut project,
                Box::new(ImportInteropSequenceCommand::new("Import FCP7 XML", seq)),
            )
            .expect("execute import");
        assert_eq!(project.active_sequence().name, "Imported Premiere Cut");
        assert_eq!(project.active_sequence().tracks.len(), 2);

        let exported = InteropTimeline::from_sequence(project.active_sequence());
        assert_eq!(exported.tracks.len(), 2);
        assert_eq!(exported.tracks[0].clips[0].media_path, "D:/shot1.mp4");
        assert_eq!(exported.tracks[0].clips[0].source_in_ticks, TICKS_PER_SECOND);

        let sesx = InteropAudioSession::from_sequence(project.active_sequence(), 48_000);
        assert_eq!(sesx.tracks.len(), 1);
        assert_eq!(sesx.tracks[0].clips[0].length_samples, 144_000);
        let back_tracks = sesx.to_audio_tracks();
        assert_eq!(back_tracks[0].clips[0].duration, 3 * TICKS_PER_SECOND);

        assert!(history.undo(&mut project).expect("undo"));
        assert_ne!(project.active_sequence().name, "Imported Premiere Cut");
        assert!(history.redo(&mut project).expect("redo"));
        assert_eq!(project.active_sequence().name, "Imported Premiere Cut");
    }

    #[test]
    fn home_hub_routes_all_adobe_interop_extensions() {
        assert_eq!(route_file_extension("psd"), Some(FileDropRoute::Workspace(WorkspaceMode::Picture)));
        assert_eq!(route_file_extension("xml"), Some(FileDropRoute::Workspace(WorkspaceMode::Video)));
        assert_eq!(route_file_extension("prproj"), Some(FileDropRoute::Workspace(WorkspaceMode::Video)));
        assert_eq!(route_file_extension("edl"), Some(FileDropRoute::Workspace(WorkspaceMode::Video)));
        assert_eq!(route_file_extension("sesx"), Some(FileDropRoute::Workspace(WorkspaceMode::Audio)));
        assert_eq!(route_file_extension("epr"), Some(FileDropRoute::Workspace(WorkspaceMode::Encoder)));
    }
}
