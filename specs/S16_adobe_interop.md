# S16: Adobe Creative Suite Bidirectional Interoperability (`PS / PR / AU / ME`)

## 1. Objective
Build a lightweight, high-compatibility **Adobe File Interop Engine** in C++20 (`cpp/nle-engine/src/interop/`), exposed through a pure C11 ABI (`include/nle_engine_c_api.h`) to Rust (`nle-engine-ffi` -> `nle-core` -> `nle-ui` -> `nle-app`), strictly obeying:
- `< 400 MB` unpacked Windows distributable budget
- MinGW-w64 GCC 15 (`-Wall -Wextra -Wpedantic`) zero-warning compilation
- Pure C11 ABI (`gcc -std=c11 -Wall -Wextra -Wpedantic -Werror`)
- Zero heavy SDKs / zero `openssl-sys` / `nle-core` strictly 4 pure-Rust crates
- Classic Apple HIG Solid Dark UI (no Liquid Glass) with full bilingual (`zh-CN` / `en-US`) `i18n`

---

## 2. Lightweight Third-Party Dependencies (`cpp/nle-engine/third_party/`, gitignored)
Provisioned reproducibly via `scripts/setup_native_deps.ps1` and conditionally detected by `CMakeLists.txt`:
1. **`pugixml`** (`third_party/pugixml/{pugiconfig.hpp,pugixml.hpp,pugixml.cpp}` -> `NLE_HAS_PUGIXML=1`)
2. **`miniz`** (`third_party/miniz/{miniz.h,miniz.c}` -> `NLE_HAS_MINIZ=1`)

Isolated fallback builds (`-DNLE_ENABLE_PUGIXML=OFF -DNLE_ENABLE_MINIZ=OFF`) must compile cleanly with zero warnings and return `NLE_ERR_UNSUPPORTED` where XML/Gzip is required.

---

## 3. Core C++20 Interop Modules (`cpp/nle-engine/src/interop/`)
1. **`interop_common.{hpp,cpp}`**:
   - `InteropReport` (`format`, `ok`, `summary`, `warnings[]`), JSON builder/parser helpers, RFC 3986 `file://localhost/...` URL encode/decode, safe bounds/endian readers.
2. **`psd_codec.{hpp,cpp}`** (Photoshop `.psd` Bidirectional):
   - **Read**: `8BPS` v1, RGB 8-bit & 16-bit (scaled to 8-bit), Layer and Mask Information (layer name, rect, opacity, visibility, blend mode Normal/Multiply/Screen/Overlay/Add, layer group divider `lsct`/`lsdk`, sparse layer mask channel `-2`), Raw (`0`) / RLE PackBits (`1`) / ZIP (`2`, `3` via `miniz`), direct load into `nle::raster::RasterDocument` (`256×256` CoW sparse tiles). Smart objects (`SoLd`/`SoLE`), vector/text/adjustment layers degrade gracefully by reading embedded raster cache and appending warnings to `InteropReport`.
   - **Write**: Standard `8BPS` v1 RGB 8-bit `.psd` with per-layer channels + sparse mask channel `-2` + RLE PackBits (`1`) compression by default, **plus mandatory flattened Composite Image Data** for native Photoshop / Premiere Pro / Windows Explorer previews.
3. **`fcp7_xml.{hpp,cpp}`** (Premiere Pro FCP7 `xmeml v4` Bidirectional):
   - Exact bidirectional `TimeTicks (600_000/s)` <-> Premiere `timebase` / `ntsc` conversion.
   - Multi-track `<video>` & `<audio>` tracks, `<clipitem>` (`name`, `start`, `end`, `in`, `out`, `<file><pathurl>file://localhost/...</pathurl>`), basic opacity/motion keyframes, `<transitionitem>` Cross Dissolve, and `<marker>` timeline markers.
4. **`edl_codec.{hpp,cpp}`** (CMX 3600 `.edl` Bidirectional):
   - Standard cuts (`C`) and dissolves (`D`) with `HH:MM:SS:FF` timecode, `* FROM CLIP NAME:`, and `* SOURCE FILE:`.
