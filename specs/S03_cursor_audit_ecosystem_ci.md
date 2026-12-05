# Spec S03: Parallel Redline Audit, Boundary Tests, Plugin/LUT Ecosystem & CI

## 1. Goal & Context
Deliver high-value, zero-conflict quality assurance, creative presets, and CI automation in parallel with core engine development.

## 2. Owner & Scope
- **Owner**: `cursor-partner` (`d:\editorhub-cursor`, branch `feat/cursor-collab`, registered on `gilbarbara/agent-hub-mcp`)
- **Exclusive Write Whitelist**:
  - `docs/AUDIT_REPORT.md`
  - `crates/*/tests/*.rs` (standalone integration/boundary tests only; do NOT edit `crates/*/src/`)
  - `plugins/*.json`, `plugins/effects/*.json`
  - `assets/luts/*.cube`
  - `.github/workflows/ci.yml`
  - `README.md` (optional user-facing refinement after ecosystem additions)

## 3. Contract & Deliverables
1. **`EH-AUDIT-001` (`docs/AUDIT_REPORT.md` + `crates/*/tests/`)**:
   - Audit C11 ABI (`cpp/nle-engine/include/nle_engine_c_api.h` + `src/c_api.cpp`) for null/bounds guards and zero STL/exception leaks.
   - Audit `miniaudio` real-time callback (`audio_device_miniaudio.cpp`, `audio_engine.cpp`, `midi_engine.cpp`) for zero heap allocation & zero blocking locks.
   - Audit API key isolation across `nle-plugin`, `nle-core`, `nle-app`, `.cursor/mcp.json`, and `recent_projects.json`.
   - Add standalone boundary integration tests under `crates/*/tests/`.
2. **`EH-ECO-001` (`plugins/` + `assets/luts/`)**:
   - Add 2 curated declarative AI video plugin manifests (`plugins/`) + 1 sandboxed script effect (`plugins/effects/`).
   - Add 3 curated `.cube` 3D LUT files (`assets/luts/`, total `< 1 MB`).
3. **`EH-CI-001` (`.github/workflows/ci.yml`)**:
   - Windows x64 MinGW-w64 CI verifying `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror`, CTest, `cargo test --workspace`, and `--headless-smoke`.

## 4. Redlines & Circuit Breaker
- Total unpacked bundle strictly `< 400 MB`; zero OpenSSL, zero Liquid Glass, zero API keys in repo.
- Maximum **4 round-trips** per task on `gilbarbara/agent-hub-mcp`; send `DEFECT` immediately if a core redline bug is found, or `HANDOFF` with full verification evidence when ready for `antigravity-lead` merge review.

## 5. Verification Gate
- `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -fsyntax-only cpp/nle-engine/include/nle_engine_c_api.h`
- `ctest --test-dir cpp/nle-engine/build --output-on-failure`
- `cargo test --workspace`
- `cargo run -p nle-app -- --headless-smoke`
