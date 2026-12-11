# CURSOR_05: C++20 2D Affine Transform & 10-Mode Blend Compositor

- **Exclusive Whitelist**:
  - `cpp/nle-engine/src/processing/transform_compositor.hpp`
  - `cpp/nle-engine/src/processing/transform_compositor.cpp`
  - `cpp/nle-engine/tests/test_transform_compositor.cpp`
- **Requirements**:
  - Pure C++20 2D affine transform (`pos_x`, `pos_y`, `scale_x`, `scale_y`, `rotation_deg`, `anchor_x`, `anchor_y`, normalized 4-edge crop `crop_l/r/t/b`, `opacity`, and 10 `BlendMode`s `0..=9`: Normal, Multiply, Screen, Overlay, SoftLight, HardLight, Darken, Lighten, Difference, Add) compositing `src_rgba` over `dst_rgba` with bilinear sampling.
  - NaN/zero-size/OOB guards, zero C++ exceptions, MinGW-w64 GCC `-Wall -Wextra -Wpedantic` clean.
  - Standalone CTest verifying translation, 2x scale, 90° rotation, 50% crop, and pixel-accurate math for all 10 blend modes.
