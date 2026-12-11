use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;

use nle_core::{ModelProviderConfig, ProviderProtocol};
use nle_plugin::model_registry::{chat_with_tools, fetch_models, LlmMessage, ModelRegistryError};
use nle_plugin::{CredentialStore, InMemoryCredentialStore};
use tokio::sync::watch;

fn spawn_single_response_server(status: &str, body: &str) -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().unwrap();
    let status = status.to_string();
    let body = body.to_string();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]).to_string();
        let resp = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(resp.as_bytes());
        req
    });
    (format!("http://127.0.0.1:{}", addr.port()), handle)
}

#[test]
fn model_registry_handles_malformed_http_500_headers_and_cancel_without_key_leak() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let creds = InMemoryCredentialStore::new();
    let secret = "sk-ultra-secret-edge-test-999";
    creds.set_api_key("edge-alias", secret).unwrap();

    // 1. Malformed JSON from /models
    let (url1, h1) = spawn_single_response_server("200 OK", "{not_valid_json");
    let prov1 = ModelProviderConfig {
        id: "p1".into(),
        name: "P1".into(),
        base_url: url1,
        protocol: ProviderProtocol::OpenAiCompat,
        key_alias: "edge-alias".into(),
        custom_headers: BTreeMap::new(),
        timeout_secs: 5,
        cached_models: Vec::new(),
        manual_models: Vec::new(),
    };
    let err1 = rt.block_on(fetch_models(&prov1, &creds)).unwrap_err().to_string();
    assert!(!err1.contains(secret));
    let _ = h1.join();

    // 2. HTTP 500 + Gemini header
    let (url2, h2) = spawn_single_response_server("500 Internal Server Error", "{\"error\":\"boom\"}");
    let mut prov2 = prov1.clone();
    prov2.base_url = url2;
    prov2.protocol = ProviderProtocol::GeminiCompat;
    let err2 = rt.block_on(fetch_models(&prov2, &creds)).unwrap_err().to_string();
    assert!(!err2.contains(secret));
    let req2 = h2.join().unwrap();
    assert!(req2.to_ascii_lowercase().contains("x-goog-api-key"));

    // 3. Pre-cancelled chat_with_tools
    let (_tx, rx) = watch::channel(true);
    let msg = vec![LlmMessage {
        role: "user".into(),
        content: "hi".into(),
        tool_call_id: None,
    }];
    let res3 = rt.block_on(chat_with_tools(&prov1, "m", 0.2, 64, &msg, &[], &creds, rx));
    assert!(matches!(res3, Err(ModelRegistryError::Cancelled)));
}
