# Spec S08: Live 3D LUT Browser, C++20 LUT Grading Pipeline & Package Bundling

## 1. Goal & Context
Directly pair with `cursor-partner`'s `S03` deliverable (`assets/luts/*.cube`) without touching any file in `S03`'s exclusive write whitelist:
- Add optional `lut_path: Option<String>` and `lut_intensity: f32` (default `1.0`) to `ColorGradeParams` in `nle-core` (`#[serde(default)]` backwards-compatible with all existing `.proj` files).
- Auto-discover `assets/luts/*.cube` in `nle-app`, cache parsed C++20 `Lut3D` handles (`nle_lut3d_load_cube`), and apply `Lut3D::apply_rgba8` during real-time preview & FFmpeg export evaluation (blended by `lut_intensity`).
- Add a clean **3D LUT (`.cube`)** dropdown + **LUT Intensity** slider in the Video Clip Inspector (`crates/nle-ui/src/workspace.rs`, solid dark HIG style).
- Update `scripts/package_windows.ps1` to stage `assets/luts/*.cube` into `dist/EditorHub/assets/luts/` when present (strictly keeping unpacked total `< 400 MB`).

## 2. Owner & Scope
- **Owner**: `antigravity-lead` (`d:\editor`, branch `main`)
- **Exclusive Write Whitelist** (ZERO overlap with `S03` `cursor-partner`):
  - `crates/nle-core/src/model.rs`
  - `crates/nle-ui/src/{commands.rs,workspace.rs}`
  - `crates/nle-app/src/main.rs`
  - `scripts/package_windows.ps1`
  - `specs/S08_live_3d_lut_browser_and_packaging.md`
  - `PROGRESS.md`, `HANDOFF_STATE.json`

## 3. Contract
- `ColorGradeParams`:
  - `#[serde(default)] pub lut_path: Option<String>`
  - `#[serde(default = "default_one")] pub lut_intensity: f32`
- `UiSnapshot`:
  - `pub available_luts: Vec<String>` (relative/file names discovered under `assets/luts/*.cube`)
- `nle-app`:
  - `lut_cache: HashMap<String, Lut3D>` (lazy-loaded via `Lut3D::from_cube_file`)
  - Applied in `evaluate_preview_frame()` whenever `clip.color_grade.lut_path` is `Some(path)` and `lut_intensity > 0.0`.

## 4. Verification Gate
- `cargo check --workspace --tests` (0 warnings)
- `cargo test --workspace` (100% pass, including new S08 unit test writing a temp `.cube` LUT and verifying live preview pixel shift)
- `cargo run -p nle-app -- --headless-smoke`
