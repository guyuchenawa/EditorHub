# CURSOR_06: Wave-5/6/7 Four-Redline Security Audit & Fuzz/Boundary Tests

- **Exclusive Whitelist**:
  - `docs/AUDIT_REPORT.md` (append Wave-5/6/7 audit addendum)
  - `crates/nle-plugin/tests/model_registry_edge_cases.rs`
  - `crates/nle-core/tests/wave7_fuzz_commands.rs`
- **Requirements**:
  - Audit `cpp/nle-engine/src/raster/`, `interop/`, `audio/beat_detector.cpp`, `processing/fx_kernels.cpp`, `crates/nle-plugin/src/model_registry.rs`, `crates/nle-app/src/ai_controller.rs` against all 4 redlines (null/OOB/exception safety, RT audio zero-alloc, zero API key leakage, zero `openssl-sys`/`nle-core` dep bloat).
  - `model_registry_edge_cases.rs`: local `TcpListener` mock testing malformed `/models` JSON, HTTP 500 key redaction, Anthropic/Gemini/OpenAI auth headers, and cancellation.
  - `wave7_fuzz_commands.rs`: 500-step randomized track insert/reorder/delete + FX add/reorder/bypass + keyframe upsert/remove Undo/Redo invariant test.
