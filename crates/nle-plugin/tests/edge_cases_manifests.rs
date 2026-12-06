//! Boundary checks for declarative AI plugin manifests (CURSOR_04 / Task 4).

use std::path::PathBuf;

use nle_plugin::{load_manifests_from_dir, PluginManifest};

fn plugins_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins")
}

#[test]
fn every_manifest_renders_without_leaking_a_secret() {
    let dir = plugins_dir();
    let manifests = load_manifests_from_dir(&dir).expect("load plugins/*.json");
    assert!(
        manifests.len() >= 5,
        "expected openai + 4 Task-4 manifests, got {}",
        manifests.len()
    );

    for m in &manifests {
        assert_eq!(m.schema_version, "1.0");
        assert!(!m.id.is_empty());
        assert!(
            m.auth.value_template.contains("{{api_key}}"),
            "{} auth must use {{{{api_key}}}}",
            m.id
        );
        let dump = serde_json::to_string(m).expect("serialize");
        assert!(!dump.contains("sk-"), "{} must not embed sk- secrets", m.id);
        assert!(
            !dump.contains("\"api_key\":\""),
            "{} must not embed literal api_key values",
            m.id
        );

        if let Some(poll) = &m.endpoints.poll {
            assert!(
                !poll.response_mapping.video_url.is_empty(),
                "{} poll.video_url required",
                m.id
            );
            assert!(
                !poll.status_values.pending.is_empty() && !poll.status_values.succeeded.is_empty(),
                "{} poll status_values incomplete",
                m.id
            );
        }
    }

    // Image / audio packs may advertise empty capabilities (video-only enum).
    let flux = manifests.iter().find(|m| m.id == "flux_pro_image").expect("flux");
    assert!(flux.capabilities.is_empty());
    let sfx = manifests
        .iter()
        .find(|m| m.id == "elevenlabs_sfx_audio")
        .expect("elevenlabs");
    assert!(sfx.auth.header_name.eq_ignore_ascii_case("xi-api-key"));
}

#[test]
fn malformed_manifest_json_is_rejected_cleanly() {
    assert!(PluginManifest::from_json_str("").is_err());
    assert!(PluginManifest::from_json_str("{").is_err());
    assert!(PluginManifest::from_json_str(r#"{"schema_version":"9.9","id":"x","name":"x","version":"1","default_base_url":"https://x","auth":{"type":"bearer_header","header_name":"Authorization","value_template":"Bearer {{api_key}}"},"endpoints":{"submit":{"method":"POST","path":"/x","body_template":{},"response_mapping":{}}}}"#).is_err());
    assert!(PluginManifest::from_json_str(r#"{"schema_version":"1.0","id":"","name":"x","version":"1","default_base_url":"https://x","auth":{"type":"bearer_header","header_name":"Authorization","value_template":"Bearer {{api_key}}"},"endpoints":{"submit":{"method":"POST","path":"/x","body_template":{},"response_mapping":{}}}}"#).is_err());
}
