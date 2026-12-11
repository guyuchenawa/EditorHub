# CURSOR_07: FX Presets & Adobe Interop Stress Tests

- **Exclusive Whitelist**:
  - `presets/fx/*.json`
  - `crates/nle-core/tests/fx_presets_schema.rs`
  - `crates/nle-engine-ffi/tests/edge_cases_interop.rs`
- **Requirements**:
  - Create 6 declarative FX preset JSONs under `presets/fx/` (`cinema_vignette_glow.json`, `soft_dream_bloom.json`, `retro_film_grain.json`, `green_screen_chroma.json`, `clean_luma_key.json`, `sharp_portrait_usm.json`) matching `nle_core::EffectPreset`.
  - Write `fx_presets_schema.rs` validating every JSON in `presets/fx/` + malformed JSON rejection.
  - Write `edge_cases_interop.rs` stressing `nle_engine_ffi::interop` with truncated/malformed `.psd`, `.xml`, `.prproj`, `.sesx`, `.epr` inputs (asserting clean `Err`, zero panics/crashes).