5. **`prproj_importer.{hpp,cpp}`** (Premiere `.prproj` Best-Effort Read-Only):
   - Gzip (`0x1F 0x8B`) inflate via `miniz` (plus raw XML support), extract media paths, sequence resolution/FPS, video/audio clip ranges, and report unsupported Adobe proprietary effects into `InteropReport.warnings[]`. Export strictly forbidden (use FCP7 XML).
6. **`sesx_codec.{hpp,cpp}`** (Audition `.sesx` Bidirectional + BWF `.wav`):
   - UTF-8 `<sesx>` -> `<session sampleRate="48000" bitDepth="32">` -> `<files>` -> `<tracks>` -> `<audioTrack>` -> `<audioClip>` with mute/solo, sample offsets, source in/out, gain dB, fade in/out, and markers.
   - Broadcast Wave Format (`.wav` with 602-byte `bext` timecode chunk) export.
7. **`epr_importer.{hpp,cpp}`** (Media Encoder `.epr` Read-Only Preset Import):
   - Parse `.epr` XML dimensions, FPS, video/audio bitrates, audio sample rate, container/codec hints; emit EditorHub `EncoderPreset` JSON mapped via `nle_encoder_probe_capabilities()` to the best local LGPL-safe HW/SW encoder with fallback warnings in `InteropReport`.

---

## 4. Pure C11 ABI & Rust / UI Integration
- **C11 ABI (`include/nle_engine_c_api.h`)**: `nle_interop_has_pugixml`, `nle_interop_has_miniz`, `nle_interop_psd_{import,export}`, `nle_interop_fcp7_xml_{import,export}`, `nle_interop_edl_{import,export}`, `nle_interop_prproj_import`, `nle_interop_sesx_{import,export}`, `nle_interop_bwf_wav_export`, `nle_interop_epr_import`.
- **`crates/nle-engine-ffi`**: Safe RAII wrappers in `src/interop.rs`.
- **`crates/nle-core`**: Pure-Rust `src/interop.rs` neutral exchange types, bidirectional `Project`/`Sequence` conversion, undoable `ImportInteropSequenceCommand`, and Home Hub extension routing (`.psd` -> Picture, `.xml`/`.prproj`/`.edl` -> Video, `.sesx` -> Audio, `.epr` -> Encoder).
- **`crates/nle-ui` & `crates/nle-app`**:
  - `File` menu **"Import Adobe File..."** and **"Export for Adobe..."** submenu (`FCP7 XML`, `CMX 3600 EDL`, `Photoshop PSD`, `Audition SESX`, `BWF WAV`).
  - Solid-dark bilingual **Adobe Interop Compatibility Report** panel/toast displaying warnings cleanly.
  - Home Hub drag-and-drop automatic dispatch for `.psd`, `.xml`, `.prproj`, `.edl`, `.sesx`, `.epr`.

---

## 5. Verification Gates
1. `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror` header check.
2. CTest `nle_interop_tests` (native ALL ON + isolated fallback ALL OFF):
   - 3-layer `.psd` (mixed blend modes + layer mask) round-trip verifying layer count, pixels, alpha/mask, and Composite preview.
   - FCP7 XML (2 video + 2 audio + transition + markers) round-trip verifying exact `TimeTicks` & path zero-drift.
   - CMX 3600 `.edl` round-trip.
   - `.prproj` Gzip XML best-effort import + warning capture.
   - `.sesx` multi-track round-trip + BWF `.wav` `bext` chunk verification.
   - `.epr` preset import + LGPL codec probe mapping.
   - Fault-tolerance tests on truncated/malformed `.psd`, `.prproj`, `.xml`, `.edl`, `.sesx`, `.epr`.
3. `cargo check --workspace --tests` (0 warnings), `cargo test --workspace` (100% pass), `--headless-smoke`, `nle-core` strictly 4 deps, `openssl-sys` absent, and `< 400 MB` Windows dual-package build.
