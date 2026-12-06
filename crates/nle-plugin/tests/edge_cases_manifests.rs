//! CURSOR_04: every manifest parses, templates render, and no secret is stored.

use std::fs;
use std::path::PathBuf;

use nle_plugin::{render_template_string, PluginManifest, TemplateContext};
use serde_json::{Map, Value};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn every_manifest_renders_without_leaking_a_secret() {
    let dir = repo_root().join("plugins");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .expect("plugins")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    files.sort();
    assert!(files.len() >= 7, "found {}", files.len());

    let required = [
        "runway-gen3-video",
        "flux-pro-image",
        "elevenlabs-sfx-audio",
        "suno-music-audio",
    ];
    let probe = "sk-cursor04-probe-not-stored";
    let mut ids = Vec::new();
    for path in &files {
        let raw = fs::read_to_string(path).expect("read");
        assert!(!raw.contains(probe));
        assert!(!raw.replace("{{api_key}}", "").to_ascii_lowercase().contains("sk-"));
        let manifest = PluginManifest::from_json_str(&raw).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        manifest.validate().unwrap_or_else(|e| panic!("{}: {e}", manifest.id));
        assert!(manifest.auth.value_template.contains("{{api_key}}"));
        let params: Map<String, Value> = manifest.default_params();
        let ctx = TemplateContext {
            api_key: Some(probe),
            base_url: &manifest.default_base_url,
            job_id: Some("job-cursor04"),
            params: &params,
            first_frame_base64: None,
            last_frame_base64: None,
        };
        let header = render_template_string(&manifest.auth.value_template, &ctx);
        assert!(header.contains(probe), "{}", manifest.id);
        let submit = render_template_string(&manifest.endpoints.submit.path, &ctx);
        assert!(!submit.contains("{{"), "{}", manifest.id);
        if let Some(poll) = &manifest.endpoints.poll {
            let polled = render_template_string(&poll.path, &ctx);
            assert!(polled.contains("job-cursor04"), "{}", manifest.id);
        }
        ids.push(manifest.id);
    }
    for id in required {
        assert!(ids.iter().any(|got| got == id), "missing {id}");
    }
}
