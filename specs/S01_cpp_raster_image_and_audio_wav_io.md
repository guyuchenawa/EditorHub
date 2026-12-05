# Spec S01: C++20 Real Image/WAV Import & Sparse Tile Layer Color Adjustments

## 1. Goal & Context
Complete real-world media ingestion and non-destructive editing for both **Picture** (`src/raster/`) and **Audio** (`src/audio/`) workspaces in C++20:
- Currently `Picture` supports PSD import/export and PNG export, while dragging `.png`/`.jpg`/`.bmp` from Home Hub keeps a blank canvas, and layer-level Brightness/Contrast/Saturation adjustments are missing.
- Currently `Audio` Spectral Repair & EBU R128 LUFS operate on a seeded demo buffer; dropping/importing a `.wav` file should decode real PCM samples into the C++20 spectral buffer so users can inspect real spectrograms and LUFS loudness.

**Existing files to read/extend**:
- `scripts/setup_native_deps.ps1`
- `cpp/nle-engine/CMakeLists.txt`
- `cpp/nle-engine/include/nle_engine_c_api.h`
- `cpp/nle-engine/src/raster/raster_engine.{hpp,cpp}`
- `cpp/nle-engine/src/audio/spectral_engine.{hpp,cpp}`
- `cpp/nle-engine/src/c_api.cpp` & `tests/test_engine.cpp`
- `crates/nle-engine-ffi/src/{sys.rs,lib.rs}`
- `crates/nle-ui/src/{commands.rs,studio_views.rs}`
- `crates/nle-app/src/main.rs`

## 2. Owner & Scope
- **Owner**: `antigravity-lead` (`d:\editor`, branch `main`)
- **Exclusive Write Whitelist**:
  - `scripts/setup_native_deps.ps1`
  - `cpp/nle-engine/**`
  - `crates/nle-engine-ffi/src/**`
  - `crates/nle-ui/src/{commands.rs,studio_views.rs,lib.rs}`
  - `crates/nle-app/src/main.rs`
  - `PROGRESS.md`, `HANDOFF_STATE.json`

## 3. Interface Contract (Pure C11 ABI)
Add to `cpp/nle-engine/include/nle_engine_c_api.h`:
```c
/** Returns 1 if stb_image raster decoder was compiled in, 0 otherwise. */
uint32_t nle_raster_has_stb_image(void);

/**
 * Decodes an image file (PNG/JPG/BMP via stb_image when enabled, or PPM P6 fallback)
 * into a new 256x256 CoW sparse tile RasterDocument.
 */
NleStatus nle_raster_import_image(
    const char* input_path_utf8,
    NleRasterDocHandle** out_handle
);

/**
 * Applies Brightness (-1..1), Contrast (-1..1), and Saturation (0..2) in-place to
 * allocated tiles of a raster layer (pushing a CoW undo snapshot first).
 */
NleStatus nle_raster_adjust_layer_color(
    NleRasterDocHandle* handle,
    uint32_t layer_index,
    float brightness,
    float contrast,
    float saturation
);

/**
 * Decodes a RIFF WAV file (PCM16 / PCM24 / IEEE float32, mono or stereo) into
 * interleaved stereo f32 PCM (capped at max_frames). Pure C++20, zero external deps.
 */
NleStatus nle_audio_decode_wav_file(
    const char* input_wav_path_utf8,
    float* out_interleaved_stereo,
    size_t max_frames,
    size_t* out_frames_read,
    uint32_t* out_sample_rate
);
```

## 4. Implementation Steps
1. **Dependencies (`setup_native_deps.ps1` & `CMakeLists.txt`)**:
   - Add single-header `stb_image.h` download to `cpp/nle-engine/third_party/stb/stb_image.h` (gitignored, MinGW-w64 GCC 15 compatible, zero warnings with `-Wno-unused-function` if needed).
   - Detect `stb_image.h` in `CMakeLists.txt` (`NLE_ENABLE_STB_IMAGE`, define `NLE_HAS_STB_IMAGE=1` when present; fallback gracefully to PPM P6 loader when absent).
2. **C++20 Raster & Audio Implementations**:
   - Implement `RasterDocument::import_image(path)` and `RasterDocument::adjust_layer_color(layer_index, brightness, contrast, saturation)` with O(tiles) CoW snapshot undo/redo support.
   - Implement pure C++20 `decode_wav_file_stereo_f32` in `spectral_engine.{hpp,cpp}` supporting standard RIFF/WAVE PCM16, PCM24, and IEEE float32 (upmixing mono to stereo).
   - Expose all 4 pure C11 ABI functions in `nle_engine_c_api.h` and `c_api.cpp` wrapped in `ffi_guard`.
   - Add unit tests in `cpp/nle-engine/tests/test_engine.cpp` testing PNG round-trip import, CoW color adjustment + undo, and WAV decode round-trip!
3. **Rust FFI & App/UI Wiring**:
   - Bind safe wrappers in `crates/nle-engine-ffi` (`has_stb_image`, `RasterDocument::import_image`, `RasterDocument::adjust_layer_color`, `decode_wav_file`) with FFI unit tests.
   - Add `UiCommand::PhotoAdjustLayerColor { layer_index, brightness, contrast, saturation }` and clean Picture inspector sliders + Apply button in `crates/nle-ui/src/studio_views.rs` (zero double-borders, using `inspector_slider`).
   - Wire `open_file_in_workspace` in `crates/nle-app/src/main.rs` so `.png/.jpg/.jpeg/.bmp` loads real pixels into `self.raster_doc` and `.wav` loads real PCM into `self.spectral_pcm` + refreshes spectrogram & LUFS!

## 5. Verification Gate
- `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -fsyntax-only cpp/nle-engine/include/nle_engine_c_api.h`
- `cmake --build cpp/nle-engine/build` (0 warnings) & `ctest --test-dir cpp/nle-engine/build --output-on-failure` (1/1 passed)
- `cargo check --workspace --tests` (0 warnings) & `cargo test --workspace` (all tests passed)
- `cargo run -p nle-app -- --headless-smoke` (PASS)
- Update `PROGRESS.md` & `HANDOFF_STATE.json` checkpoint.
