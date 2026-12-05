//! Subtitle track domain model and pure-Rust SRT / ASS parser & exporter.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::time::{TimeTicks, TICKS_PER_SECOND};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleCue {
    pub id: Uuid,
    pub start_ticks: TimeTicks,
    pub end_ticks: TimeTicks,
    pub text: String,
}

impl SubtitleCue {
    pub fn new(start_ticks: TimeTicks, end_ticks: TimeTicks, text: impl Into<String>) -> Self {
        let s = start_ticks.max(0);
        let e = end_ticks.max(s + TICKS_PER_SECOND / 10);
        Self {
            id: Uuid::new_v4(),
            start_ticks: s,
            end_ticks: e,
            text: text.into(),
        }
    }

    pub fn contains(&self, pts: TimeTicks) -> bool {
        pts >= self.start_ticks && pts < self.end_ticks
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleTrack {
    pub name: String,
    pub enabled: bool,
    pub cues: Vec<SubtitleCue>,
}

impl Default for SubtitleTrack {
    fn default() -> Self {
        Self {
            name: "Subtitles (CC1)".to_string(),
            enabled: true,
            cues: Vec::new(),
        }
    }
}

impl SubtitleTrack {
    pub fn cue_at(&self, pts: TimeTicks) -> Option<&SubtitleCue> {
        if !self.enabled {
            return None;
        }
        self.cues.iter().find(|c| c.contains(pts))
    }

    pub fn sort_cues(&mut self) {
        self.cues.sort_by_key(|c| c.start_ticks);
    }

    /// Exports all cues in SubRip (`.srt`) format.
    pub fn export_srt(&self) -> String {
        let mut out = String::new();
        for (idx, cue) in self.cues.iter().enumerate() {
            out.push_str(&format!(
                "{}\n{} --> {}\n{}\n\n",
                idx + 1,
                format_srt_timestamp(cue.start_ticks),
                format_srt_timestamp(cue.end_ticks),
                cue.text.trim()
            ));
        }
        out
    }

    /// Parses SubRip (`.srt`) text into a `SubtitleTrack`.
    pub fn parse_srt(srt_text: &str) -> Self {
        let mut track = Self::default();
        let normalized = srt_text.replace("\r\n", "\n");
        for block in normalized.split("\n\n") {
            let lines: Vec<&str> = block.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            if lines.len() < 2 {
                continue;
            }
            let ts_idx = if lines[0].contains("-->") { 0 } else { 1 };
            if ts_idx >= lines.len() || !lines[ts_idx].contains("-->") {
                continue;
            }
            let mut parts = lines[ts_idx].split("-->");
            let (Some(start_s), Some(end_s)) = (parts.next(), parts.next()) else {
                continue;
            };
            let (Some(start_ticks), Some(end_ticks)) = (
                parse_srt_timestamp(start_s.trim()),
                parse_srt_timestamp(end_s.trim()),
            ) else {
                continue;
            };
            let text = lines[ts_idx + 1..].join("\n");
            track.cues.push(SubtitleCue::new(start_ticks, end_ticks, text));
        }
        track.sort_cues();
        track
    }

    /// Exports all cues in Advanced SubStation Alpha (`.ass`) vector subtitle format.
    pub fn export_ass(&self, width: u32, height: u32) -> String {
        let mut out = format!(
            "[Script Info]\nScriptType: v4.00+\nPlayResX: {width}\nPlayResY: {height}\n\n\
[V4+ Styles]\n\
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
Style: Default,Segoe UI,46,&H00FFFFFF,&H0000FFFF,&H00101010,&H80000000,0,0,0,0,100,100,0,0,1,2.0,1.0,2,40,40,36,1\n\n\
[Events]\n\
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
        );
        for cue in &self.cues {
            let escaped = cue.text.trim().replace('\n', "\\N");
            out.push_str(&format!(
                "Dialogue: 0,{},{},Default,,0,0,0,,{}\n",
                format_ass_timestamp(cue.start_ticks),
                format_ass_timestamp(cue.end_ticks),
                escaped
            ));
        }
        out
    }
}

fn format_srt_timestamp(ticks: TimeTicks) -> String {
    let total_ms = (ticks.max(0) * 1000) / TICKS_PER_SECOND;
    let ms = total_ms % 1000;
    let total_s = total_ms / 1000;
    let s = total_s % 60;
    let total_m = total_s / 60;
    let m = total_m % 60;
    let h = total_m / 60;
    format!("{h:02}:{m:02}:{s:02},{ms:03}")
}

fn format_ass_timestamp(ticks: TimeTicks) -> String {
    let total_cs = (ticks.max(0) * 100) / TICKS_PER_SECOND;
    let cs = total_cs % 100;
    let total_s = total_cs / 100;
    let s = total_s % 60;
    let total_m = total_s / 60;
    let m = total_m % 60;
    let h = total_m / 60;
    format!("{h}:{m:02}:{s:02}.{cs:02}")
}

fn parse_srt_timestamp(s: &str) -> Option<TimeTicks> {
    let (hms, ms_str) = s.split_once(',').or_else(|| s.split_once('.'))?;
    let mut parts = hms.split(':');
    let h: i64 = parts.next()?.trim().parse().ok()?;
    let m: i64 = parts.next()?.trim().parse().ok()?;
    let sec: i64 = parts.next()?.trim().parse().ok()?;
    let ms: i64 = ms_str.trim().parse().ok()?;
    let total_ms = ((h * 3600 + m * 60 + sec) * 1000) + ms;
    Some((total_ms * TICKS_PER_SECOND) / 1000)
}
