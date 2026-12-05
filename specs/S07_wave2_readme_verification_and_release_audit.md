# Spec S07: Wave-2 README Refinement, Full Verification Gate & < 400 MB Windows Dual-Package Audit

## 1. Goal & Context
After `S05` and `S06` are verified and committed, refresh the user-facing `README.md` with the new shortcut (`S` magnetic snap) and Audio/MIDI/Picture capabilities (keeping it clean, concise, and accessible to end users), run the full dual-language verification matrix (strict C11 ABI, native + isolated fallback CTest, Rust workspace tests, dependency guardrails), rebuild the `< 400 MB` Windows dual packages (`Setup.exe` + `portable.zip` + `SHA256SUMS.txt`), check `gilbarbara/agent-hub-mcp` for any `cursor-partner` `S03` handoff, and finalize `PROGRESS.md` + `HANDOFF_STATE.json`.

## 2. Owner & Scope
- **Owner**: `antigravity-lead` (`d:\editor`, branch `main`)
- **Exclusive Write Whitelist**:
  - `README.md`
  - `PROGRESS.md`
  - `HANDOFF_STATE.json`
  - `dist/**` (gitignored build outputs)

## 3. Verification Gate & Acceptance Criteria
1. `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -fsyntax-only cpp/nle-engine/include/nle_engine_c_api.h` -> exit `0`, 0 warnings.
2. Native CTest (`cpp/nle-engine/build`, all optional deps ON) -> `1/1 passed`, 0 warnings.
3. Isolated fallback CTest (temp build dir, all optional deps OFF) -> `1/1 passed`, 0 warnings.
4. `cargo check --workspace --tests` -> 0 warnings; `cargo test --workspace` -> 100% pass.
5. `nle-core` strictly 4 pure-Rust dependencies; `openssl-sys` absent.
6. `scripts/package_windows.ps1 -Version "1.0.1"` -> unpacked `dist/EditorHub/` strictly `< 400 MB`, both portable and `Setup.exe` isolated-PATH `--headless-smoke` PASS, `dist/SHA256SUMS.txt` generated.
7. `PROGRESS.md` and `HANDOFF_STATE.json` (`status: "COMPLETED"`) updated, committed, and broadcast to `gilbarbara/agent-hub-mcp`.
