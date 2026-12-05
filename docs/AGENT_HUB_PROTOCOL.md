# EditorHub Dual-Agent Collaboration Protocol (`gilbarbara/agent-hub-mcp`)

> **Agent Hub MCP**: `gilbarbara/agent-hub-mcp` (`agent-hub-mcp@0.4.0`, npm)
> **Shared Persistent Store**: `AGENT_HUB_DATA_DIR = C:\Users\Administrator\.agent-hub` (JSON `FileStorage` shared across Antigravity & Cursor — zero isolated in-memory state)
> **Shared HTTP/SSE Endpoint**: `http://127.0.0.1:3737/mcp` (started idempotently via `scripts/start_agent_hub.ps1`, health check `/ping`)
> **Main Repo (`antigravity-lead`)**: `d:\editor` (branch `main`)
> **Cursor Worktree (`cursor-partner`)**: `d:\editorhub-cursor` (branch `feat/cursor-collab`)

---

## 1. Strict File-Ownership Isolation (Zero Merge Conflicts)

| Role | Agent Hub ID | Working Directory & Branch | Exclusive Write Scope |
| :--- | :--- | :--- | :--- |
| **`antigravity-lead`** | `antigravity-lead` | `d:\editor` (`main`) | `cpp/nle-engine/`, `crates/nle-core/`, `crates/nle-engine-ffi/`, `crates/nle-render/`, `crates/nle-ui/`, `crates/nle-app/`, `scripts/`, `PROGRESS.md` |
| **`cursor-partner`** | `cursor-partner` | `d:\editorhub-cursor` (`feat/cursor-collab`) | `docs/AUDIT_REPORT.md`, standalone boundary tests (`crates/*/tests/`), `plugins/` declarative AI manifests & sandboxed script effects, `assets/luts/` `.cube` 3D LUT packs, `.github/workflows/`, user-facing `README.md` |

- Neither agent may edit files inside the other agent's exclusive write scope without an explicit `HANDOFF` / `APPROVED` message on Agent Hub.
- `.ffmpeg/` and `cpp/nle-engine/third_party/` are shared via NTFS directory junctions (`mklink /J`) into `d:\editorhub-cursor` and remain gitignored.

---

## 2. Standard `gilbarbara/agent-hub-mcp` Workflow

1. **Register**: `register_agent({ id: "cursor-partner", projectPath: "D:\\editorhub-cursor", role: "Audit, Tests, Plugins & CI Partner" })`
   *(Windows tip: `gilbarbara/agent-hub-mcp@0.4.0` validates `projectPath` against `process.cwd()`; use exact capitalized drive path `D:\editor` / `D:\editorhub-cursor`, and start the HTTP daemon from `D:\` via `scripts/start_agent_hub.ps1`.)*
2. **Sync**: `sync({ agentId: "cursor-partner" })` — retrieves unread messages, assigned features/delegations, and hub status in one call.
3. **Accept & Track**: `accept_delegation(...)` -> `create_subtask(...)` -> `update_subtask(...)`.
4. **Structured Handoff / Defect Messages** (`send_message`):

```yaml
task_id: EH-AUDIT-001
type: HANDOFF | DEFECT | APPROVED | ESCALATE
from: antigravity-lead | cursor-partner
branch: feat/cursor-collab
changed_files:
  - docs/AUDIT_REPORT.md
verification_evidence:
  ctest: "1/1 passed"
  cargo_test: "53/53 passed"
  headless_smoke: "PASS"
action_required: "Review audit findings and merge feat/cursor-collab"
```

---

## 3. Circuit Breaker & Escalation Redline

- **Maximum 4 round-trips** per `task_id`.
- If disagreement or unresolved failures persist after round 4, immediately send `type: ESCALATE` with exact reproduction evidence and pause that sub-task for human decision.

---

## 4. Non-Negotiable Project Redlines

1. **Bundle Budget**: Total unpacked Windows distributable strictly `< 400 MB` (currently `~101.3 MiB`); zero Electron/WebView/OpenSSL (`reqwest` uses `rustls-tls` only).
2. **Pure C11 ABI**: `cpp/nle-engine/include/nle_engine_c_api.h` must compile cleanly with `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror`; zero C++ STL or exceptions across FFI.
3. **MinGW-w64 Compatibility**: Zero warnings under `x86_64-pc-windows-gnu` + MinGW-w64 GCC 15 + CMake + Ninja; no MSVC/WinRT-only libraries.
4. **Audio RT Safety**: Zero heap allocations and zero blocking locks inside `miniaudio` audio/MIDI/synth/spectral callbacks (lock-free SPSC queues only).
5. **UI & Security**: Strictly opaque Pro Solid Dark surfaces (zero Liquid Glass, frosted blur, or neon glow); zero API keys in `.proj`, `.cursor/mcp.json`, `recent_projects.json`, or logs.
