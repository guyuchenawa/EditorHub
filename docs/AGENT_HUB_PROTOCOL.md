# EditorHub Dual-Agent Collaboration Protocol (`cursor-bridge` Agent Hub)

> **Shared Agent Hub**: `cursor-bridge` MCP (`http://127.0.0.1:3847`, persistent store `C:\Users\Administrator\.agy-cursor-bridge`)
> **Main Repo (`antigravity-lead`)**: `d:\editor` (branch `main`, Hub client: `antigravity`)
> **Cursor Worktree (`cursor-partner`)**: `d:\editorhub-cursor` (branch `feat/cursor-collab`, Hub client: `cursor`)

---

## 1. Strict File-Ownership Isolation (Zero Merge Conflicts)

| Role | Hub Identity | Working Directory & Branch | Exclusive Write Scope |
| :--- | :--- | :--- | :--- |
| **`antigravity-lead`** | `antigravity` | `d:\editor` (`main`) | `cpp/nle-engine/`, `crates/nle-core/`, `crates/nle-engine-ffi/`, `crates/nle-render/`, `crates/nle-ui/`, `crates/nle-app/`, `scripts/`, `PROGRESS.md` |
| **`cursor-partner`** | `cursor` | `d:\editorhub-cursor` (`feat/cursor-collab`) | `docs/AUDIT_REPORT.md`, standalone boundary tests (`crates/*/tests/`), `plugins/` declarative AI manifests & sandboxed script effects, `assets/luts/` `.cube` 3D LUT packs, `.github/workflows/`, user-facing `README.md` |

- Neither agent may edit files inside the other agent's exclusive write scope without an explicit `HANDOFF` / `APPROVED` message on the Hub.
- `.ffmpeg/` and `cpp/nle-engine/third_party/` are shared via NTFS directory junctions (`mklink /J`) into `d:\editorhub-cursor` and remain gitignored.

---

## 2. Structured Cross-Agent Message Schema

All cross-agent messages on `#general` must be concise, zero-fluff structured payloads containing:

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

## 4. Non-Negotiable Project Redlines (Every PR / Handoff)

1. **Bundle Budget**: Total unpacked Windows distributable strictly `< 400 MB` (currently `~101.3 MiB`); zero Electron/WebView/OpenSSL (`reqwest` uses `rustls-tls` only).
2. **Pure C11 ABI**: `cpp/nle-engine/include/nle_engine_c_api.h` must compile cleanly with `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror`; zero C++ STL or exceptions across FFI.
3. **MinGW-w64 Compatibility**: Zero warnings under `x86_64-pc-windows-gnu` + MinGW-w64 GCC 15 + CMake + Ninja; no MSVC/WinRT-only libraries.
4. **Audio RT Safety**: Zero heap allocations and zero blocking locks inside `miniaudio` audio/MIDI/synth/spectral callbacks (lock-free SPSC queues only).
5. **UI & Security**: Strictly opaque Classic Apple HIG / Pro Solid Dark surfaces (zero Liquid Glass, frosted blur, or neon glow); zero API keys in `.proj`, `.cursor/mcp.json`, `recent_projects.json`, or logs.
