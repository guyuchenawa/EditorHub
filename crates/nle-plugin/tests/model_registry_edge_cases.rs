//! CURSOR_06: malformed `/models` payloads, HTTP 500 key redaction, auth headers, cancellation.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use nle_core::{ModelProviderConfig, ProviderProtocol};
use nle_plugin::{
    chat_with_tools, fetch_models, CredentialStore, InMemoryCredentialStore, LlmMessage,
    ModelRegistryError,
};
use tokio::sync::watch;

struct ScriptedResponse {
    status: u16,
    body: String,
    delay: Duration,
}

fn scripted_server(script: Vec<ScriptedResponse>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let captured = Arc::new(Mutex::new(Vec::new()));
    let captured_thread = Arc::clone(&captured);
    thread::spawn(move || {
        for step in script {
            let (mut sock, _) = listener.accept().expect("accept");
            sock.set_read_timeout(Some(Duration::from_secs(5))).ok();
            let mut buf = [0u8; 8192];
            let n = sock.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            captured_thread.lock().expect("capture").push(req);
            if !step.delay.is_zero() {
                thread::sleep(step.delay);
            }
            let resp = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}",
                status = step.status,
                len = step.body.len(),
                body = step.body,
            );
            let _ = sock.write_all(resp.as_bytes());
        }
    });
    (format!("http://{addr}"), captured)
}

fn provider(base: &str, protocol: ProviderProtocol, alias: &str) -> ModelProviderConfig {
    let mut provider = ModelProviderConfig::default();
    provider.base_url = base.to_string();
    provider.protocol = protocol;
    provider.key_alias = alias.to_string();
    provider.timeout_secs = 5;
    provider.manual_models.clear();
    provider
}

#[tokio::test]
async fn malformed_models_http_500_and_auth_headers_never_leak_keys() {
    let openai_key = "sk-openai-edge-probe";
    let gemini_key = "sk-gemini-edge-probe";
    let anthropic_key = "sk-anthropic-edge-probe";
    let leak = "sk-http500-body-probe";

    let (base, captured) = scripted_server(vec![
        ScriptedResponse {
            status: 200,
            body: "{not-json sk-openai-edge-probe".to_string(),
            delay: Duration::ZERO,
        },
        ScriptedResponse {
            status: 500,
            body: format!(r#"{{"error":"{leak}"}}"#),
            delay: Duration::ZERO,
        },
        ScriptedResponse {
            status: 200,
            body: r#"{"data":[{"id":"gpt-edge"}]}"#.to_string(),
            delay: Duration::ZERO,
        },
        ScriptedResponse {
            status: 200,
            body: r#"{"models":[{"name":"models/gemini-edge"}]}"#.to_string(),
            delay: Duration::ZERO,
        },
        ScriptedResponse {
            status: 200,
            body: r#"{"data":[{"id":"claude-edge"}]}"#.to_string(),
            delay: Duration::ZERO,
        },
    ]);

    let creds = InMemoryCredentialStore::new();
    creds.set_api_key("alias-openai", openai_key).unwrap();
    creds.set_api_key("alias-gemini", gemini_key).unwrap();
    creds.set_api_key("alias-anthropic", anthropic_key).unwrap();

    let malformed = fetch_models(
        &provider(&base, ProviderProtocol::OpenAiCompat, "alias-openai"),
        &creds,
    )
    .await
    .expect_err("malformed json");
    let malformed_text = malformed.to_string();
    assert!(matches!(malformed, ModelRegistryError::Parse(_)));
    assert!(!malformed_text.contains(openai_key));

    let http500 = fetch_models(
        &provider(&base, ProviderProtocol::OpenAiCompat, "alias-openai"),
        &creds,
    )
    .await
    .expect_err("http 500");
    let http500_text = http500.to_string();
    assert!(matches!(http500, ModelRegistryError::Http(_)));
    assert!(http500_text.contains("500"));
    assert!(!http500_text.contains(leak));
    assert!(!http500_text.contains(openai_key));

    let openai = fetch_models(
        &provider(&base, ProviderProtocol::OpenAiCompat, "alias-openai"),
        &creds,
    )
    .await
    .expect("openai models");
    assert_eq!(openai, vec!["gpt-edge".to_string()]);

    let gemini = fetch_models(
        &provider(&base, ProviderProtocol::GeminiCompat, "alias-gemini"),
        &creds,
    )
    .await
    .expect("gemini models");
    assert_eq!(gemini, vec!["gemini-edge".to_string()]);

    let anthropic = fetch_models(
        &provider(&base, ProviderProtocol::AnthropicCompat, "alias-anthropic"),
        &creds,
    )
    .await
    .expect("anthropic models");
    assert_eq!(anthropic, vec!["claude-edge".to_string()]);

    let reqs = captured.lock().expect("captured").clone();
    assert_eq!(reqs.len(), 5);
    let openai_req = reqs[2].to_ascii_lowercase();
    assert!(openai_req.contains("authorization: bearer sk-openai-edge-probe"));
    assert!(!reqs[2].contains(gemini_key));
    let gemini_req = reqs[3].to_ascii_lowercase();
    assert!(gemini_req.contains("x-goog-api-key: sk-gemini-edge-probe"));
    assert!(!reqs[3].contains(openai_key));
    let anthropic_req = reqs[4].to_ascii_lowercase();
    assert!(anthropic_req.contains("x-api-key: sk-anthropic-edge-probe"));
    assert!(anthropic_req.contains("anthropic-version: 2023-06-01"));
    assert!(!reqs[4].contains(openai_key));
}

#[tokio::test]
async fn chat_with_tools_honors_precancelled_and_inflight_cancel() {
    let (base, _captured) = scripted_server(vec![ScriptedResponse {
        status: 200,
        body: r#"{"choices":[{"message":{"content":"late"}}]}"#.to_string(),
        delay: Duration::from_secs(3),
    }]);
    let creds = InMemoryCredentialStore::new();
    creds.set_api_key("alias-openai", "sk-cancel-probe").unwrap();
    let provider = provider(&base, ProviderProtocol::OpenAiCompat, "alias-openai");
    let messages = [LlmMessage {
        role: "user".into(),
        content: "ping".into(),
        tool_call_id: None,
    }];

    let (_tx, rx) = watch::channel(true);
    let err = chat_with_tools(&provider, "gpt-edge", 0.0, 16, &messages, &[], &creds, rx)
        .await
        .expect_err("already cancelled");
    assert!(matches!(err, ModelRegistryError::Cancelled));
    assert!(!err.to_string().contains("sk-cancel-probe"));

    let (tx, rx) = watch::channel(false);
    let provider2 = provider.clone();
    let creds = Arc::new(creds);
    let creds_task = Arc::clone(&creds);
    let task = tokio::spawn(async move {
        chat_with_tools(
            &provider2,
            "gpt-edge",
            0.0,
            16,
            &messages,
            &[],
            creds_task.as_ref(),
            rx,
        )
        .await
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    tx.send(true).expect("cancel");
    let err = task.await.expect("join").expect_err("inflight cancel");
    assert!(matches!(err, ModelRegistryError::Cancelled));
    assert!(!err.to_string().contains("sk-cancel-probe"));
}
