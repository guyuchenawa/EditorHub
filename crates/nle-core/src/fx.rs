use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::{ColorGradeParams, KeyframeTrack, Transform2D};
use crate::time::TimeTicks;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectCategory {
    BlurSharpen,
    StylizeGlow,
    Color,
    KeyingMask,
    Distort,
    Transition,
    Script,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuiltinEffectKind {
    GaussianBlur,
    DirectionalBlur,
    UsmSharpen,
    Vignette,
    GlowBloom,
    ChromaticAberration,
    FilmGrain,
    Mosaic,
    ChromaKey,
    LumaKey,
    ShapeMask,
    Mirror,
    DropShadow,
    ScriptEffect(String),
}

impl BuiltinEffectKind {
    pub fn kernel_id(&self) -> Option<u32> {
        match self {
            Self::GaussianBlur => Some(0),
            Self::DirectionalBlur => Some(1),
            Self::UsmSharpen => Some(2),
            Self::Vignette => Some(3),
            Self::GlowBloom => Some(4),
            Self::ChromaticAberration => Some(5),
            Self::FilmGrain => Some(6),
            Self::Mosaic => Some(7),
            Self::ChromaKey => Some(8),
            Self::LumaKey => Some(9),
            Self::ShapeMask => Some(10),
            Self::Mirror => Some(11),
            Self::DropShadow => Some(12),
            Self::ScriptEffect(_) => None,
        }
    }

    pub fn default_params(&self) -> BTreeMap<String, f32> {
        let mut m = BTreeMap::new();
        match self {
            Self::GaussianBlur => {
                m.insert("radius".into(), 6.0);
            }
            Self::DirectionalBlur => {
                m.insert("angle".into(), 0.0);
                m.insert("distance".into(), 10.0);
            }
            Self::UsmSharpen => {
                m.insert("amount".into(), 1.2);
                m.insert("radius".into(), 1.5);
            }
            Self::Vignette => {
                m.insert("amount".into(), 0.45);
                m.insert("feather".into(), 0.5);
                m.insert("roundness".into(), 0.5);
            }
            Self::GlowBloom => {
                m.insert("threshold".into(), 0.72);
                m.insert("intensity".into(), 0.65);
                m.insert("radius".into(), 6.0);
            }
            Self::ChromaticAberration => {
                m.insert("shift_px".into(), 4.0);
            }
            Self::FilmGrain => {
                m.insert("amount".into(), 0.18);
                m.insert("size".into(), 1.0);
            }
            Self::Mosaic => {
                m.insert("block_px".into(), 12.0);
            }
            Self::ChromaKey => {
                m.insert("tolerance".into(), 0.25);
                m.insert("softness".into(), 0.10);
                m.insert("spill".into(), 0.50);
            }
            Self::LumaKey => {
                m.insert("threshold".into(), 0.20);
                m.insert("softness".into(), 0.10);
            }
            Self::ShapeMask => {
                m.insert("radius_x".into(), 0.40);
                m.insert("radius_y".into(), 0.40);
                m.insert("feather".into(), 0.08);
            }
            Self::Mirror => {
                m.insert("horizontal".into(), 1.0);
                m.insert("vertical".into(), 0.0);
            }
            Self::DropShadow => {
                m.insert("offset_x".into(), 8.0);
                m.insert("offset_y".into(), 8.0);
                m.insert("opacity".into(), 0.60);
            }
            Self::ScriptEffect(_) => {
                m.insert("mix".into(), 1.0);
            }
        }
        m
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EffectInstance {
    pub id: Uuid,
    pub kind: BuiltinEffectKind,
    pub name: String,
    pub enabled: bool,
    pub params: BTreeMap<String, f32>,
    pub param_keyframes: BTreeMap<String, KeyframeTrack>,
    pub color_rgba: [u8; 4],
    pub invert_mask: bool,
}

impl Default for EffectInstance {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            kind: BuiltinEffectKind::Vignette,
            name: "Vignette".to_string(),
            enabled: true,
            params: BuiltinEffectKind::Vignette.default_params(),
            param_keyframes: BTreeMap::new(),
            color_rgba: [0, 200, 0, 255],
            invert_mask: false,
        }
    }
}

impl EffectInstance {
    pub fn new(kind: BuiltinEffectKind, name: impl Into<String>) -> Self {
        let params = kind.default_params();
        Self {
            id: Uuid::new_v4(),
            kind,
            name: name.into(),
            enabled: true,
            params,
            param_keyframes: BTreeMap::new(),
            color_rgba: [0, 200, 0, 255],
            invert_mask: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TransitionKind {
    #[default]
    CrossDissolve,
    DipToBlack,
    DipToWhite,
    Wipe,
    PushSlide,
    AudioConstantPower,
}

impl TransitionKind {
    pub fn kernel_id(self) -> u32 {
        match self {
            Self::CrossDissolve => 0,
            Self::DipToBlack => 1,
            Self::DipToWhite => 2,
            Self::Wipe => 3,
            Self::PushSlide => 4,
            Self::AudioConstantPower => 5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipTransition {
    pub kind: TransitionKind,
    pub duration_ticks: TimeTicks,
}

impl Default for ClipTransition {
    fn default() -> Self {
        Self {
            kind: TransitionKind::CrossDissolve,
            duration_ticks: 300_000, // 0.5s
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipSpeedParams {
    pub rate: f32,
    pub reversed: bool,
    pub freeze_frame_ticks: Option<TimeTicks>,
    pub preserve_pitch: bool,
}

impl Default for ClipSpeedParams {
    fn default() -> Self {
        Self {
            rate: 1.0,
            reversed: false,
            freeze_frame_ticks: None,
            preserve_pitch: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipAttributesClipboard {
    pub transform: Option<Transform2D>,
    pub color_grade: Option<ColorGradeParams>,
    pub effects: Option<Vec<EffectInstance>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectPreset {
    pub name: String,
    pub effects: Vec<EffectInstance>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectCatalogEntry {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub category: EffectCategory,
    pub kind: BuiltinEffectKind,
}

pub fn builtin_fx_catalog() -> Vec<EffectCatalogEntry> {
    vec![
        EffectCatalogEntry { id: "gaussian_blur", name_zh: "高斯模糊", name_en: "Gaussian Blur", category: EffectCategory::BlurSharpen, kind: BuiltinEffectKind::GaussianBlur },
        EffectCatalogEntry { id: "directional_blur", name_zh: "方向/动感模糊", name_en: "Directional Blur", category: EffectCategory::BlurSharpen, kind: BuiltinEffectKind::DirectionalBlur },
        EffectCatalogEntry { id: "usm_sharpen", name_zh: "USM 锐化", name_en: "USM Sharpen", category: EffectCategory::BlurSharpen, kind: BuiltinEffectKind::UsmSharpen },
        EffectCatalogEntry { id: "vignette", name_zh: "电影暗角", name_en: "Cinema Vignette", category: EffectCategory::StylizeGlow, kind: BuiltinEffectKind::Vignette },
        EffectCatalogEntry { id: "glow_bloom", name_zh: "辉光 / 高光溢出", name_en: "Glow / Bloom", category: EffectCategory::StylizeGlow, kind: BuiltinEffectKind::GlowBloom },
        EffectCatalogEntry { id: "chromatic_aberration", name_zh: "色散 / RGB 分离", name_en: "Chromatic Aberration", category: EffectCategory::StylizeGlow, kind: BuiltinEffectKind::ChromaticAberration },
        EffectCatalogEntry { id: "film_grain", name_zh: "胶片颗粒", name_en: "Film Grain", category: EffectCategory::StylizeGlow, kind: BuiltinEffectKind::FilmGrain },
        EffectCatalogEntry { id: "mosaic", name_zh: "马赛克 / 像素化", name_en: "Mosaic", category: EffectCategory::StylizeGlow, kind: BuiltinEffectKind::Mosaic },
        EffectCatalogEntry { id: "chroma_key", name_zh: "色度键抠像", name_en: "Chroma Key", category: EffectCategory::KeyingMask, kind: BuiltinEffectKind::ChromaKey },
        EffectCatalogEntry { id: "luma_key", name_zh: "亮度键", name_en: "Luma Key", category: EffectCategory::KeyingMask, kind: BuiltinEffectKind::LumaKey },
        EffectCatalogEntry { id: "shape_mask", name_zh: "矩形/椭圆羽化蒙版", name_en: "Shape Feather Mask", category: EffectCategory::KeyingMask, kind: BuiltinEffectKind::ShapeMask },
        EffectCatalogEntry { id: "mirror", name_zh: "水平/垂直镜像", name_en: "Mirror Flip", category: EffectCategory::Distort, kind: BuiltinEffectKind::Mirror },
        EffectCatalogEntry { id: "drop_shadow", name_zh: "投影", name_en: "Drop Shadow", category: EffectCategory::Distort, kind: BuiltinEffectKind::DropShadow },
    ]
}
