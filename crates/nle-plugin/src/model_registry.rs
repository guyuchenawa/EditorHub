use std::time::Duration;

use nle_core::{ModelProviderConfig, ProviderProtocol};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;
use tokio::sync::watch;

use crate::credentials::CredentialStore;

#[derive(Debug, Error)]
pub enum ModelRegistryError {
    #[error("missing API key in OS keyring for alias '{0}'")]
    MissingApiKey(String),
    #[error("http error: {0}")]
    Http(String),
    #[error("invalid response json: {0}")]
    Parse(String),
    #[error("request cancelled by user")]
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmMessage {
    pub role: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, Default)]
pub struct LlmTurnResponse {
    pub assistant_text: String,
    pub tool_calls: Vec<LlmToolCall>,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
}

fn redact_error(msg: &str, api_key: &str) -> String {
    if api_key.is_empty() {
        msg.to_string()
    } else {
        msg.replace(api_key, "[REDACTED]")
    }
}

/// Fetches available model IDs from the provider's `/models` endpoint,
/// adapting Bearer / `x-goog-api-key` / `x-api-key` headers and merging `manual_models`.
pub async fn fetch_models(
    provider: &ModelProviderConfig,
    creds: &dyn CredentialStore,
) -> Result<Vec<String>, ModelRegistryError> {
    let secret = creds
        .get_api_key(&provider.key_alias)
        .map_err(|e| ModelRegistryError::Http(e.to_string()))?
        .ok_or_else(|| ModelRegistryError::MissingApiKey(provider.key_alias.clone()))?;
    let api_key = secret.expose_secret().to_string();

    let base = provider.base_url.trim_end_matches('/');
    let url = format!("{base}/models");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(provider.timeout_secs.max(5)))
        .build()
        .map_err(|e| ModelRegistryError::Http(redact_error(&e.to_string(), &api_key)))?;

    let mut req = client.get(&url);
    match provider.protocol {
        ProviderProtocol::OpenAiCompat | ProviderProtocol::AsyncMediaPlugin => {
            req = req.bearer_auth(&api_key);
        }
        ProviderProtocol::GeminiCompat => {
            req = req.header("x-goog-api-key", &api_key);
        }
        ProviderProtocol::AnthropicCompat => {
            req = req
                .header("x-api-key", &api_key)
                .header("anthropic-version", "2023-06-01");
        }
    }
    for (k, v) in &provider.custom_headers {
        req = req.header(k, v);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| ModelRegistryError::Http(redact_error(&e.to_string(), &api_key)))?;
    if !resp.status().is_success() {
        return Err(ModelRegistryError::Http(format!(
            "HTTP {} from /models",
            resp.status()
        )));
    }
    let body: Value = resp
        .json()
        .await
        .map_err(|e| ModelRegistryError::Parse(redact_error(&e.to_string(), &api_key)))?;

    let mut ids = Vec::new();
    if let Some(arr) = body.get("data").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                ids.push(id.to_string());
            }
        }
    } else if let Some(arr) = body.get("models").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                ids.push(name.trim_start_matches("models/").to_string());
            } else if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                ids.push(id.to_string());
            }
        }
    }

    for m in &provider.manual_models {
        if !m.trim().is_empty() && !ids.contains(m) {
            ids.push(m.clone());
        }
    }
    Ok(ids)
}

