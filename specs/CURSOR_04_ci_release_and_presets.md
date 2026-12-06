# Spec CURSOR_04: GitHub Actions CI + Release Pipeline (< 400 MB Gate) & AI/LUT Ecosystem Pack

- **Task ID**: `CURSOR-04-CI-ASSETS`
- **Owner**: `cursor-partner`
- **Worktree / Branch**: `d:\editorhub-cursor` (`feat/cursor-collab`)
- **Zero-Conflict Exclusive File Whitelist**:
  - `.github/workflows/ci.yml` (UPDATE)
  - `.github/workflows/release.yml` (NEW)
  - `plugins/runway_gen3_video.json` (NEW)
  - `plugins/flux_pro_image.json` (NEW)
  - `plugins/elevenlabs_sfx_audio.json` (NEW)
  - `plugins/suno_music_audio.json` (NEW)
  - 10 NEW lightweight 3D `.cube` LUTs under `assets/luts/`:
    - `assets/luts/editorhub_cinematic_teal.cube`
    - `assets/luts/editorhub_kodak_2383.cube`
    - `assets/luts/editorhub_fuji_velvia.cube`
    - `assets/luts/editorhub_bleach_bypass.cube`
    - `assets/luts/editorhub_golden_hour.cube`
    - `assets/luts/editorhub_nordic_cold.cube`
    - `assets/luts/editorhub_cyber_dusk.cube`
    - `assets/luts/editorhub_vintage_sepia.cube`
    - `assets/luts/editorhub_mono_tri_x.cube`
    - `assets/luts/editorhub_pastel_matte.cube`
  - `crates/nle-plugin/tests/edge_cases_manifests.rs` (NEW)
  - `crates/nle-engine-ffi/tests/edge_cases_luts.rs` (NEW)
- **Forbidden Files**: Do NOT modify existing LUTs (`editorhub_moonlight.cube`, `editorhub_neutral.cube`, `editorhub_tungsten.cube`), existing plugin manifests, `scripts/package_windows.ps1`, `PROGRESS.md`, `HANDOFF_STATE.json`, `crates/nle-ui/`, or `crates/nle-app/`.

---

## 1. CI & Automated Release Workflows (`.github/workflows/`)

### 1.1 Upgrade `.github/workflows/ci.yml`
Preserve the existing `windows-mingw-x64` job and add mandatory guardrail enforcement steps:
1. Pure C11 ABI check (`gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -fsyntax-only cpp/nle-engine/include/nle_engine_c_api.h`).
2. CMake + Ninja Release build & `ctest --output-on-failure` (runs all C++20 CTest targets).
3. Dependency guardrail check:
   - `cargo tree -p nle-core --depth 1` must contain strictly 4 runtime deps (`serde`, `serde_json`, `thiserror`, `uuid`) and zero `egui`/`wgpu`/`tokio`/`reqwest`.
   - `cargo tree -i openssl-sys` MUST fail (confirming `openssl-sys` is absent from the entire workspace).
4. `cargo test --workspace --target x86_64-pc-windows-gnu` (including all new boundary/schema tests).
5. `cargo run -p nle-app --target x86_64-pc-windows-gnu -- --headless-smoke`.
6. Optional `< 400 MB` Release binary check step on `push` to `main`: build Release `nle-app.exe`, verify `nle-app.exe < 60 MiB` and bundled assets (`plugins/` + `assets/luts/` + `presets/encoder/`) `< 50 MiB`.

### 1.2 Create `.github/workflows/release.yml`
Triggered on `push: tags: ['v*']` and `workflow_dispatch` (with `version` input):
1. Installs MSYS2 `MINGW64` (`gcc`, `cmake`, `ninja`) + Rust `x86_64-pc-windows-gnu`.
2. Runs `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/setup_native_deps.ps1` to provision LGPL FFmpeg + single-header C++ deps cleanly.
3. Runs all verification gates: `gcc -std=c11 -Werror`, CTest, zero `openssl-sys`, `cargo test --workspace`.
4. Runs `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/package_windows.ps1 -Version "$version"`.
5. Enforces hard **`< 400 MB`** unpacked footprint gate (`(Get-ChildItem -Recurse -File dist/EditorHub | Measure-Object Length -Sum).Sum -lt 400MB`), failing the workflow if exceeded.
6. Uploads `dist/EditorHub-*-win64-Setup.exe`, `dist/EditorHub-*-win64-portable.zip`, and `dist/SHA256SUMS.txt` as workflow artifacts and attaches them to a GitHub Release via `softprops/action-gh-release@v2` when triggered by a `v*` tag (with `permissions: contents: write`).

