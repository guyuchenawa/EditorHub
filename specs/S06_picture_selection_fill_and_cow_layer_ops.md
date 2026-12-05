# Spec S06: Picture Workspace Selection Fill/Clear & C++20 CoW Layer Operations

## 1. Goal & Context
Elevate the `Picture` (`256×256` CoW sparse tile) workspace toward Photoshop-class daily usability while strictly executing all pixel/tile operations inside C++20:
- Add instant `O(tile_ptrs)` CoW layer duplication, CoW-undoable layer reordering (move up/down), and CoW-undoable rectangular selection fill / clear (`a = 0`) in `cpp/nle-engine/src/raster/`.
- Add a `Select` marquee tool alongside `Brush` and `Eraser` in `PhotoStudioView`, dashed selection overlay, `Fill Selection` / `Clear Selection`, `Import Image (PNG/JPG/BMP)`, and per-layer `Up` / `Down` / `Dup` controls.

Key files read/modified:
- `cpp/nle-engine/include/nle_engine_c_api.h`
- `cpp/nle-engine/src/raster/raster_engine.{hpp,cpp}`
- `cpp/nle-engine/src/c_api.cpp`
- `cpp/nle-engine/tests/test_engine.cpp`
- `crates/nle-engine-ffi/src/{sys.rs,lib.rs}`
- `crates/nle-ui/src/{commands.rs,studio_views.rs,lib.rs}`
- `crates/nle-app/src/main.rs`

## 2. Owner & Scope
- **Owner**: `antigravity-lead` (`d:\editor`, branch `main`)
- **Exclusive Write Whitelist**: Only the files listed above (zero overlap with `S03` `cursor-partner` whitelist).

## 3. Contract
### C11 ABI (`cpp/nle-engine/include/nle_engine_c_api.h`)
```c
NleStatus nle_raster_move_layer(
    NleRasterDoc* doc,
    uint32_t from_index,
    uint32_t to_index
);

NleStatus nle_raster_duplicate_layer(
    NleRasterDoc* doc,
    uint32_t layer_index,
    uint32_t* out_new_index
);

NleStatus nle_raster_fill_rect(
    NleRasterDoc* doc,
    uint32_t layer_index,
    uint32_t x,
    uint32_t y,
    uint32_t width,
    uint32_t height,
    uint8_t r,
    uint8_t g,
    uint8_t b,
    uint8_t a
);
```
- All 3 functions push a CoW undo snapshot before mutating, validate bounds, and never throw across the C11 ABI.
- `nle_raster_duplicate_layer` copies `std::shared_ptr<RgbaTile>` & `std::shared_ptr<MaskTile>` maps shallowly (zero pixel memory copied until a tile is later written via `ensure_unique_tile`).
- `nle_raster_fill_rect` clamps rect to canvas `[0..width_, 0..height_]` and touches only intersecting `256×256` tiles (when `a == 0`, clears pixels in already-allocated tiles without allocating blank tiles!).

### Rust FFI (`crates/nle-engine-ffi/src/lib.rs`)
- `RasterDocument::move_layer(&mut self, from_index: u32, to_index: u32) -> Result<(), EngineError>`
- `RasterDocument::duplicate_layer(&mut self, layer_index: u32) -> Result<u32, EngineError>`
- `RasterDocument::fill_rect(&mut self, layer_index: u32, x: u32, y: u32, w: u32, h: u32, rgba: [u8; 4]) -> Result<(), EngineError>`

### UI Commands (`crates/nle-ui/src/commands.rs`)
- `UiCommand::PhotoMoveLayer { from_index: usize, to_index: usize }`
- `UiCommand::PhotoDuplicateLayer { layer_index: usize }`
- `UiCommand::PhotoFillRect { layer_index: usize, x: u32, y: u32, width: u32, height: u32, rgba: [u8; 4] }`
- `UiCommand::PhotoImportImage { path: Option<String> }`

## 4. Implementation Steps
1. **C++20 Sparse Raster Ops**: Implement `move_layer`, `duplicate_layer`, and `fill_rect` in `raster_engine.{hpp,cpp}`, expose C11 ABI in `nle_engine_c_api.h` + `c_api.cpp`, and add CoW sharing + undo + clear-rect unit tests in `test_engine.cpp`.
2. **Rust FFI**: Bind and wrap all 3 endpoints in `nle-engine-ffi` and assert them in `ffi_phase6_spectral_lufs_and_sparse_raster`.
3. **Picture UI & App Wiring**:
   - Upgrade `PhotoStudioView` tool mode to `PhotoTool::{Brush, Eraser, Select}` with solid-dark segmented buttons (no emojis, no Liquid Glass), marquee drag rect overlay, `Fill Selection` / `Clear Selection`, `Import Image`, and per-layer `Up` / `Down` / `Dup` buttons.
   - Wire all 4 `UiCommand` handlers in `crates/nle-app/src/main.rs` with live composite refresh & Video live-link update + unit tests in `nle-ui` and `nle-app`.

## 5. Verification Gate
- `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -fsyntax-only cpp/nle-engine/include/nle_engine_c_api.h`
- `cmake --build cpp/nle-engine/build --parallel && ctest --test-dir cpp/nle-engine/build --output-on-failure`
- `cargo check --workspace --tests` (0 warnings)
- `cargo test --workspace` (100% pass)
- `cargo run -p nle-app -- --headless-smoke`
