//! Declarative AI video plugin manifest schema, template interpolation, and JSONPath extraction.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

pub const SUPPORTED_SCHEMA_VERSION: &str = "1.0";

#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("failed to read manifest file: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid manifest JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("manifest validation failed: {0}")]
    Validation(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginCapability {
    TextToVideo,
    ImageToVideo,
    FirstLastFrame,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthConfig {
    #[serde(rename = "type")]
    pub auth_type: String,
    pub header_name: String,
    pub value_template: String,
    #[serde(default = "default_true")]
    pub required: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmitResponseMapping {
    pub job_id: Option<String>,
    pub status: Option<String>,
    pub video_url: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubmitEndpoint {
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    pub body_template: Value,
    pub response_mapping: SubmitResponseMapping,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollResponseMapping {
    pub status: String,
    pub progress: Option<String>,
    pub video_url: String,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusValues {
    pub pending: Vec<String>,
    pub succeeded: Vec<String>,
    pub failed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollEndpoint {
    pub method: String,
    pub path: String,
    pub interval_ms: u64,
    pub timeout_secs: u64,
    pub response_mapping: PollResponseMapping,
    pub status_values: StatusValues,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndpointsConfig {
    pub submit: SubmitEndpoint,
    pub poll: Option<PollEndpoint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParameterType {
    Select,
    Text,
    MultilineText,
    SliderInt,
    SliderFloat,
    IntOptional,
    Bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParameterField {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: ParameterType,
    #[serde(default)]
    pub default: Value,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub allow_custom: bool,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub schema_version: String,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub capabilities: Vec<PluginCapability>,
    pub default_base_url: String,
    pub auth: AuthConfig,
    pub endpoints: EndpointsConfig,
    #[serde(default)]
    pub parameters: Vec<ParameterField>,
}

impl PluginManifest {
    pub fn from_json_str(json: &str) -> Result<Self, ManifestError> {
        let manifest: Self = serde_json::from_str(json)?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn from_file(path: &Path) -> Result<Self, ManifestError> {
        let text = fs::read_to_string(path)?;
        Self::from_json_str(&text)
    }

    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.schema_version != SUPPORTED_SCHEMA_VERSION {
            return Err(ManifestError::Validation(format!(
                "unsupported schema_version '{}', expected '{}'",
                self.schema_version, SUPPORTED_SCHEMA_VERSION
            )));
        }
        if self.id.trim().is_empty() {
            return Err(ManifestError::Validation("plugin id cannot be empty".into()));
        }
        if self.default_base_url.trim().is_empty() {
            return Err(ManifestError::Validation(
                "default_base_url cannot be empty".into(),
            ));
        }
        if self.endpoints.submit.path.trim().is_empty() {
            return Err(ManifestError::Validation(
                "submit endpoint path cannot be empty".into(),
            ));
        }
        Ok(())
    }

    /// Produces default parameter values keyed by `ParameterField::key`.
    pub fn default_params(&self) -> Map<String, Value> {
        let mut map = Map::new();
        for field in &self.parameters {
            map.insert(field.key.clone(), field.default.clone());
        }
        map
    }
}

/// Loads and validates all `*.json` plugin manifests from a directory.
pub fn load_manifests_from_dir(dir: &Path) -> Result<Vec<PluginManifest>, ManifestError> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut manifests = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            manifests.push(PluginManifest::from_file(&path)?);
        }
    }
    manifests.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(manifests)
}

/// Context passed into template interpolation when building HTTP URLs, headers, and bodies.
#[derive(Debug)]
pub struct TemplateContext<'a> {
    pub api_key: Option<&'a str>,
    pub base_url: &'a str,
    pub job_id: Option<&'a str>,
    pub params: &'a Map<String, Value>,
    pub first_frame_base64: Option<&'a str>,
    pub last_frame_base64: Option<&'a str>,
}

impl<'a> TemplateContext<'a> {
    fn resolve_token(&self, token: &str) -> Option<Value> {
        if token == "api_key" {
            return self.api_key.map(|s| Value::String(s.to_string()));
        }
        if token == "base_url" {
            return Some(Value::String(self.base_url.trim_end_matches('/').to_string()));
        }
        if token == "job_id" {
            return self.job_id.map(|s| Value::String(s.to_string()));
        }
        if token == "input.first_frame_base64" {
            return self.first_frame_base64.map(|s| Value::String(s.to_string()));
        }
        if token == "input.last_frame_base64" {
            return self.last_frame_base64.map(|s| Value::String(s.to_string()));
        }
        if let Some(param_key) = token.strip_prefix("param.") {
            return self.params.get(param_key).cloned();
        }
        None
    }
}

/// Interpolates `{{token}}` placeholders inside a string (used for URLs and headers).
pub fn render_template_string(template: &str, ctx: &TemplateContext<'_>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        if let Some(end) = after_open.find("}}") {
            let token = after_open[..end].trim();
            if let Some(val) = ctx.resolve_token(token) {
                match val {
                    Value::String(s) => out.push_str(&s),
                    Value::Null => {}
                    other => out.push_str(&other.to_string()),
                }
            }
            rest = &after_open[end + 2..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

/// Recursively renders a JSON request body template, preserving typed numbers/bools for exact
/// `"{{param.x}}"` tokens and omitting object keys whose value resolves to `null`.
pub fn render_json_template(template: &Value, ctx: &TemplateContext<'_>) -> Value {
    match template {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.starts_with("{{") && trimmed.ends_with("}}") && trimmed.matches("{{").count() == 1 {
                let token = &trimmed[2..trimmed.len() - 2].trim();
                ctx.resolve_token(token).unwrap_or(Value::Null)
            } else {
                Value::String(render_template_string(s, ctx))
            }
        }
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|v| render_json_template(v, ctx))
                .filter(|v| !v.is_null())
                .collect(),
        ),
        Value::Object(obj) => {
            let mut out = Map::new();
            for (k, v) in obj {
                let rendered = render_json_template(v, ctx);
                if !rendered.is_null() {
                    out.insert(k.clone(), rendered);
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

/// Lightweight deterministic JSONPath extractor supporting `$.a.b[0].c` syntax.
pub fn extract_json_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let trimmed = path.trim();
    let mut current = root;
    let body = trimmed
        .strip_prefix("$.")
        .or_else(|| trimmed.strip_prefix('$'))
        .unwrap_or(trimmed);

    if body.is_empty() {
        return Some(current);
    }

    for segment in body.split('.') {
        if segment.is_empty() {
            continue;
        }
        // Handle optional array indices like `data[0]` or `[0]`
        let mut remainder = segment;
        if let Some(bracket_pos) = remainder.find('[') {
            let key = &remainder[..bracket_pos];
            if !key.is_empty() {
                current = current.get(key)?;
            }
            remainder = &remainder[bracket_pos..];
            while remainder.starts_with('[') {
                let close = remainder.find(']')?;
                let idx_str = &remainder[1..close];
                let idx: usize = idx_str.parse().ok()?;
                current = current.get(idx)?;
                remainder = &remainder[close + 1..];
            }
        } else {
            current = current.get(remainder)?;
        }
    }

    Some(current)
}
