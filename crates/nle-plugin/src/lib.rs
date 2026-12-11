//! Declarative AI video plugin engine: JSON manifest parser, dynamic parameter schema,
//! OS `keyring` credential store with strict redaction, and `tokio` + `reqwest (rustls-tls)`
//! async job pipeline.

pub mod credentials;
pub mod frame_capture;
pub mod manifest;
pub mod model_manager;
pub mod model_registry;
pub mod runner;
pub mod script_host;

pub use credentials::{
    redact_headers_for_log, CredentialError, CredentialStore, InMemoryCredentialStore,
    OsKeyringStore, SecretKey,
};
pub use frame_capture::{
    encode_base64, encode_rgba8_to_base64_png, encode_rgba8_to_png_bytes, FrameEncodeError,
};
pub use manifest::{
    extract_json_path, load_manifests_from_dir, render_json_template, render_template_string,
    AuthConfig, EndpointsConfig, ManifestError, ParameterField, ParameterType, PluginCapability,
    PluginManifest, PollEndpoint, SubmitEndpoint, TemplateContext, SUPPORTED_SCHEMA_VERSION,
};
pub use model_manager::{
    default_model_catalog, ModelCatalogEntry, ModelCategory, ModelDownloadEvent, ModelManager,
    ModelManagerError,
};
pub use model_registry::{
    chat_with_tools, fetch_models, LlmMessage, LlmToolCall, LlmTurnResponse, ModelRegistryError,
};
pub use runner::{AiJobEvent, AiJobRequest, AiJobRunner, PluginRunError};
pub use script_host::{
    load_script_effects_from_dir, ScriptEffectManifest, ScriptEffectOp, ScriptHostError,
    MAX_SCRIPT_OPS,
};

pub const MANIFEST_SCHEMA_VERSION: &str = SUPPORTED_SCHEMA_VERSION;

