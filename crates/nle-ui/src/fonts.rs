//! System font discovery for Latin UI text and CJK fallback.
//!
//! Fonts are read from the operating system. Nothing here embeds a CJK face
//! in the binary. A missing face logs a warning and leaves egui's built-in fonts.

use std::sync::Arc;

use ab_glyph::FontRef;
use egui::{FontData, FontDefinitions, FontFamily};
use tracing::warn;

#[derive(Clone)]
struct Face {
    name: String,
    bytes: Vec<u8>,
    index: u32,
}

/// Builds egui font definitions from the OS. Safe when no candidate file exists.
pub fn build_font_definitions() -> FontDefinitions {
    build_from_candidates(latin_candidates(), cjk_candidates(), mono_candidates())
}

/// Same as [`build_font_definitions`], but with explicit paths. Used by tests.
pub fn build_from_candidates(
    latin: &[(&str, &str)],
    cjk: &[(&str, &str)],
    mono: &[(&str, &str)],
) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let latin_face = load_first(latin);
    let cjk_face = load_first(cjk);
    let mono_face = load_first(mono);

    if cjk_face.is_none() {
        warn!("no system CJK font found; Chinese UI will use the egui fallback");
    }

    if let Some(face) = latin_face {
        insert_face(&mut fonts, face);
    }
    if let Some(face) = &cjk_face {
        insert_face(&mut fonts, face.clone());
    }
    if let Some(face) = &mono_face {
        insert_face(&mut fonts, face.clone());
    }

    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    let mut front = Vec::new();
    if fonts.font_data.contains_key("nle_latin") {
        front.push("nle_latin".to_string());
    }
    if fonts.font_data.contains_key("nle_cjk") {
        front.push("nle_cjk".to_string());
    }
    for name in front.into_iter().rev() {
        proportional.insert(0, name);
    }

    let monospace = fonts.families.entry(FontFamily::Monospace).or_default();
    if fonts.font_data.contains_key("nle_mono") {
        monospace.insert(0, "nle_mono".to_string());
    }
    if fonts.font_data.contains_key("nle_cjk") {
        monospace.insert(1.min(monospace.len()), "nle_cjk".to_string());
    }

    fonts
}

pub fn install_system_fonts(ctx: &egui::Context) {
    ctx.set_fonts(build_font_definitions());
}

fn insert_face(fonts: &mut FontDefinitions, face: Face) {
    let mut data = FontData::from_owned(face.bytes);
    data.index = face.index;
    // Calibrate Consolas baseline against Microsoft YaHei UI / Segoe UI so mixed CJK + monospace
    // badges and status readouts sit on the exact same visual horizontal center.
    if face.name == "nle_mono" {
        data.tweak.y_offset_factor = 0.10;
    }
    fonts.font_data.insert(face.name, Arc::new(data));
}

fn load_first(candidates: &[(&str, &str)]) -> Option<Face> {
    for (name, path) in candidates {
        match std::fs::read(path) {
            Ok(bytes) if face_is_readable(&bytes) => {
                let index = if *name == "nle_cjk"
                    && bytes.starts_with(b"ttcf")
                    && FontRef::try_from_slice_and_index(&bytes, 1).is_ok()
                {
                    1
                } else {
                    0
                };
                return Some(Face {
                    name: (*name).to_string(),
                    bytes,
                    index,
                });
            }
            Ok(_) => warn!("skipped unreadable font file {path}"),
            Err(_) => {}
        }
    }
    None
}

fn face_is_readable(bytes: &[u8]) -> bool {
    if bytes.len() < 12 {
        return false;
    }
    let header = &bytes[..4];
    let known = matches!(header, b"ttcf" | b"OTTO" | b"true" | [0x00, 0x01, 0x00, 0x00]);
    known && FontRef::try_from_slice_and_index(bytes, 0).is_ok()
}

fn latin_candidates() -> &'static [(&'static str, &'static str)] {
    #[cfg(target_os = "windows")]
    {
        &[
            ("nle_latin", r"C:\Windows\Fonts\segoeui.ttf"),
            ("nle_latin", r"C:\Windows\Fonts\arial.ttf"),
        ]
    }
    #[cfg(target_os = "macos")]
    {
        &[
            ("nle_latin", "/System/Library/Fonts/SFNS.ttf"),
            ("nle_latin", "/System/Library/Fonts/Supplemental/Arial.ttf"),
        ]
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        &[
            ("nle_latin", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
            (
                "nle_latin",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            ),
        ]
    }
}

fn cjk_candidates() -> &'static [(&'static str, &'static str)] {
    #[cfg(target_os = "windows")]
    {
        &[
            ("nle_cjk", r"C:\Windows\Fonts\msyh.ttc"),
            ("nle_cjk", r"C:\Windows\Fonts\msyhl.ttc"),
            ("nle_cjk", r"C:\Windows\Fonts\Deng.ttf"),
            ("nle_cjk", r"C:\Windows\Fonts\simhei.ttf"),
        ]
    }
    #[cfg(target_os = "macos")]
    {
        &[
            ("nle_cjk", "/System/Library/Fonts/PingFang.ttc"),
            ("nle_cjk", "/System/Library/Fonts/Hiragino Sans GB.ttc"),
            (
                "nle_cjk",
                "/System/Library/Fonts/STHeiti Medium.ttc",
            ),
        ]
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        &[
            (
                "nle_cjk",
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            ),
            (
                "nle_cjk",
                "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            ),
            (
                "nle_cjk",
                "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
            ),
            (
                "nle_cjk",
                "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
            ),
        ]
    }
}

fn mono_candidates() -> &'static [(&'static str, &'static str)] {
    #[cfg(target_os = "windows")]
    {
        &[
            ("nle_mono", r"C:\Windows\Fonts\consola.ttf"),
            ("nle_mono", r"C:\Windows\Fonts\CascadiaMono.ttf"),
        ]
    }
    #[cfg(target_os = "macos")]
    {
        &[
            ("nle_mono", "/System/Library/Fonts/SFNSMono.ttf"),
            ("nle_mono", "/System/Library/Fonts/Supplemental/Courier New.ttf"),
        ]
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        &[(
            "nle_mono",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        )]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_font_candidates_do_not_panic() {
        let fonts = build_from_candidates(&[], &[], &[]);
        assert!(fonts.font_data.contains_key("Hack"));
        assert!(!fonts.font_data.contains_key("nle_cjk"));
    }

    #[test]
    fn system_font_discovery_does_not_panic() {
        let fonts = build_font_definitions();
        assert!(!fonts.families.is_empty());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_mono_prefers_static_consolas_over_variable_font() {
        assert!(mono_candidates()[0].1.ends_with("consola.ttf"));
        let fonts = build_font_definitions();
        assert!(fonts.font_data.contains_key("nle_latin"));
        assert!(fonts.font_data.contains_key("nle_cjk"));
        assert!(fonts.font_data.contains_key("nle_mono"));
    }
}
