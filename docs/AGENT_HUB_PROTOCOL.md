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

---

## 5. Heartbeat, High-Frequency Checkpoints & Quota Failover to Cursor

To guarantee uninterrupted autonomous delivery if the primary lead hits quota limits, rate limits, or disconnects mid-sprint, both agents strictly obey this failover lease protocol backed by root `HANDOFF_STATE.json` and `gilbarbara/agent-hub-mcp`.

### 5.1 Canonical State File (`HANDOFF_STATE.json`)
Maintained at repository root (`d:\editor\HANDOFF_STATE.json`) and broadcast to Agent Hub (`send_message(to="all")`) on every update via `scripts/update_handoff_state.ps1`:

```json
{
  "active_lead": "antigravity-lead",
  "status": "RUNNING",
  "current_spec": "specs/S01_home_hub.md",
  "current_step": "Concise description of active atomic step",
  "last_checkpoint_branch": "main",
  "last_checkpoint_commit": "<git rev-parse HEAD>",
  "last_heartbeat_utc": "<ISO-8601 UTC timestamp>",
  "lease_timeout_minutes": 10,
  "handoff_reason": null,
  "next_exact_action": "Exact next command/file edit for immediate resumption"
}
```

### 5.2 High-Frequency Checkpoint & Heartbeat Cadence
- **Every atomic step** (or at least every **5 minutes** during long tasks):
  1. Verify build/tests (`CTest` / `cargo test --workspace` / `--headless-smoke`) so the checkpoint commit is always green.
  2. Commit clean verified state to the checkpoint branch (no broken half-written files left uncommitted).
  3. Run `scripts/update_handoff_state.ps1` to refresh `last_checkpoint_commit`, `last_heartbeat_utc`, `current_step`, and `next_exact_action`, and broadcast the updated snapshot on Agent Hub.

### 5.3 Graceful Quota Failover (`HANDOFF_REQUESTED`)
When `antigravity-lead` detects quota exhaustion, repeated rate-limit/capacity errors, or is instructed to hand off:
1. Finish or cleanly stash/revert any half-finished edit so the working tree is green and passes tests.
2. Commit the verified checkpoint and update `HANDOFF_STATE.json` with:
   - `status`: `"HANDOFF_REQUESTED"`
   - `handoff_reason`: `"QUOTA_EXHAUSTED"` (or `"RATE_LIMITED"` / `"MANUAL_HANDOFF"`)
   - `next_exact_action`: precise file/test/command to continue immediately.
3. Broadcast an `urgent` `task` message on `gilbarbara/agent-hub-mcp` (`to: "cursor-partner"`) with the exact checkpoint commit hash and `HANDOFF_STATE.json`.

### 5.4 Lease-Expiry Automatic Takeover (`TAKEN_OVER` by `cursor-partner`)
`cursor-partner` may assume lead ownership automatically (expanding write scope to the lead scope) **if and only if** one of the two conditions holds:
1. `HANDOFF_STATE.json` has `status == "HANDOFF_REQUESTED"`, **OR**
2. `status == "RUNNING"` AND `(now_utc - last_heartbeat_utc) > lease_timeout_minutes` (default **10 minutes**) AND `sync()` on Agent Hub shows no newer heartbeat from `active_lead`.

**Takeover procedure for `cursor-partner`**:
1. Fetch/fast-forward `feat/cursor-collab` onto `last_checkpoint_commit` (`git merge --ff-only <commit>` or cherry-pick cleanly).
2. Update `HANDOFF_STATE.json` (`active_lead: "cursor-partner"`, `status: "TAKEN_OVER"`, refreshed `last_heartbeat_utc`) and broadcast on Agent Hub.
3. Resume immediately from `next_exact_action`, keeping the same high-frequency checkpoint & heartbeat cadence and all 5 project redlines.
4. When `antigravity-lead` returns online, it checks `HANDOFF_STATE.json` + Agent Hub first and never overwrites `cursor-partner`'s commits without a formal `HANDOFF` / merge back to `main`.