pub fn crate_name() -> &'static str {
    "nle-plugin"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::Arc;

    use nle_core::{
        AddClipCommand, AiGenerationMetadata, AiGenerationMode, Clip, ClipKind, Project,
        SwapPlaceholderToMediaCommand, UndoStack, TICKS_PER_SECOND,
    };
    use tokio::sync::mpsc;
    use uuid::Uuid;

    fn sample_manifest() -> PluginManifest {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins/openai_compat_video.json");
        PluginManifest::from_file(&path).expect("load reference manifest")
    }

    #[test]
    fn parses_reference_manifest_and_renders_templates() {
        let manifest = sample_manifest();
        assert_eq!(manifest.id, "veo-compat-provider");
        assert_eq!(manifest.parameters.len(), 5);

        let mut params = manifest.default_params();
        params.insert("prompt".into(), serde_json::json!("Neon cyberpunk Tokyo rain"));
        let ctx = TemplateContext {
            api_key: Some("sk-super-secret-123"),
            base_url: "https://proxy.my-studio.local/v1/",
            job_id: Some("job_42"),
            params: &params,
            first_frame_base64: None,
            last_frame_base64: None,
        };

        let rendered_body = render_json_template(&manifest.endpoints.submit.body_template, &ctx);
        assert_eq!(rendered_body["model"], "veo-2.0");
        assert_eq!(rendered_body["prompt"], "Neon cyberpunk Tokyo rain");
        assert_eq!(rendered_body["duration"], 5);
        // Optional null fields (seed, image_base64, last_frame_base64) are cleanly pruned
        assert!(rendered_body.get("seed").is_none());
        assert!(rendered_body.get("image_base64").is_none());

        let poll_path = render_template_string(
            &manifest.endpoints.poll.as_ref().unwrap().path,
            &ctx,
        );
        assert_eq!(poll_path, "/videos/generations/job_42");
    }

    #[test]
    fn json_path_extraction_and_secret_redaction() {
        let payload = serde_json::json!({
            "id": "vid_999",
            "status": "succeeded",
            "data": [{ "url": "https://cdn.example.com/out.mp4" }],
            "output": { "video_url": "https://cdn.example.com/final.mp4" }
        });
        assert_eq!(
            extract_json_path(&payload, "$.id").and_then(|v| v.as_str()),
            Some("vid_999")
        );
        assert_eq!(
            extract_json_path(&payload, "$.data[0].url").and_then(|v| v.as_str()),
            Some("https://cdn.example.com/out.mp4")
        );
        assert_eq!(
            extract_json_path(&payload, "$.output.video_url").and_then(|v| v.as_str()),
            Some("https://cdn.example.com/final.mp4")
        );

        let secret = SecretKey::new("sk-live-do-not-leak");
        assert_eq!(format!("{secret:?}"), "[REDACTED]");
        assert_eq!(format!("{secret}"), "[REDACTED]");

        let mut headers = BTreeMap::new();
        headers.insert("Authorization".into(), "Bearer sk-live-do-not-leak".into());
        headers.insert("Content-Type".into(), "application/json".into());
        let safe = redact_headers_for_log(&headers, Some("Authorization"));
        assert_eq!(safe["Authorization"], "[REDACTED]");
        assert_eq!(safe["Content-Type"], "application/json");
    }

    #[tokio::test]
    async fn end_to_end_mock_generation_and_placeholder_hotswap() {
        let manifest = sample_manifest();
        let creds = Arc::new(InMemoryCredentialStore::new());
        creds
            .set_api_key(&manifest.id, "sk-test-mock-key")
            .expect("store key");
        let runner = AiJobRunner::new(creds).expect("create runner");

        let mut project = Project::new("Plugin Integration Test");
        let mut history = UndoStack::default();
        let v2 = project.active_sequence().tracks[1].id;

        let mut params = manifest.default_params();
        params.insert("prompt".into(), serde_json::json!("Cinematic ocean cliff"));
        params.insert("duration".into(), serde_json::json!(4));

        let job_id = Uuid::new_v4();
        let meta = AiGenerationMetadata {
            plugin_id: manifest.id.clone(),
            model: "veo-2.0".into(),
            prompt: "Cinematic ocean cliff".into(),
            params: serde_json::Value::Object(params.clone()),
            seed: None,
            mode: AiGenerationMode::TextToVideo,
            reference_frames: vec![],
        };
        let placeholder = Clip::new_placeholder(
            "AI: Ocean Cliff",
            0,
            4 * TICKS_PER_SECOND,
            job_id,
            meta,
        );
        let clip_id = placeholder.id;
        history
            .execute(&mut project, Box::new(AddClipCommand::new(v2, placeholder)))
            .expect("insert placeholder");

        let out_dir = std::env::temp_dir().join(format!("nle_plugin_test_{}", job_id.simple()));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let handle = runner.spawn_job(
            AiJobRequest {
                clip_id,
                job_id,
                manifest,
                base_url_override: None,
                params,
                mode: AiGenerationMode::TextToVideo,
                first_frame_base64: None,
                last_frame_base64: None,
                output_dir: out_dir.clone(),
                use_mock_transport: true,
            },
            tx,
        );

        let mut progress_updates = 0usize;
        let mut completed = false;
        while let Some(evt) = rx.recv().await {
            match evt {
                AiJobEvent::Progress {
                    clip_id: cid,
                    progress,
                    status_message,
                    ..
                } => {
                    progress_updates += 1;
                    assert!(project
                        .active_sequence_mut()
                        .update_placeholder_progress(cid, progress, status_message));
                }
                AiJobEvent::Completed {
                    clip_id: cid,
                    asset_path,
                    duration_ticks,
                    ..
                } => {
                    history
                        .execute(
                            &mut project,
                            Box::new(SwapPlaceholderToMediaCommand::new(
                                cid,
                                asset_path,
                                duration_ticks,
                            )),
                        )
                        .expect("hot-swap");
                    completed = true;
                    break;
                }
                AiJobEvent::Failed { error_message, .. } => {
                    panic!("mock job failed unexpectedly: {error_message}");
                }
            }
        }
        handle.await.expect("join task");
        let _ = std::fs::remove_dir_all(&out_dir);

        assert!(progress_updates >= 3);
        assert!(completed);
        let (_, clip) = project.active_sequence().find_clip(clip_id).expect("clip");
        assert!(matches!(clip.kind, ClipKind::Media(_)));
    }

    #[tokio::test]
    async fn phase4_on_demand_model_download_and_sandboxed_script_effect() {
        let cache_dir = std::env::temp_dir().join(format!("nle_models_test_{}", Uuid::new_v4().simple()));
        let mgr = ModelManager::new(cache_dir.clone());
        assert!(!mgr.is_installed("modnet-matting-fp16"));

        let (tx, mut rx) = mpsc::unbounded_channel();
        let h = mgr.spawn_download("modnet-matting-fp16".into(), true, tx);
        let mut completed = false;
        while let Some(evt) = rx.recv().await {
            if let ModelDownloadEvent::Completed { path, .. } = evt {
                assert!(path.is_file());
                completed = true;
                break;
            }
        }
        h.await.unwrap();
        assert!(completed && mgr.is_installed("modnet-matting-fp16"));
        mgr.delete_model("modnet-matting-fp16").unwrap();
        assert!(!mgr.is_installed("modnet-matting-fp16"));
        let _ = std::fs::remove_dir_all(&cache_dir);

        // Sandboxed script effect manifest load & execution + gas limit check
        let fx_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins/effects/vintage_cinema.json");
        let fx = ScriptEffectManifest::from_json_str(&std::fs::read_to_string(&fx_path).unwrap())
            .expect("load vintage script effect");
        let mut rgba = [120u8, 180, 220, 255, 200, 100, 50, 255];
        fx.execute_rgba8(&mut rgba, 2, 1, 1.0).expect("run fx");
        assert_ne!(rgba[0], 120); // sepia + contrast transformed pixel

        // Sandbox gas cap rejects > MAX_SCRIPT_OPS
        let bloated = ScriptEffectManifest {
            id: "too-big".into(),
            name: "Too Big".into(),
            version: "1.0".into(),
            description: String::new(),
            ops: vec![ScriptEffectOp::Invert { strength: 1.0 }; MAX_SCRIPT_OPS + 1],
        };
        assert!(bloated.validate().is_err());
    }
}
