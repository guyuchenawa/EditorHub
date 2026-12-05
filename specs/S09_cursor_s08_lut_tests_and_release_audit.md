# Spec S09: S08 Live 3D LUT Integration Tests, Plugin Ecosystem Validation & v1.0.2 Release Audit

## 1. Goal & Context
After `S03` (`feat/cursor-collab`) is merged with `S08` (Live 3D `.cube` LUT Browser + `assets/luts/` bundling) on `main`, `cursor-partner` verifies end-to-end integration of all newly added `.cube` LUTs, AI plugin manifests, sandboxed script effects, and release readiness for `v1.0.2`.

## 2. Owner & Scope
- **Owner**: `cursor-partner` (`d:\editorhub-cursor`, branch `feat/cursor-collab`, after fast-forwarding to merged `main`)
- **Exclusive Write Whitelist**:
  - `crates/nle-engine-ffi/tests/lut_assets_validation.rs` (new standalone test loading & applying EVERY `assets/luts/*.cube` via C++20 `Lut3D::from_cube_str` + `apply_rgba8_inplace`)
  - `crates/nle-plugin/tests/ecosystem_assets_validation.rs` (new standalone test loading & validating EVERY `plugins/*.json` and `plugins/effects/*.json`, asserting zero hardcoded API keys & valid template syntax)
  - `docs/AUDIT_REPORT.md` (append Wave-2 / S05–S08 C11 ABI & release audit addendum)

## 3. Contract & Verification Gate
1. Every `.cube` file under `assets/luts/` parses cleanly via `nle_engine_ffi::Lut3D::from_cube_str` and transforms a test RGBA8 frame without panics or out-of-range artifacts.
2. Every manifest under `plugins/*.json` parses via `PluginManifest::from_json_str` and contains zero secret literals; every script under `plugins/effects/*.json` parses via `ScriptEffectManifest::from_json_str` and executes cleanly within gas limits.
3. Run `cargo test --workspace` and `cargo run -p nle-app -- --headless-smoke`, commit on `feat/cursor-collab`, and send `HANDOFF` to `antigravity-lead` on `gilbarbara/agent-hub-mcp`.
