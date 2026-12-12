# Project Guardrails (Mirror)

> Canonical rule file: [.agent/rules/nle-guardrails.md](./.agent/rules/nle-guardrails.md)

This project uses a **C++20 core media/audio/processing engine** (`cpp/nle-engine`, built via CMake and exposed through `include/nle_engine_c_api.h`) paired with a **Rust application layer** (`nle-core`, `nle-engine-ffi`, `nle-render`, `nle-plugin`, `nle-ui`, `nle-app`), strictly constrained to a **`< 400MB`** total package budget.

Key redlines (see `.agent/rules/nle-guardrails.md` for the complete specification):
1. **Budget (`< 400MB`)**: No Electron/Chromium/CEF/WebView/JVM/Python; no OpenSSL (`reqwest` uses `rustls-tls` only); `default-features = false` on Rust deps; Release `-O3`/`/O2` + `lto = "thin"` + `strip = true`.
2. **Strict C++/Rust Boundary**: Pure C ABI with opaque handles and zero-copy buffer views; never pass C++ STL containers or throw C++ exceptions across FFI; RAII wrappers in both C++20 and `nle-engine-ffi`.
3. **Real-Time Safety**: UI `< 8ms/frame` using Classic Apple HIG Solid Dark surfaces (no Liquid Glass/blur); C++ `miniaudio` owns the `std::atomic<uint64_t>` 48kHz Master Audio Clock; zero heap allocation or blocking locks in audio/MIDI/synth/spectral callback; MinGW-w64 compatible C++20 `third_party/` deps via `scripts/setup_native_deps.ps1`; GPU-first compositing in `wgpu`.
4. **AI Plugin Security**: API Keys live exclusively in OS `keyring`, redacted in all logs, never persisted in `.proj`; non-blocking `PendingPlaceholderClip` hot-swap to `MediaClip` in `generated_media/`.
5. **Dual Verification Gate**: Every C++ change must pass CTest and every Rust change must pass `cargo check --workspace` & `cargo test --workspace`.
6. **Multi-Agent Collaboration & Failover (Antigravity <-> Cursor)**:
   - **Physical Isolation**: `antigravity-lead` works in `d:\editor` (`main`); `cursor-partner` works exclusively in `..\editorhub-cursor` (`feat/cursor-collab` / `feat/cursor-takeover`) with independent `target/` & `cpp/nle-engine/build/` and synced `.ffmpeg`/`third_party` junctions.
   - **Zero-Conflict Whitelist**: Every Cursor task maps to `specs/CURSOR_*.md` with an explicit exclusive file whitelist; `PROGRESS.md` and `HANDOFF_STATE.json` are maintained solely by the current `active_lead`.
   - **Structured Hub Protocol & 4-Round Circuit Breaker**: All `gilbarbara/agent-hub-mcp` messages carry `task_id`, `type` (`ASSIGN|HANDOFF|DEFECT|APPROVED|FAILOVER_HANDOFF|ESCALATE`), `branch`, `changed_files`, `verification_evidence`, and `action_required`; >4 rounds on one task triggers `ESCALATE`.
   - **High-Frequency Checkpoint & Auto-Failover**: Commit checkpoints every 5–10 min and refresh `HANDOFF_STATE.json` via `scripts/update_handoff_state.ps1`; quota warning, 3 consecutive fix stalls, or >10 min heartbeat timeout promotes `cursor-partner` to `acting-lead` on `feat/cursor-takeover` until `RECLAIM_REQUEST` (full spec: [.agent/rules/nle-guardrails.md](./.agent/rules/nle-guardrails.md) & [docs/AGENT_HUB_PROTOCOL.md](./docs/AGENT_HUB_PROTOCOL.md)).
7. **Typography Baseline & Layout Discipline**: Calibrate `nle_mono` `FontTweak.y_offset_factor` against CJK/proportional fonts, center painted text via `galley.rect.center().y`, never stack `.on_hover_text` on both outer `Frame` and inner `Label`, keep strict `top -> bottom -> left -> right -> central` panel order with `>= 42%` central width, enforce strict workspace mode purity, pure monochrome black/gray UI, and compact rectangular sliders.
