//! Non-blocking tokio async AI video generation runner with declarative HTTP and Mock transports.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nle_core::{AiGenerationMode, ClipId, TimeTicks, TICKS_PER_SECOND};
use serde_json::{Map, Value};
use thiserror::Error;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::credentials::{redact_headers_for_log, CredentialStore};
use crate::manifest::{
    extract_json_path, render_json_template, render_template_string, PluginManifest,
    TemplateContext,
};

#[derive(Debug, Error)]
pub enum PluginRunError {
    #[error("API key not configured for plugin '{0}'")]
    MissingApiKey(String),
    #[error("credential store error: {0}")]
    Credential(String),
    #[error("HTTP request error: {0}")]
    Http(String),
    #[error("unexpected provider response: {0}")]
    InvalidResponse(String),
    #[error("provider generation failed: {0}")]
    ProviderFailed(String),
    #[error("generation timed out after {0}s")]
    Timeout(u64),
    #[error("failed writing generated media to disk: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct AiJobRequest {
    pub clip_id: ClipId,
    pub job_id: Uuid,
    pub manifest: PluginManifest,
    pub base_url_override: Option<String>,
    pub params: Map<String, Value>,
    pub mode: AiGenerationMode,
    pub first_frame_base64: Option<String>,
    pub last_frame_base64: Option<String>,
    pub output_dir: PathBuf,
    pub use_mock_transport: bool,
}

#[derive(Debug, Clone)]
pub enum AiJobEvent {
    Progress {
        clip_id: ClipId,
        job_id: Uuid,
        progress: f32,
        status_message: String,
    },
    Completed {
        clip_id: ClipId,
        job_id: Uuid,
        asset_path: String,
        duration_ticks: Option<TimeTicks>,
    },
    Failed {
        clip_id: ClipId,
        job_id: Uuid,
        error_message: String,
    },
}

/// Asynchronous AI generation job orchestrator backed by `tokio` and `reqwest (rustls-tls)`.
#[derive(Clone)]
pub struct AiJobRunner {
    http: reqwest::Client,
    credentials: Arc<dyn CredentialStore>,
}

