# S_ps_01: C++20 256×256 CoW Sparse Tile & Non-Destructive Layer Tree Core

## 1. Objective
Upgrade `cpp/nle-engine/src/raster/` into a production Photoshop-class non-destructive raster core supporting `8192×8192` sparse canvases with minimal memory, 12 standard blend modes, nested layer groups, non-destructive adjustment layers, layer masks & clipping masks, dirty-rect partial compositing, real-time RGB/Luma histograms, multi-format image I/O (`PNG/JPG/BMP/TGA/PSD`), and strict pure-C11 ABI.

## 2. Architecture & File Plan
- **`cpp/nle-engine/src/raster/tile_store.{hpp,cpp}` (NEW)**:
  - `256×256` `TileData` (RGBA8 + 2-level Mipmap cache `128×128`, `64×64`) managed via `std::shared_ptr<const TileData>` Copy-on-Write (`ensure_unique()`).
  - `DirtyRect` union/clamp accumulator so unchanged tiles are never recomposited.
- **`cpp/nle-engine/src/raster/raster_engine.{hpp,cpp}` (UPGRADED)**:
  - Layer kinds: `Raster`, `Group`, `SolidFill`, `GradientFill`, `Text`, `Adjustment` (`BrightnessContrast`, `Levels`, `Curves`, `HueSaturation`, `ColorBalance`, `BlackAndWhite`, `Lut3D`).
  - Layer attributes: `parent_id` (nested groups), `visible`, `opacity`, `fill_opacity`, `blend_mode` (12 modes: `Normal`, `Multiply`, `Screen`, `Overlay`, `Add`, `SoftLight`, `HardLight`, `Darken`, `Lighten`, `ColorDodge`, `ColorBurn`, `Difference`), `lock_alpha`, `lock_position`, `lock_all`, `clipping_mask`, `has_mask` + sparse `mask_tiles`.
  - Named CoW History stack (100 steps, `undo()`, `redo()`, `jump_to_history(index)`).
  - `composite_dirty(NleRasterDirtyRect* out_dirty)` partial tile recompositing + `compute_histogram(NleRasterHistogram&)`.
- **`cpp/nle-engine/src/raster/image_io.{hpp,cpp}` (NEW)**:
  - Multi-format import/export via `stb_image.h` / `stb_image_write.h` (`PNG`, `JPEG`, `BMP`, `TGA`) with pure-C++ PPM fallback, plus `psd_codec` updated for all 12 blend modes and mandatory flattened Composite Image Data.
- **Pure C11 ABI (`include/nle_engine_c_api.h` + `src/c_api.cpp`)**:
  - Extend `NleRasterBlendMode` (12 modes), add `NleRasterLayerKind`, `NleRasterAdjustmentKind`, `NleRasterAdjustmentParams`, `NleRasterLayerExtInfo`, `NleRasterDirtyRect`, `NleRasterHistogram`, and `nle_raster_*` C11 functions.

## 3. Verification Gate (`nle_ps_core_tests`)
- `8192×8192` canvas allocates `<= 4` sparse tiles on a single stroke (`< 2 MB` RAM).
- 100-step CoW Undo/Redo isolates mutations without copying untouched tiles.
- Pixel accuracy test across all 12 Photoshop blend modes + Clipping Mask + Non-destructive Adjustment Layer.
- Dirty-rect partial composite matches full composite bit-for-bit.
- PNG / JPG / BMP / TGA / PSD export & re-import round-trip.
- `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror`, Native CTest & ALL-OFF Fallback CTest 100% pass, 0 warnings.
