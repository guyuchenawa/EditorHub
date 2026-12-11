//! CURSOR_07: every `presets/fx/*.json` document is an `EffectPreset`.

use std::fs;
use std::path::PathBuf;

use nle_core::{BuiltinEffectKind, EffectPreset};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

const REQUIRED: &[&str] = &[
    "cinema_vignette_glow.json",
    "clean_luma_key.json",
    "green_screen_chroma.json",
    "retro_film_grain.json",
    "sharp_portrait_usm.json",
    "soft_dream_bloom.json",
];

#[test]
fn every_fx_preset_deserializes_and_malformed_json_is_rejected() {
    let dir = repo_root().join("presets/fx");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .expect("presets/fx")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
        .collect();
    files.sort();
    let names: Vec<_> = files
        .iter()
        .map(|path| path.file_name().and_then(|name| name.to_str()).unwrap_or(""))
        .collect();
    assert_eq!(names, REQUIRED, "unexpected preset set");
    for path in &files {
        let raw = fs::read_to_string(path).expect("read");
        let lower = raw.to_ascii_lowercase();
        assert!(!lower.contains("api_key"), "{}", path.display());
        assert!(!lower.contains("sk-"), "{}", path.display());
        let preset: EffectPreset = serde_json::from_str(&raw).unwrap_or_else(|err| {
            panic!("{}: {err}", path.display());
        });
        assert!(!preset.name.trim().is_empty());
        assert!(!preset.effects.is_empty());
        for effect in &preset.effects {
            assert!(effect.enabled);
            assert!(!effect.name.trim().is_empty());
            assert!(
                !matches!(effect.kind, BuiltinEffectKind::ScriptEffect(_)),
                "declarative presets stay on built-in kernels"
            );
        }
    }

    assert!(serde_json::from_str::<EffectPreset>("{").is_err());
    assert!(serde_json::from_str::<EffectPreset>(
        r#"{"name":"bad","effects":[{"kind":"NotAnEffect","name":"x"}]}"#
    )
    .is_err());
    assert!(serde_json::from_str::<EffectPreset>(r#"{"name":"empty","effects":[]}"#).is_ok());
}
