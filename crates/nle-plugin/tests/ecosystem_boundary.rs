//! Boundary tests for curated plugin manifests, the sandboxed script effect, and secret isolation.

use std::fs;
use std::path::PathBuf;

use nle_plugin::{
    load_manifests_from_dir, load_script_effects_from_dir, redact_headers_for_log,
    CredentialStore, InMemoryCredentialStore, ScriptEffectManifest, ScriptEffectOp, SecretKey,
    MAX_SCRIPT_OPS,
};
use serde_json::Value;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn assert_no_literal_secret(label: &str, text: &str) {
    let lower = text.to_ascii_lowercase();
    assert!(
        !lower.contains("sk-live") && !lower.contains("sk-test") && !lower.contains("sk-proj"),
        "{label} contains a literal secret-shaped token"
    );
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        assert_no_secret_json(label, &value);
    }
}

fn assert_no_secret_json(label: &str, value: &Value) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let key_l = key.to_ascii_lowercase();
                if key_l == "api_key" || key_l == "apikey" || key_l == "secret" {
                    if let Value::String(s) = child {
                        assert!(
                            s.contains("{{") || s.is_empty(),
                            "{label} field {key} holds a literal credential"
                        );
                    }
                }
                assert_no_secret_json(label, child);
            }
        }
        Value::Array(items) => {
            for child in items {
                assert_no_secret_json(label, child);
            }
        }
        Value::String(s) => {
            let compact = s.replace("{{api_key}}", "");
            assert!(
                !compact.to_ascii_lowercase().contains("sk-"),
                "{label} string contains a literal sk- token: {s}"
            );
        }
        _ => {}
    }
}

#[test]
fn curated_manifests_validate_and_carry_no_api_keys() {
    let root = repo_root();
    let manifests = load_manifests_from_dir(&root.join("plugins")).expect("load plugins");
    let ids: Vec<_> = manifests.iter().map(|m| m.id.as_str()).collect();
    assert!(ids.contains(&"veo-compat-provider"));
    assert!(ids.contains(&"kling-motion-video"));
    assert!(ids.contains(&"luma-ray-video"));

    for entry in fs::read_dir(root.join("plugins")).expect("plugins dir") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let raw = fs::read_to_string(&path).expect("read manifest");
        let manifest = nle_plugin::PluginManifest::from_json_str(&raw).expect("parse manifest");
        assert_eq!(manifest.schema_version, "1.0");
        assert!(!manifest.default_base_url.trim().is_empty());
        assert!(!manifest.endpoints.submit.path.trim().is_empty());
        assert!(
            manifest.auth.value_template.contains("{{api_key}}"),
            "{} must interpolate the key at request time",
            manifest.id
        );
        assert_no_literal_secret(&manifest.id, &raw);
    }

    let kling = manifests
        .iter()
        .find(|m| m.id == "kling-motion-video")
        .expect("kling manifest");
    assert!(kling.capabilities.len() >= 2);
    assert_eq!(kling.default_params()["model"], serde_json::json!("kling-v1-6"));

    let luma = manifests
        .iter()
        .find(|m| m.id == "luma-ray-video")
        .expect("luma manifest");
    assert!(luma.capabilities.len() >= 3);
    assert_eq!(luma.default_params()["loop"], serde_json::json!(false));
}

#[test]
fn noir_halation_is_sandboxed_and_gas_limited() {
    let effects = load_script_effects_from_dir(&repo_root().join("plugins/effects"))
        .expect("load script effects");
    let noir = effects
        .iter()
        .find(|e| e.id == "noir-halation-fx")
        .expect("noir halation effect");
    assert!(noir.ops.len() <= MAX_SCRIPT_OPS);
    assert!(noir.ops.iter().any(|op| matches!(op, ScriptEffectOp::Vignette { .. })));

    let mut rgba = vec![128u8; 3 * 3 * 4];
    noir.execute_rgba8(&mut rgba, 3, 3, 1.0).expect("execute");
    let center = (1 * 3 + 1) * 4;
    assert!(rgba[center] > 128, "center should lift under contrast + brightness");
    assert_eq!(rgba[center + 3], 128, "alpha is left untouched");

    let mut short = [128u8; 4];
    let err = noir.execute_rgba8(&mut short, 2, 2, 1.0).unwrap_err();
    assert!(err.to_string().contains("shorter"));

    let mut ops = String::from(r#"{"id":"too-many","name":"x","version":"0","ops":["#);
    for i in 0..MAX_SCRIPT_OPS + 1 {
        if i > 0 {
            ops.push(',');
        }
        ops.push_str(r#"{"op":"brightness","delta":0.0}"#);
    }
    ops.push_str("]}");
    assert!(ScriptEffectManifest::from_json_str(&ops).is_err());
}

#[test]
fn credential_debug_and_header_logs_stay_redacted() {
    let store = InMemoryCredentialStore::new();
    let secret = "sk-boundary-must-not-persist-9f3a";
    store
        .set_api_key("luma-ray-video", secret)
        .expect("store key");
    let loaded = store
        .get_api_key("luma-ray-video")
        .expect("read key")
        .expect("present");
    assert_eq!(loaded.expose_secret(), secret);
    assert_eq!(format!("{loaded:?}"), "[REDACTED]");
    assert_eq!(format!("{loaded}"), "[REDACTED]");

    let mut headers = std::collections::BTreeMap::new();
    headers.insert("Authorization".into(), format!("Bearer {secret}"));
    headers.insert("Content-Type".into(), "application/json".into());
    let safe = redact_headers_for_log(&headers, Some("Authorization"));
    assert_eq!(safe["Authorization"], "[REDACTED]");
    assert_eq!(safe["Content-Type"], "application/json");
    assert!(!format!("{safe:?}").contains(secret));

    let dropped = SecretKey::new(secret);
    assert_eq!(format!("{dropped}"), "[REDACTED]");
}

#[test]
fn repo_configs_and_luts_contain_no_api_keys() {
    let root = repo_root();
    let mcp_path = root.join(".cursor/mcp.json");
    if mcp_path.is_file() {
        let mcp = fs::read_to_string(&mcp_path).expect("mcp.json");
        assert_no_literal_secret(".cursor/mcp.json", &mcp);
        assert!(
            !mcp.to_ascii_lowercase().contains("api_key"),
            "mcp.json must not carry API key material"
        );
    }

    let mut lut_bytes = 0u64;
    let mut lut_count = 0u32;
    for entry in fs::read_dir(root.join("assets/luts")).expect("luts dir") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("cube") {
            continue;
        }
        let text = fs::read_to_string(&path).expect("read lut");
        lut_bytes += text.len() as u64;
        lut_count += 1;
        assert_no_literal_secret(path.to_str().unwrap_or("lut"), &text);
        assert!(text.contains("LUT_3D_SIZE"));
    }
    assert!(lut_count >= 3, "expected at least 3 curated LUTs, found {lut_count}");
    assert!(lut_bytes < 1_048_576, "LUT pack is {lut_bytes} bytes");
}
