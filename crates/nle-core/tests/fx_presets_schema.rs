use std::path::PathBuf;

use nle_core::EffectPreset;

#[test]
fn all_fx_presets_deserialize_and_reject_malformed_json() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../presets/fx");
    assert!(dir.is_dir(), "presets/fx directory must exist");
    let mut count = 0usize;
    for entry in std::fs::read_dir(&dir).unwrap().flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let raw = std::fs::read_to_string(&path).unwrap();
        let preset: EffectPreset = serde_json::from_str(&raw)
            .unwrap_or_else(|e| panic!("invalid FX preset {}: {e}", path.display()));
        assert!(!preset.name.trim().is_empty());
        assert!(!preset.effects.is_empty());
        count += 1;
    }
    assert!(count >= 6, "expected at least 6 FX presets, found {count}");
    assert!(serde_json::from_str::<EffectPreset>("{bad_json").is_err());
}
