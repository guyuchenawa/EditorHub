//! S09: every plugin manifest and sandboxed effect, plus the redacted
//! `InMemoryCredentialStore` debug regression.

use std::fs;
use std::path::PathBuf;

use nle_plugin::{
    load_script_effects_from_dir, render_template_string, CredentialStore, InMemoryCredentialStore,
    PluginManifest, ScriptEffectManifest, TemplateContext, MAX_SCRIPT_OPS,
};
use serde_json::{Map, Value};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn assert_no_literal_secret(label: &str, text: &str) {
    let stripped = text.replace("{{api_key}}", "");
    assert!(
        !stripped.to_ascii_lowercase().contains("sk-"),
        "{label} contains a literal sk- token"
    );
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        walk_secrets(label, &value);
    }
}

fn walk_secrets(label: &str, value: &Value) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let key_l = key.to_ascii_lowercase();
                if matches!(key_l.as_str(), "api_key" | "apikey" | "secret" | "access_token") {
                    if let Value::String(s) = child {
                        assert!(
                            s.contains("{{") || s.is_empty(),
                            "{label} field {key} holds a literal credential"
                        );
                    }
                }
                walk_secrets(label, child);
            }
        }
        Value::Array(items) => {
            for child in items {
                walk_secrets(label, child);
            }
        }
        _ => {}
    }
}

#[test]
fn every_plugin_manifest_validates_without_secrets() {
    let dir = repo_root().join("plugins");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .expect("plugins")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    files.sort();
    assert!(files.len() >= 3, "expected curated manifests, found {}", files.len());

    let probe = "sk-s09-probe-must-not-be-stored";
    for path in &files {
        let raw = fs::read_to_string(path).expect("read manifest");
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("manifest");
        let manifest = PluginManifest::from_json_str(&raw).unwrap_or_else(|e| panic!("{name}: {e}"));
        manifest.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(manifest.schema_version, "1.0");
        assert!(!manifest.id.trim().is_empty());
        assert!(!manifest.default_base_url.trim().is_empty());
        assert!(!manifest.endpoints.submit.path.trim().is_empty());
        assert!(
            manifest.auth.value_template.contains("{{api_key}}"),
            "{name} must resolve the key at request time"
        );
        assert_no_literal_secret(name, &raw);
        assert!(!raw.contains(probe));

        let params: Map<String, Value> = manifest.default_params();
        let ctx = TemplateContext {
            api_key: Some(probe),
            base_url: &manifest.default_base_url,
            job_id: Some("job-s09"),
            params: &params,
            first_frame_base64: None,
            last_frame_base64: None,
        };
        let header = render_template_string(&manifest.auth.value_template, &ctx);
        assert!(header.contains(probe), "{name} auth template did not interpolate");
        let path_rendered = render_template_string(&manifest.endpoints.submit.path, &ctx);
        assert!(!path_rendered.contains("{{"), "{name} left a raw placeholder in the submit path");
    }
}

#[test]
fn every_script_effect_executes_inside_the_gas_limit() {
    let dir = repo_root().join("plugins/effects");
    let effects = load_script_effects_from_dir(&dir).expect("load effects");
    assert!(effects.len() >= 2, "expected sandboxed effects, found {}", effects.len());

    for entry in fs::read_dir(&dir).expect("effects dir") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let raw = fs::read_to_string(&path).expect("read effect");
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("effect");
        let effect = ScriptEffectManifest::from_json_str(&raw).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(effect.ops.len() <= MAX_SCRIPT_OPS, "{name} exceeds the gas limit");
        assert!(!effect.id.trim().is_empty());
        assert_no_literal_secret(name, &raw);

        let mut rgba = vec![96u8; 4 * 4 * 4];
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 200;
        }
        effect
            .execute_rgba8(&mut rgba, 4, 4, 1.0)
            .unwrap_or_else(|e| panic!("{name} execute: {e}"));
        assert!(rgba.chunks_exact(4).all(|px| px[3] == 200));
    }

    assert!(effects.iter().any(|e| e.id == "noir-halation-fx"));
    assert!(effects.iter().any(|e| e.id == "vintage-cinema-fx"));
}

#[test]
fn in_memory_credential_debug_redacts_stored_keys() {
    let secret = "sk-s09-debug-must-stay-redacted";
    let store = InMemoryCredentialStore::new();
    store
        .set_api_key("luma-ray-video", secret)
        .expect("store");
    let rendered = format!("{store:?}");
    assert!(rendered.contains("[REDACTED]"), "debug output was {rendered}");
    assert!(!rendered.contains(secret), "debug output leaked the key: {rendered}");
    assert!(!rendered.contains("luma-ray-video"), "debug output leaked the plugin id");

    let loaded = store
        .get_api_key("luma-ray-video")
        .expect("read")
        .expect("present");
    assert_eq!(loaded.expose_secret(), secret);
    assert_eq!(format!("{loaded:?}"), "[REDACTED]");
}
