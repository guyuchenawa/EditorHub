# Spec S04: Final Verification Gate, Windows Dual-Package Build (< 400 MB) & Release Audit

## 1. Goal & Context
After all `antigravity-lead` Specs (`S01`, `S02`) are complete and any `cursor-partner` (`S03`) handoffs/defects on `gilbarbara/agent-hub-mcp` have been checked, run the complete dual-language verification matrix (native + isolated fallback CTest, strict C11 ABI, full Rust workspace tests, Debug & Release `--headless-smoke`) and rebuild the clean `< 400 MB` Windows dual packages (`Setup.exe` + `portable.zip` + `SHA256SUMS.txt`).

## 2. Owner & Scope
- **Owner**: `antigravity-lead` (`d:\editor`, branch `main`)
- **Exclusive Write Whitelist**:
  - `scripts/package_windows.ps1` (if version/hygiene updates needed)
  - `dist/**` (gitignored build outputs)
  - `PROGRESS.md`, `HANDOFF_STATE.json`

## 3. Verification Gate & Acceptance Criteria
1. **Strict C11 ABI**: `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -fsyntax-only cpp/nle-engine/include/nle_engine_c_api.h` -> 0 errors/warnings.
2. **C++20 CTest (Native)**: `FFmpeg=1, miniaudio=1, TSF=1, stb_image=1, stb_image_write=1, PocketFFT=1` -> `1/1 passed`, 0 warnings.
3. **C++20 CTest (Isolated Fallback)**: `ALL OFF` in temp build dir -> `1/1 passed`, 0 warnings.
4. **Rust Workspace**: `cargo check --workspace --tests` (0 warnings) & `cargo test --workspace` (100% pass).
5. **Windows Dual-Package E2E**: `scripts/package_windows.ps1` produces:
   - `dist/EditorHub/` unpacked `< 400 MB` (target `~101–105 MiB`)
   - `dist/EditorHub-<ver>-win64-Setup.exe` (native Win32 GUI Setup Wizard, E2E extraction + isolated PATH `--headless-smoke` PASS)
   - `dist/EditorHub-<ver>-win64-portable.zip` (isolated PATH `--headless-smoke` PASS)
   - `dist/SHA256SUMS.txt`
6. **Clean Checkpoint**: Update `PROGRESS.md` and `HANDOFF_STATE.json` (`status: "COMPLETED"`), broadcast final status on `gilbarbara/agent-hub-mcp`.
