# S_ps_02: C++20 Brush/Retouch Tools, Selection Engine, Geometry & Raster Filters

## 1. Objective
Implement Photoshop-class drawing, retouching, selection, geometry/transform, filter, and subject-cutout engines in C++20 (`cpp/nle-engine/src/raster/`), exposed cleanly via pure C11 ABI.

## 2. Architecture & File Plan
- **`cpp/nle-engine/src/raster/brush_engine.{hpp,cpp}` (NEW)**:
  - Stateful stroke pipeline (`stroke_begin`, `stroke_move`, `stroke_end`) with **Catmull-Rom spline smoothing** & spacing accumulator.
  - Tools: `Brush`, `Pencil`, `Eraser`, `CloneStamp` (Alt source + aligned/non-aligned), `SpotHealing` (neighborhood ring texture infill + feathered blend), `FloodFill` (tolerance + contiguous/global), `Gradient` (Linear/Radial), `Eyedropper` (1×1, 3×3, 5×5).
- **`cpp/nle-engine/src/raster/selection_engine.{hpp,cpp}` (NEW)**:
  - Full-canvas 8-bit selection mask (`0..255`) with boolean ops (`Replace`, `Add`, `Subtract`, `Intersect`) on Rect/Ellipse Marquee, Free/Polygon Lasso, Magic Wand (tolerance + contiguous), Color Range.
  - Modifiers: `Feather`, `Expand/Contract`, `Invert`, `Clear`, and contour boundary segment extraction for GPU Marching Ants.
- **`cpp/nle-engine/src/raster/raster_filters.{hpp,cpp}` (NEW)**:
  - Geometry: Canvas Crop, Image Resize (`Bilinear`/`Bicubic`/`Lanczos3`), Canvas Resize, Layer Free Transform.
  - Filters: Gaussian Blur, Motion Blur, USM Sharpen, High Pass, Edge-Preserving Denoise, Vignette.
  - One-Click Subject Cutout (`auto_subject_mask`) via `compute_smart_matte_rgba8`.

## 3. Verification Gate (`nle_ps_tools_tests`)
- Catmull-Rom smooth stroke continuity, Pencil, Eraser, Clone Stamp, Spot Healing, Flood Fill, Gradient, Eyedropper.
- Selection Rect/Ellipse/Lasso/MagicWand/ColorRange + Boolean + Feather + Expand/Contract + Invert + Contours + clipped painting.
- Crop, Lanczos3 Resize, Free Transform, all 6 filters, and Subject Cutout mask.
- `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror`, Native & Fallback CTest 100% pass, 0 warnings.
