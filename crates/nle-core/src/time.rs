//! Frame-accurate rational timeline arithmetic (600,000 ticks/second).

use serde::{Deserialize, Serialize};

/// Rational timeline time in ticks (600,000 ticks = 1 second, exact for 24/25/30/48/50/60/120 fps).
pub type TimeTicks = i64;

/// Ticks per second constant for drift-free integer timeline math.
pub const TICKS_PER_SECOND: TimeTicks = 600_000;

/// Rational frame rate (`num / den` frames per second).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameRate {
    pub num: u32,
    pub den: u32,
}

impl FrameRate {
    pub const FPS_24: Self = Self { num: 24, den: 1 };
    pub const FPS_25: Self = Self { num: 25, den: 1 };
    pub const FPS_30: Self = Self { num: 30, den: 1 };
    pub const FPS_60: Self = Self { num: 60, den: 1 };

    pub fn as_f64(self) -> f64 {
        if self.den == 0 {
            30.0
        } else {
            f64::from(self.num) / f64::from(self.den)
        }
    }

    pub fn frame_duration_ticks(self) -> TimeTicks {
        if self.num == 0 {
            TICKS_PER_SECOND / 30
        } else {
            (TICKS_PER_SECOND * i64::from(self.den)) / i64::from(self.num)
        }
    }
}

impl Default for FrameRate {
    fn default() -> Self {
        Self::FPS_30
    }
}

pub fn ticks_from_seconds(seconds: f64) -> TimeTicks {
    (seconds * (TICKS_PER_SECOND as f64)).round() as TimeTicks
}

pub fn seconds_from_ticks(ticks: TimeTicks) -> f64 {
    (ticks as f64) / (TICKS_PER_SECOND as f64)
}

/// Formats timeline ticks as SMPTE-style `HH:MM:SS:FF`.
pub fn format_timecode(ticks: TimeTicks, fps: FrameRate) -> String {
    let clamped = ticks.max(0);
    let total_seconds = clamped / TICKS_PER_SECOND;
    let rem_ticks = clamped % TICKS_PER_SECOND;
    let frame_dur = fps.frame_duration_ticks().max(1);
    let frames = rem_ticks / frame_dur;

    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let seconds = total_seconds % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}:{frames:02}")
}