impl AiJobRunner {
    pub fn new(credentials: Arc<dyn CredentialStore>) -> Result<Self, PluginRunError> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| PluginRunError::Http(e.to_string()))?;
        Ok(Self { http, credentials })
    }

    pub fn spawn_job(
        &self,
        req: AiJobRequest,
        events_tx: mpsc::UnboundedSender<AiJobEvent>,
    ) -> tokio::task::JoinHandle<()> {
        let runner = self.clone();
        tokio::spawn(async move {
            let clip_id = req.clip_id;
            let job_id = req.job_id;
            let res = if req.use_mock_transport {
                runner.run_mock_job(&req, &events_tx).await
            } else {
                runner.run_http_job(&req, &events_tx).await
            };

            if let Err(err) = res {
                let _ = events_tx.send(AiJobEvent::Failed {
                    clip_id,
                    job_id,
                    error_message: err.to_string(),
                });
            }
        })
    }

    async fn run_mock_job(
        &self,
        req: &AiJobRequest,
        events_tx: &mpsc::UnboundedSender<AiJobEvent>,
    ) -> Result<(), PluginRunError> {
        // Validate credential presence if manifest requires auth
        if req.manifest.auth.required {
            let key = self
                .credentials
                .get_api_key(&req.manifest.id)
                .map_err(|e| PluginRunError::Credential(e.to_string()))?;
            if key.as_ref().is_none_or(|k| k.expose_secret().trim().is_empty()) {
                return Err(PluginRunError::MissingApiKey(req.manifest.id.clone()));
            }
        }

        let stages = [
            (0.15_f32, "Submitting job to provider..."),
            (0.45_f32, "Generating video latents..."),
            (0.80_f32, "Decoding & downloading media..."),
            (0.95_f32, "Saving to generated_media/..."),
        ];
        for (pct, msg) in stages {
            let _ = events_tx.send(AiJobEvent::Progress {
                clip_id: req.clip_id,
                job_id: req.job_id,
                progress: pct,
                status_message: msg.to_string(),
            });
            tokio::time::sleep(Duration::from_millis(60)).await;
        }

        tokio::fs::create_dir_all(&req.output_dir).await?;
        let duration_secs = req
            .params
            .get("duration")
            .and_then(Value::as_i64)
            .unwrap_or(5)
            .clamp(1, 60);

        // Save generation receipt sidecar to generated_media/ and return a synthetic playable URI
        // when FFmpeg is absent or an actual local asset path in production downloads.
        let receipt_path = req
            .output_dir
            .join(format!("ai_{}.meta.json", req.job_id.simple()));
        let receipt = serde_json::json!({
            "plugin_id": req.manifest.id,
            "job_id": req.job_id,
            "params": req.params,
            "mock": true
        });
        tokio::fs::write(&receipt_path, serde_json::to_vec_pretty(&receipt).unwrap_or_default())
            .await?;

        let playable_uri = format!(
            "synthetic://bars?w=640&h=360&fps=30&dur={duration_secs}"
        );
        let _ = events_tx.send(AiJobEvent::Completed {
            clip_id: req.clip_id,
            job_id: req.job_id,
            asset_path: playable_uri,
            duration_ticks: Some(duration_secs * TICKS_PER_SECOND),
        });
        Ok(())
    }

    async fn run_http_job(
        &self,
        req: &AiJobRequest,
        events_tx: &mpsc::UnboundedSender<AiJobEvent>,
    ) -> Result<(), PluginRunError> {
        let secret = self
            .credentials
            .get_api_key(&req.manifest.id)
            .map_err(|e| PluginRunError::Credential(e.to_string()))?;
        if req.manifest.auth.required
            && secret
                .as_ref()
                .is_none_or(|k| k.expose_secret().trim().is_empty())
        {
            return Err(PluginRunError::MissingApiKey(req.manifest.id.clone()));
        }

        let base_url = req
            .base_url_override
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&req.manifest.default_base_url)
            .trim_end_matches('/');

        let api_key_str = secret.as_ref().map(|s| s.expose_secret());
        let submit_ctx = TemplateContext {
            api_key: api_key_str,
            base_url,
            job_id: None,
            params: &req.params,
            first_frame_base64: req.first_frame_base64.as_deref(),
            last_frame_base64: req.last_frame_base64.as_deref(),
        };

        let submit_url = format!(
            "{base_url}{}",
            render_template_string(&req.manifest.endpoints.submit.path, &submit_ctx)
        );
        let submit_body = render_json_template(&req.manifest.endpoints.submit.body_template, &submit_ctx);
        let headers = build_request_headers(
            &req.manifest.endpoints.submit.headers,
            &req.manifest.auth,
            &submit_ctx,
        );
        let safe_headers =
            redact_headers_for_log(&headers, Some(&req.manifest.auth.header_name));
        tracing::info!(
            plugin_id = %req.manifest.id,
            url = %submit_url,
            headers = ?safe_headers,
            "submitting AI video generation job"
        );

        let _ = events_tx.send(AiJobEvent::Progress {
            clip_id: req.clip_id,
            job_id: req.job_id,
            progress: 0.1,
            status_message: "Submitting request...".to_string(),
        });

        let mut builder = self.http.post(&submit_url).json(&submit_body);
        for (k, v) in &headers {
            builder = builder.header(k, v);
        }
        let resp = builder
            .send()
            .await
            .map_err(|e| PluginRunError::Http(e.to_string()))?;
        let status_code = resp.status();
        let json: Value = resp
            .json()
            .await
            .map_err(|e| PluginRunError::InvalidResponse(e.to_string()))?;

        if !status_code.is_success() {
            let err_msg = req
                .manifest
                .endpoints
                .submit
                .response_mapping
                .error_message
                .as_deref()
                .and_then(|p| extract_json_path(&json, p))
                .and_then(Value::as_str)
                .unwrap_or("HTTP error from AI provider");
            return Err(PluginRunError::ProviderFailed(format!(
                "{status_code}: {err_msg}"
            )));
        }

        // Direct synchronous response if video_url is already present
        if let Some(url_path) = &req.manifest.endpoints.submit.response_mapping.video_url {
            if let Some(video_url) = extract_json_path(&json, url_path).and_then(Value::as_str) {
                let saved = self
                    .download_video(video_url, &req.output_dir, req.job_id)
                    .await?;
                let _ = events_tx.send(AiJobEvent::Completed {
                    clip_id: req.clip_id,
                    job_id: req.job_id,
                    asset_path: saved.to_string_lossy().into_owned(),
                    duration_ticks: None,
                });
                return Ok(());
            }
        }

        let poll_cfg = req.manifest.endpoints.poll.as_ref().ok_or_else(|| {
            PluginRunError::InvalidResponse(
                "manifest has no poll endpoint and submit returned no video_url".into(),
            )
        })?;
        let remote_job_id = req
            .manifest
            .endpoints
            .submit
            .response_mapping
            .job_id
            .as_deref()
            .and_then(|p| extract_json_path(&json, p))
            .and_then(Value::as_str)
            .ok_or_else(|| {
                PluginRunError::InvalidResponse("missing job_id in submit response".into())
            })?
            .to_string();

        let deadline = Instant::now() + Duration::from_secs(poll_cfg.timeout_secs.max(5));
        let poll_ctx = TemplateContext {
            api_key: api_key_str,
            base_url,
            job_id: Some(&remote_job_id),
            params: &req.params,
            first_frame_base64: None,
            last_frame_base64: None,
        };
        let poll_url = format!("{base_url}{}", render_template_string(&poll_cfg.path, &poll_ctx));
        let poll_headers = build_request_headers(&BTreeMap::new(), &req.manifest.auth, &poll_ctx);

        loop {
            if Instant::now() >= deadline {
                return Err(PluginRunError::Timeout(poll_cfg.timeout_secs));
            }
            tokio::time::sleep(Duration::from_millis(poll_cfg.interval_ms.max(200))).await;

            let mut p_builder = self.http.get(&poll_url);
            for (k, v) in &poll_headers {
                p_builder = p_builder.header(k, v);
            }
            let poll_resp = p_builder
                .send()
                .await
                .map_err(|e| PluginRunError::Http(e.to_string()))?;
            let poll_json: Value = poll_resp
                .json()
                .await
                .map_err(|e| PluginRunError::InvalidResponse(e.to_string()))?;

            let state = extract_json_path(&poll_json, &poll_cfg.response_mapping.status)
                .and_then(Value::as_str)
                .unwrap_or("unknown");

            if poll_cfg.status_values.succeeded.iter().any(|s| s == state) {
                let video_url = extract_json_path(&poll_json, &poll_cfg.response_mapping.video_url)
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        PluginRunError::InvalidResponse(
                            "completed response missing video_url".into(),
                        )
                    })?;
                let _ = events_tx.send(AiJobEvent::Progress {
                    clip_id: req.clip_id,
                    job_id: req.job_id,
                    progress: 0.9,
                    status_message: "Downloading video...".to_string(),
                });
                let saved = self
                    .download_video(video_url, &req.output_dir, req.job_id)
                    .await?;
                let _ = events_tx.send(AiJobEvent::Completed {
                    clip_id: req.clip_id,
                    job_id: req.job_id,
                    asset_path: saved.to_string_lossy().into_owned(),
                    duration_ticks: None,
                });
                return Ok(());
            }

            if poll_cfg.status_values.failed.iter().any(|s| s == state) {
                let msg = poll_cfg
                    .response_mapping
                    .error_message
                    .as_deref()
                    .and_then(|p| extract_json_path(&poll_json, p))
                    .and_then(Value::as_str)
                    .unwrap_or("AI video generation failed");
                return Err(PluginRunError::ProviderFailed(msg.to_string()));
            }

            let progress = poll_cfg
                .response_mapping
                .progress
                .as_deref()
                .and_then(|p| extract_json_path(&poll_json, p))
                .and_then(Value::as_f64)
                .map(|v| {
                    let norm = if v > 1.0 { v / 100.0 } else { v };
                    (norm as f32).clamp(0.1, 0.89)
                })
                .unwrap_or(0.5);

            let _ = events_tx.send(AiJobEvent::Progress {
                clip_id: req.clip_id,
                job_id: req.job_id,
                progress,
                status_message: format!("Status: {state}"),
            });
        }
    }

    async fn download_video(
        &self,
        url: &str,
        output_dir: &Path,
        job_id: Uuid,
    ) -> Result<PathBuf, PluginRunError> {
        tokio::fs::create_dir_all(output_dir).await?;
        let resp = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| PluginRunError::Http(e.to_string()))?;
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| PluginRunError::Http(e.to_string()))?;
        let file_path = output_dir.join(format!("ai_{}.mp4", job_id.simple()));
        tokio::fs::write(&file_path, &bytes).await?;
        Ok(file_path)
    }
}

fn build_request_headers(
    base_headers: &BTreeMap<String, String>,
    auth: &crate::manifest::AuthConfig,
    ctx: &TemplateContext<'_>,
) -> BTreeMap<String, String> {
    let mut headers = BTreeMap::new();
    for (k, v) in base_headers {
        headers.insert(k.clone(), render_template_string(v, ctx));
    }
    if ctx.api_key.is_some() && !auth.header_name.trim().is_empty() {
        headers.insert(
            auth.header_name.clone(),
            render_template_string(&auth.value_template, ctx),
        );
    }
    headers
}
