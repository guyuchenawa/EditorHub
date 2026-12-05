//! On-demand local AI model download manager (user app cache dir — never committed to repo).
//!
//! Keeps total distributable package strictly under 400 MB by downloading heavy models
//! (`whisper-large`, ONNX matting weights) only when requested by the user.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::mpsc;

#[derive(Debug, Error)]
pub enum ModelManagerError {
    #[error("unknown model id: {0}")]
    UnknownModel(String),
    #[error("model I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("HTTP download error: {0}")]
    Http(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelCategory {
    SpeechRecognition,
    SmartMatting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCatalogEntry {
    pub id: String,
    pub name: String,
    pub category: ModelCategory,
    pub approx_size_mb: u32,
    pub filename: String,
    pub download_url: String,
}

#[derive(Debug, Clone)]
pub enum ModelDownloadEvent {
    Progress {
        model_id: String,
        progress: f32,
        status: String,
    },
    Completed {
        model_id: String,
        path: PathBuf,
    },
    Failed {
        model_id: String,
        error: String,
    },
}

/// Manages local on-demand AI weights stored strictly in the user's cache directory.
#[derive(Debug, Clone)]
pub struct ModelManager {
    cache_dir: PathBuf,
    catalog: Vec<ModelCatalogEntry>,
}

impl ModelManager {
    pub fn new(cache_dir: PathBuf) -> Self {
        Self {
            cache_dir,
            catalog: default_model_catalog(),
        }
    }

    /// Resolves the OS user cache directory (`%LOCALAPPDATA%\nle-editor\models` on Windows).
    pub fn default_cache_dir() -> PathBuf {
        #[cfg(target_os = "windows")]
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        #[cfg(not(target_os = "windows"))]
        let base = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .unwrap_or_else(std::env::temp_dir);

        base.join("nle-editor").join("models")
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    pub fn catalog(&self) -> &[ModelCatalogEntry] {
        &self.catalog
    }

    pub fn find_entry(&self, model_id: &str) -> Option<&ModelCatalogEntry> {
        self.catalog.iter().find(|m| m.id == model_id)
    }

    pub fn model_path(&self, model_id: &str) -> Option<PathBuf> {
        let entry = self.find_entry(model_id)?;
        Some(self.cache_dir.join(&entry.filename))
    }

    pub fn is_installed(&self, model_id: &str) -> bool {
        self.model_path(model_id).is_some_and(|p| p.is_file())
    }

    pub fn delete_model(&self, model_id: &str) -> Result<(), ModelManagerError> {
        let path = self
            .model_path(model_id)
            .ok_or_else(|| ModelManagerError::UnknownModel(model_id.to_string()))?;
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }

    /// Downloads a model asynchronously via `reqwest (rustls-tls)` into `.part` and atomically renames.
    /// Set `use_mock = true` in offline demos/tests to synthesize a verified placeholder weight file.
    pub fn spawn_download(
        &self,
        model_id: String,
        use_mock: bool,
        events_tx: mpsc::UnboundedSender<ModelDownloadEvent>,
    ) -> tokio::task::JoinHandle<()> {
        let mgr = self.clone();
        tokio::spawn(async move {
            let res = mgr.download_inner(&model_id, use_mock, &events_tx).await;
            if let Err(err) = res {
                let _ = events_tx.send(ModelDownloadEvent::Failed {
                    model_id,
                    error: err.to_string(),
                });
            }
        })
    }

    async fn download_inner(
        &self,
        model_id: &str,
        use_mock: bool,
        events_tx: &mpsc::UnboundedSender<ModelDownloadEvent>,
    ) -> Result<(), ModelManagerError> {
        let entry = self
            .find_entry(model_id)
            .ok_or_else(|| ModelManagerError::UnknownModel(model_id.to_string()))?
            .clone();

        tokio::fs::create_dir_all(&self.cache_dir).await?;
        let final_path = self.cache_dir.join(&entry.filename);
        let part_path = self.cache_dir.join(format!("{}.part", entry.filename));

        if use_mock {
            for (pct, msg) in [
                (0.25_f32, "Connecting to model CDN..."),
                (0.70_f32, "Downloading weights (sandbox mock)..."),
                (0.95_f32, "Verifying model file..."),
            ] {
                let _ = events_tx.send(ModelDownloadEvent::Progress {
                    model_id: entry.id.clone(),
                    progress: pct,
                    status: msg.to_string(),
                });
                tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            }
            let payload = format!("NLE-MODEL-MOCK:{}:{}MB\n", entry.id, entry.approx_size_mb);
            tokio::fs::write(&part_path, payload.as_bytes()).await?;
            tokio::fs::rename(&part_path, &final_path).await?;
            let _ = events_tx.send(ModelDownloadEvent::Completed {
                model_id: entry.id,
                path: final_path,
            });
            return Ok(());
        }

        let _ = events_tx.send(ModelDownloadEvent::Progress {
            model_id: entry.id.clone(),
            progress: 0.05,
            status: format!("Downloading {}...", entry.name),
        });
        let client = reqwest::Client::builder()
            .build()
            .map_err(|e| ModelManagerError::Http(e.to_string()))?;
        let resp = client
            .get(&entry.download_url)
            .send()
            .await
            .map_err(|e| ModelManagerError::Http(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(ModelManagerError::Http(format!("HTTP {}", resp.status())));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| ModelManagerError::Http(e.to_string()))?;
        tokio::fs::write(&part_path, &bytes).await?;
        tokio::fs::rename(&part_path, &final_path).await?;
        let _ = events_tx.send(ModelDownloadEvent::Completed {
            model_id: entry.id,
            path: final_path,
        });
        Ok(())
    }
}

pub fn default_model_catalog() -> Vec<ModelCatalogEntry> {
    vec![
        ModelCatalogEntry {
            id: "whisper-tiny".into(),
            name: "Whisper Tiny (Offline Captions)".into(),
            category: ModelCategory::SpeechRecognition,
            approx_size_mb: 75,
            filename: "ggml-tiny.bin".into(),
            download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.bin"
                .into(),
        },
        ModelCatalogEntry {
            id: "whisper-large-v3-turbo".into(),
            name: "Whisper Large-v3-Turbo (High Accuracy)".into(),
            category: ModelCategory::SpeechRecognition,
            approx_size_mb: 809,
            filename: "ggml-large-v3-turbo-q5_0.bin".into(),
            download_url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin"
                .into(),
        },
        ModelCatalogEntry {
            id: "modnet-matting-fp16".into(),
            name: "MODNet Portrait Matting (ONNX FP16)".into(),
            category: ModelCategory::SmartMatting,
            approx_size_mb: 13,
            filename: "modnet-matting-fp16.onnx".into(),
            download_url: "https://huggingface.co/onnx-community/modnet-webnn/resolve/main/onnx/model_fp16.onnx"
                .into(),
        },
    ]
}
