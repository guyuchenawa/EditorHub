//! Lightweight, gas-metered Sandboxed Script Effect Runtime for third-party video plugins.
//!
//! Enables hot-loaded JSON effect scripts (`plugins/effects/*.json`) without heavy JVM/V8/WASM
//! binary bloat, strictly bounded by an instruction gas limit and zero filesystem/network access.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MAX_SCRIPT_OPS: usize = 32;

#[derive(Debug, Error)]
pub enum ScriptHostError {
    #[error("failed to read script effect: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid script effect JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("script sandbox violation: {0}")]
    Sandbox(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ScriptEffectOp {
    Brightness { delta: f32 },
    Contrast { factor: f32 },
    Sepia { strength: f32 },
    Vignette { strength: f32 },
    Scanlines { intensity: f32, pitch: u32 },
    Invert { strength: f32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScriptEffectManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub ops: Vec<ScriptEffectOp>,
}

impl ScriptEffectManifest {
    pub fn from_json_str(json: &str) -> Result<Self, ScriptHostError> {
        let m: Self = serde_json::from_str(json)?;
        m.validate()?;
        Ok(m)
    }

    pub fn validate(&self) -> Result<(), ScriptHostError> {
        if self.id.trim().is_empty() {
            return Err(ScriptHostError::Sandbox("effect id cannot be empty".into()));
        }
        if self.ops.len() > MAX_SCRIPT_OPS {
            return Err(ScriptHostError::Sandbox(format!(
                "op count {} exceeds sandbox gas limit {}",
                self.ops.len(),
                MAX_SCRIPT_OPS
            )));
        }
        Ok(())
    }

    /// Executes this sandboxed effect script on an RGBA8 frame in-place, modulated by `mix` [0, 1].
    pub fn execute_rgba8(
        &self,
        rgba: &mut [u8],
        width: u32,
        height: u32,
        mix: f32,
    ) -> Result<(), ScriptHostError> {
        self.validate()?;
        let blend = mix.clamp(0.0, 1.0);
        if blend <= 1e-4 || width == 0 || height == 0 {
            return Ok(());
        }
        let expected = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if rgba.len() < expected {
            return Err(ScriptHostError::Sandbox("RGBA buffer shorter than dimensions".into()));
        }

        let wf = width.max(1) as f32;
        let hf = height.max(1) as f32;

        for y in 0..height {
            let ny = (y as f32 + 0.5) / hf - 0.5;
            for x in 0..width {
                let nx = (x as f32 + 0.5) / wf - 0.5;
                let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
                let orig_r = f32::from(rgba[idx]) / 255.0;
                let orig_g = f32::from(rgba[idx + 1]) / 255.0;
                let orig_b = f32::from(rgba[idx + 2]) / 255.0;

                let (mut r, mut g, mut b) = (orig_r, orig_g, orig_b);

                for op in &self.ops {
                    match *op {
                        ScriptEffectOp::Brightness { delta } => {
                            let d = delta.clamp(-1.0, 1.0);
                            r += d;
                            g += d;
                            b += d;
                        }
                        ScriptEffectOp::Contrast { factor } => {
                            let f = factor.clamp(0.0, 4.0);
                            r = (r - 0.5) * f + 0.5;
                            g = (g - 0.5) * f + 0.5;
                            b = (b - 0.5) * f + 0.5;
                        }
                        ScriptEffectOp::Sepia { strength } => {
                            let s = strength.clamp(0.0, 1.0);
                            let sr = (r * 0.393 + g * 0.769 + b * 0.189).min(1.0);
                            let sg = (r * 0.349 + g * 0.686 + b * 0.168).min(1.0);
                            let sb = (r * 0.272 + g * 0.534 + b * 0.131).min(1.0);
                            r += (sr - r) * s;
                            g += (sg - g) * s;
                            b += (sb - b) * s;
                        }
                        ScriptEffectOp::Vignette { strength } => {
                            let s = strength.clamp(0.0, 1.0);
                            let dist2 = (nx * nx + ny * ny) * 2.5;
                            let atten = (1.0 - dist2 * s).clamp(0.0, 1.0);
                            r *= atten;
                            g *= atten;
                            b *= atten;
                        }
                        ScriptEffectOp::Scanlines { intensity, pitch } => {
                            let p = pitch.max(2);
                            if y % p == 0 {
                                let factor = 1.0 - intensity.clamp(0.0, 0.9);
                                r *= factor;
                                g *= factor;
                                b *= factor;
                            }
                        }
                        ScriptEffectOp::Invert { strength } => {
                            let s = strength.clamp(0.0, 1.0);
                            r += ((1.0 - r) - r) * s;
                            g += ((1.0 - g) - g) * s;
                            b += ((1.0 - b) - b) * s;
                        }
                    }
                }

                let fr = (orig_r + (r.clamp(0.0, 1.0) - orig_r) * blend).clamp(0.0, 1.0);
                let fg = (orig_g + (g.clamp(0.0, 1.0) - orig_g) * blend).clamp(0.0, 1.0);
                let fb = (orig_b + (b.clamp(0.0, 1.0) - orig_b) * blend).clamp(0.0, 1.0);
                rgba[idx] = (fr * 255.0).round() as u8;
                rgba[idx + 1] = (fg * 255.0).round() as u8;
                rgba[idx + 2] = (fb * 255.0).round() as u8;
            }
        }

        Ok(())
    }
}

pub fn load_script_effects_from_dir(dir: &Path) -> Result<Vec<ScriptEffectManifest>, ScriptHostError> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut effects = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            let text = fs::read_to_string(&path)?;
            effects.push(ScriptEffectManifest::from_json_str(&text)?);
        }
    }
    effects.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(effects)
}
