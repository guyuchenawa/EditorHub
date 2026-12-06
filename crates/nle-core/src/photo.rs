//! Pure-Rust Photoshop-class Picture domain enums, adjustment/filter descriptors,
//! history entries, and zero-copy Video timeline link constant.
//!
//! Strictly zero external dependencies beyond `serde`.

use serde::{Deserialize, Serialize};

/// Special asset URI allowing a Video timeline clip to read `RasterDocument` live in memory
/// with zero PNG export.
pub const PHOTO_LIVE_ASSET_URI: &str = "photo://active_document";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PhotoToolKind {
    Move,
    MarqueeRect,
    MarqueeEllipse,
    Lasso,
    MagicWand,
    Crop,
    Eyedropper,
    SpotHealing,
    #[default]
    Brush,
    Pencil,
    CloneStamp,
    Eraser,
    FloodFill,
    Gradient,
    Text,
    Hand,
    Zoom,
}

impl PhotoToolKind {
    pub fn shortcut_char(self) -> &'static str {
        match self {
            Self::Move => "V",
            Self::MarqueeRect | Self::MarqueeEllipse => "M",
            Self::Lasso => "L",
            Self::MagicWand => "W",
            Self::Crop => "C",
            Self::Eyedropper => "I",
            Self::SpotHealing => "J",
            Self::Brush | Self::Pencil => "B",
            Self::CloneStamp => "S",
            Self::Eraser => "E",
            Self::FloodFill | Self::Gradient => "G",
            Self::Text => "T",
            Self::Hand => "H",
            Self::Zoom => "Z",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u32)]
pub enum PhotoSelectionOp {
    #[default]
    Replace = 0,
    Add = 1,
    Subtract = 2,
    Intersect = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u32)]
pub enum PhotoBlendMode {
    #[default]
    Normal = 0,
    Multiply = 1,
    Screen = 2,
    Overlay = 3,
    Add = 4,
    SoftLight = 5,
    HardLight = 6,
    Darken = 7,
    Lighten = 8,
    ColorDodge = 9,
    ColorBurn = 10,
    Difference = 11,
}

impl PhotoBlendMode {
    pub const ALL: [Self; 12] = [
        Self::Normal,
        Self::Multiply,
        Self::Screen,
        Self::Overlay,
        Self::Add,
        Self::SoftLight,
        Self::HardLight,
        Self::Darken,
        Self::Lighten,
        Self::ColorDodge,
        Self::ColorBurn,
        Self::Difference,
    ];

    pub fn from_u32(v: u32) -> Self {
        Self::ALL.get(v as usize).copied().unwrap_or(Self::Normal)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u32)]
pub enum PhotoLayerKind {
    #[default]
    Raster = 0,
    Group = 1,
    SolidFill = 2,
    GradientFill = 3,
    Text = 4,
    Adjustment = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u32)]
pub enum PhotoAdjustmentKind {
    #[default]
    BrightnessContrast = 0,
    Levels = 1,
    Curves = 2,
    HueSaturation = 3,
    ColorBalance = 4,
    BlackWhite = 5,
    Lut3D = 6,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhotoAdjustmentParams {
    pub kind: PhotoAdjustmentKind,
    pub brightness: f32,
    pub contrast: f32,
    pub levels_black: f32,
    pub levels_gamma: f32,
    pub levels_white: f32,
    pub hue_shift_deg: f32,
    pub saturation: f32,
    pub lightness: f32,
    pub balance_rgb: [f32; 3],
    pub curve_midtone: f32,
    pub lut_intensity: f32,
    pub lut_cube_path: String,
}

impl Default for PhotoAdjustmentParams {
    fn default() -> Self {
        Self {
            kind: PhotoAdjustmentKind::BrightnessContrast,
            brightness: 0.0,
            contrast: 0.0,
            levels_black: 0.0,
            levels_gamma: 1.0,
            levels_white: 1.0,
            hue_shift_deg: 0.0,
            saturation: 1.0,
            lightness: 0.0,
            balance_rgb: [0.0, 0.0, 0.0],
            curve_midtone: 0.0,
            lut_intensity: 1.0,
            lut_cube_path: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhotoFilterKind {
    GaussianBlur,
    MotionBlur,
    UsmSharpen,
    HighPass,
    Denoise,
    Vignette,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoHistoryEntry {
    pub index: usize,
    pub label: String,
    pub is_current: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhotoAiEditMode {
    Inpaint,
    Outpaint,
    TextToImage,
}
