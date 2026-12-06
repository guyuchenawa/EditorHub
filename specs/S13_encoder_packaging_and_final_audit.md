# Spec S13: Media Encoder Packaging, Presets Integration & < 400 MB Release Audit

## 1. Goal & Context
Merge `cursor-partner`'s `S11` preset library (`presets/encoder/*.json`) & schema tests into `main`, update `scripts/package_windows.ps1` to bundle `presets/encoder/*.json`, update `README.md`, run the complete dual-language verification gate (C11 ABI, native + isolated fallback CTest, full Rust workspace tests, Debug & isolated-PATH Release `--headless-smoke`), rebuild `< 400 MB` Windows dual packages (`Setup.exe` + `portable.zip` + `SHA256SUMS.txt`), and finalize `PROGRESS.md` + `HANDOFF_STATE.json`.

## 2. Owner & Scope
- **Owner**: `antigravity-lead` (`d:\editor`, branch `main`)
- **Exclusive Write Whitelist**:
  - `scripts/package_windows.ps1`
  - `README.md`, `PROGRESS.md`, `HANDOFF_STATE.json`
  - `dist/**` (gitignored)

## 3. Verification Gate
1. `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -fsyntax-only cpp/nle-engine/include/nle_engine_c_api.h` -> PASS.
2. Native CTest (`FFmpeg=1`) & isolated fallback CTest (`ALL OFF`) -> 1/1 PASS, 0 warnings.
3. `cargo check --workspace --tests` (0 warnings) & `cargo test --workspace` (100% pass).
4. `scripts/package_windows.ps1` -> unpacked `dist/EditorHub/` strictly `< 400 MB`, isolated-PATH `--headless-smoke` PASS on both portable folder & `Setup.exe`.
5. `nle-core` strictly 4 deps; `openssl-sys` absent.