---

## 2. Declarative AI Ecosystem Manifests (`plugins/*.json`)

Add 4 production-ready, zero-secret declarative manifests conforming strictly to `PluginManifest` schema `1.0` (verified by `crates/nle-plugin/tests/ecosystem_assets_validation.rs`):
1. **`plugins/runway_gen3_video.json`** — Runway Gen-3 Alpha Turbo (Video generation, T2V & I2V, `duration`, `ratio`, `prompt`, `seed`).
2. **`plugins/flux_pro_image.json`** — FLUX.1 Pro Studio Image (Image generation for Picture workspace reference/assets, `prompt`, `width`, `height`, `steps`, `seed`).
3. **`plugins/elevenlabs_sfx_audio.json`** — ElevenLabs Sound Effects (Audio SFX generation for Audio workspace, `prompt`, `duration_seconds`, `prompt_influence`).
4. **`plugins/suno_music_audio.json`** — Suno Compatible Music Generator (Background score / stem generation, `prompt`, `style`, `duration`, `instrumental`).

**Security Redline**: Every manifest MUST use `{{api_key}}` in `auth.value_template`, MUST contain zero literal `sk-` / keys / secrets, and MUST pass `PluginManifest::from_json_str` + `.validate()`.

---

## 3. 10 Lightweight Curated 3D `.cube` LUTs (`assets/luts/*.cube`)

> **CRITICAL SIZE CONSTRAINT**: Existing test `crates/nle-engine-ffi/tests/lut_assets_validation.rs` asserts that the ENTIRE `assets/luts/` directory is **`< 1,048,576` bytes (`< 1 MiB`)**. The 3 existing `17^3` LUTs occupy `412,974 B`.
> Therefore, generate each of the 10 new LUTs at **`LUT_3D_SIZE 9`** (`729` RGB triplets, `~18–22 KB` each, 10 LUTs ≈ `~200 KB`), keeping the combined 13-LUT pack strictly **`< 700 KB` (`< 1 MiB`)**!

Each `.cube` file must have a valid `TITLE`, `LUT_3D_SIZE 9`, `DOMAIN_MIN 0.0 0.0 0.0`, `DOMAIN_MAX 1.0 1.0 1.0`, exact `729` clamped `[0.0, 1.0]` RGB lines (R fastest, then G, then B per Adobe `.cube` spec), visually distinct non-trivial color grading transforms, and zero crushed-to-black artifacts:
1. `editorhub_cinematic_teal.cube` (teal shadows, warm skin highlights)
2. `editorhub_kodak_2383.cube` (classic film print S-curve + warm midtones)
3. `editorhub_fuji_velvia.cube` (vivid landscape greens & blues)
4. `editorhub_bleach_bypass.cube` (high-contrast silver-retention desaturation)
5. `editorhub_golden_hour.cube` (sunset amber lift & warm highlights)
6. `editorhub_nordic_cold.cube` (crisp desaturated slate-blue shadows)
7. `editorhub_cyber_dusk.cube` (magenta/cyan twilight split-tone)
8. `editorhub_vintage_sepia.cube` (warm archival sepia toning)
9. `editorhub_mono_tri_x.cube` (high-contrast Rec.709 B&W film curve)
10. `editorhub_pastel_matte.cube` (lifted matte blacks + soft pastel highlights)

---

## 4. Verification Tests & Commands (Mandatory Evidence)

- `crates/nle-plugin/tests/edge_cases_manifests.rs`: validates all `>= 7` manifests (including the 4 new ones), renders submit/poll templates, checks zero leaked secrets.
- `crates/nle-engine-ffi/tests/edge_cases_luts.rs`: validates all `>= 13` `.cube` LUTs parse via `Lut3D::from_cube_str`, produce distinct outputs across the 10 new LUTs (no accidental duplicates!), preserve alpha, and stay strictly `< 1 MiB` total.

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\ProgramData\mingw64\mingw64\bin;$env:LOCALAPPDATA\Microsoft\WinGet\Links;$env:PATH"
cargo test -p nle-plugin --test ecosystem_assets_validation
cargo test -p nle-plugin --test edge_cases_manifests
cargo test -p nle-engine-ffi --test lut_assets_validation
cargo test -p nle-engine-ffi --test edge_cases_luts
```