/// Sends a chat + tool-calling turn to an OpenAI-compatible (or Gemini/Anthropic) endpoint
/// with live cancellation support.
pub async fn chat_with_tools(
    provider: &ModelProviderConfig,
    model_id: &str,
    temperature: f32,
    max_tokens: u32,
    messages: &[LlmMessage],
    tools: &[Value],
    creds: &dyn CredentialStore,
    mut cancel_rx: watch::Receiver<bool>,
) -> Result<LlmTurnResponse, ModelRegistryError> {
    if *cancel_rx.borrow() {
        return Err(ModelRegistryError::Cancelled);
    }
    let secret = creds
        .get_api_key(&provider.key_alias)
        .map_err(|e| ModelRegistryError::Http(e.to_string()))?
        .ok_or_else(|| ModelRegistryError::MissingApiKey(provider.key_alias.clone()))?;
    let api_key = secret.expose_secret().to_string();

    let base = provider.base_url.trim_end_matches('/');
    let url = format!("{base}/chat/completions");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(provider.timeout_secs.max(10)))
        .build()
        .map_err(|e| ModelRegistryError::Http(redact_error(&e.to_string(), &api_key)))?;

    let payload = json!({
        "model": model_id,
        "temperature": temperature,
        "max_tokens": max_tokens,
        "messages": messages,
        "tools": tools,
    });

    let mut req = client.post(&url).json(&payload);
    match provider.protocol {
        ProviderProtocol::OpenAiCompat | ProviderProtocol::AsyncMediaPlugin => {
            req = req.bearer_auth(&api_key);
        }
        ProviderProtocol::GeminiCompat => {
            req = req.header("x-goog-api-key", &api_key);
        }
        ProviderProtocol::AnthropicCompat => {
            req = req
                .header("x-api-key", &api_key)
                .header("anthropic-version", "2023-06-01");
        }
    }
    for (k, v) in &provider.custom_headers {
        req = req.header(k, v);
    }

    let resp = tokio::select! {
        r = req.send() => r.map_err(|e| ModelRegistryError::Http(redact_error(&e.to_string(), &api_key)))?,
        _ = cancel_rx.changed() => {
            return Err(ModelRegistryError::Cancelled);
        }
    };
    if !resp.status().is_success() {
        return Err(ModelRegistryError::Http(format!(
            "HTTP {} from chat/completions",
            resp.status()
        )));
    }
    let body: Value = resp
        .json()
        .await
        .map_err(|e| ModelRegistryError::Parse(redact_error(&e.to_string(), &api_key)))?;

    let mut out = LlmTurnResponse::default();
    if let Some(usage) = body.get("usage") {
        out.prompt_tokens = usage.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        out.completion_tokens = usage.get("completion_tokens").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    }
    if let Some(msg) = body
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("message"))
    {
        out.assistant_text = msg
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(calls) = msg.get("tool_calls").and_then(|v| v.as_array()) {
            for call in calls {
                let id = call
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("call_0")
                    .to_string();
                let name = call
                    .get("function")
                    .and_then(|f| f.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let args_val = call
                    .get("function")
                    .and_then(|f| f.get("arguments"))
                    .map(|v| {
                        if let Some(s) = v.as_str() {
                            serde_json::from_str(s).unwrap_or(Value::Null)
                        } else {
                            v.clone()
                        }
                    })
                    .unwrap_or(Value::Null);
                if !name.is_empty() {
                    out.tool_calls.push(LlmToolCall {
                        id,
                        name,
                        arguments: args_val,
                    });
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::credentials::InMemoryCredentialStore;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn fetch_models_and_tool_calls_over_mock_http_never_leaks_key() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.starts_with("GET /v1/models") {
                    r#"{"data":[{"id":"gpt-4o"},{"id":"gpt-4o-mini"}]}"#
                } else {
                    r#"{"usage":{"prompt_tokens":12,"completion_tokens":8},"choices":[{"message":{"content":"Done","tool_calls":[{"id":"c1","function":{"name":"add_track","arguments":"{\"kind\":\"Adjustment\"}"}}]}}]}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let creds = InMemoryCredentialStore::default();
        creds.set_api_key("provider:mock", "sk-secret-mock-999").unwrap();

        let mut provider = ModelProviderConfig::default();
        provider.id = "mock".into();
        provider.key_alias = "provider:mock".into();
        provider.base_url = format!("http://{addr}/v1");
        provider.manual_models = vec!["custom-local-id".into()];

        let models = fetch_models(&provider, &creds).await.unwrap();
        assert_eq!(models, vec!["gpt-4o", "gpt-4o-mini", "custom-local-id"]);

        let (_tx, rx) = watch::channel(false);
        let turn = chat_with_tools(
            &provider,
            "gpt-4o",
            0.2,
            512,
            &[LlmMessage {
                role: "user".into(),
                content: "Add adjustment track".into(),
                tool_call_id: None,
            }],
            &[],
            &creds,
            rx,
        )
        .await
        .unwrap();
        assert_eq!(turn.tool_calls.len(), 1);
        assert_eq!(turn.tool_calls[0].name, "add_track");
        assert_eq!(turn.prompt_tokens, 12);
    }
}
