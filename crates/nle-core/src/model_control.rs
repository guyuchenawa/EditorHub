use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ProviderProtocol {
    #[default]
    OpenAiCompat,
    GeminiCompat,
    AnthropicCompat,
    AsyncMediaPlugin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub enum ModelRole {
    AgentLlm,
    VideoGen,
    ImageGen,
    AudioGen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AiExecutionMode {
    #[default]
    Confirm,
    Auto,
}

/// Provider configuration. SECURITY: Never stores raw API keys — only `key_alias`
/// which maps to an entry in the OS `keyring`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelProviderConfig {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub protocol: ProviderProtocol,
    pub key_alias: String,
    pub custom_headers: BTreeMap<String, String>,
    pub timeout_secs: u64,
    pub cached_models: Vec<String>,
    pub manual_models: Vec<String>,
}

impl Default for ModelProviderConfig {
    fn default() -> Self {
        Self {
            id: "openai-compat".to_string(),
            name: "OpenAI Compatible".to_string(),
            base_url: "https://api.openai.com/v1".to_string(),
            protocol: ProviderProtocol::OpenAiCompat,
            key_alias: "provider:openai-compat".to_string(),
            custom_headers: BTreeMap::new(),
            timeout_secs: 60,
            cached_models: vec!["gpt-4o-mini".to_string()],
            manual_models: Vec::new(),
        }
    }
}

impl ModelProviderConfig {
    /// Returns deduplicated union of cached `/models` and user-added manual models.
    pub fn all_models(&self) -> Vec<String> {
        let mut out = self.cached_models.clone();
        for m in &self.manual_models {
            if !m.trim().is_empty() && !out.contains(m) {
                out.push(m.clone());
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelSlotBinding {
    pub role: ModelRole,
    pub provider_id: String,
    pub model_id: String,
    pub temperature: f32,
    pub max_tokens: u32,
    pub resolution: String,
    pub duration_secs: u32,
}

impl Default for ModelSlotBinding {
    fn default() -> Self {
        Self {
            role: ModelRole::AgentLlm,
            provider_id: "openai-compat".to_string(),
            model_id: "gpt-4o-mini".to_string(),
            temperature: 0.2,
            max_tokens: 2048,
            resolution: "1280x720".to_string(),
            duration_secs: 5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelControlSettings {
    pub providers: Vec<ModelProviderConfig>,
    pub slots: Vec<ModelSlotBinding>,
    pub execution_mode: AiExecutionMode,
}

impl Default for ModelControlSettings {
    fn default() -> Self {
        Self {
            providers: vec![
                ModelProviderConfig::default(),
                ModelProviderConfig {
                    id: "gemini-compat".to_string(),
                    name: "Google Gemini".to_string(),
                    base_url: "https://generativelanguage.googleapis.com/v1beta".to_string(),
                    protocol: ProviderProtocol::GeminiCompat,
                    key_alias: "provider:gemini-compat".to_string(),
                    custom_headers: BTreeMap::new(),
                    timeout_secs: 60,
                    cached_models: vec!["gemini-2.5-flash".to_string()],
                    manual_models: Vec::new(),
                },
            ],
            slots: vec![
                ModelSlotBinding {
                    role: ModelRole::AgentLlm,
                    provider_id: "openai-compat".to_string(),
                    model_id: "gpt-4o-mini".to_string(),
                    ..Default::default()
                },
                ModelSlotBinding {
                    role: ModelRole::VideoGen,
                    provider_id: "openai-compat".to_string(),
                    model_id: "veo-2.0".to_string(),
                    ..Default::default()
                },
                ModelSlotBinding {
                    role: ModelRole::ImageGen,
                    provider_id: "openai-compat".to_string(),
                    model_id: "gpt-image-1".to_string(),
                    ..Default::default()
                },
                ModelSlotBinding {
                    role: ModelRole::AudioGen,
                    provider_id: "openai-compat".to_string(),
                    model_id: "tts-1".to_string(),
                    ..Default::default()
                },
            ],
            execution_mode: AiExecutionMode::Confirm,
        }
    }
}

impl ModelControlSettings {
    pub fn slot(&self, role: ModelRole) -> Option<&ModelSlotBinding> {
        self.slots.iter().find(|s| s.role == role)
    }

    pub fn slot_mut(&mut self, role: ModelRole) -> &mut ModelSlotBinding {
        if let Some(pos) = self.slots.iter().position(|s| s.role == role) {
            return &mut self.slots[pos];
        }
        self.slots.push(ModelSlotBinding {
            role,
            ..Default::default()
        });
        self.slots.last_mut().unwrap()
    }

    pub fn provider(&self, id: &str) -> Option<&ModelProviderConfig> {
        self.providers.iter().find(|p| p.id == id)
    }
}
