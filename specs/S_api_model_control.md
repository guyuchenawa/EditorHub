# S_api_model_control: Pure API-Key Multi-Provider Model Control & LLM Tool-Calling Engine

## 1. Scope & Guardrails
- **Zero local LLM weights**: All AI capabilities are driven by user-supplied API keys stored exclusively in the OS `keyring` (`CredentialStore`).
- **Zero secret leaks**: `ModelProviderConfig` stores only `key_alias` (never raw API keys); `.proj`, `settings.json`, logs, and error strings redact all tokens/keys.
- **Rustls-only**: Uses `reqwest` with `rustls-tls` (zero `openssl-sys`).

## 2. Core Data Models (`crates/nle-core/src/model_control.rs`)
- `ProviderProtocol`: `OpenAiCompat | GeminiCompat | AnthropicCompat | AsyncMediaPlugin`
- `ModelProviderConfig`: `id`, `name`, `base_url`, `protocol`, `key_alias`, `custom_headers`, `timeout_secs`, `cached_models`, `manual_models`
- `ModelRole`: `AgentLlm | VideoGen | ImageGen | AudioGen`
- `ModelSlotBinding`: `provider_id`, `model_id`, `temperature`, `max_tokens`, `resolution`, `duration_secs`
- `AiExecutionMode`: `Confirm | Auto`
- `ModelControlSettings`: `providers`, `slots`, `execution_mode`

## 3. Dynamic `/models` Discovery & Tool-Calling (`crates/nle-plugin/src/model_registry.rs`)
- `fetch_models(provider, creds)`: adapts Bearer / `x-goog-api-key` / `x-api-key` headers, parses `/models` JSON + pagination, merges `manual_models`.
- `chat_with_tools(...)`: sends OpenAI/Gemini/Anthropic tool-calling payloads with cancellation support.

## 4. LLM Tool-Calling → Atomic `CompositeCommand` Bridge (`crates/nle-app/src/ai_controller.rs`)
- 19+ tools covering timeline read, track CRUD/state, clip split/move/trim/delete, transform/compositing/speed/color/keyframe, FX/transitions, and async AI media / encoder enqueue.
- Single-step `Ctrl+Z` atomic rollback via `CompositeCommand("AI: <summary>")`.
- Strict argument validation returning error feedback for up to 2 auto-retry rounds.

## 5. Verification Gates
- Local `tokio::net::TcpListener` mock HTTP tests for `/models`, malformed JSON, manual model fallback, tool-calling, and zero key leak.
- `CompositeCommand` 1-step `Ctrl+Z` rollback + invalid param correction test in `nle-app`.
