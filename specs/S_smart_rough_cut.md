# S_smart_rough_cut: Smart Beat-Sync & Transcript Rough-Cut Engine + Slider UI Polish

## 1. Scope
1. **Classic Apple HIG Solid Dark Slider Styling (`crates/nle-ui`)**:
   - Unified `4px` rail height, `WELL_BG` track with 1px `STROKE_SUBTLE` hairline border, `ACCENT_PRIMARY` trailing fill, and crisp circular thumb (`radius 5.5`).
2. **C++20 Beat & Silence Detector (`cpp/nle-engine/src/audio/beat_detector.{hpp,cpp}`)**:
   - Self-contained radix-2 FFT + Hann-windowed STFT spectral flux (weighted `2.5x` on `40–160 Hz` kick band and `1.5x` on `2–8 kHz` snare/hat band) for beat/downbeat detection and BPM estimation.
   - 10 ms RMS dBFS silence detector with configurable `threshold_db`, `min_silence_ms`, and `padding_ms`.
   - Pure C11 ABI (`nle_audio_detect_beats`, `nle_audio_detect_silences`) in `include/nle_engine_c_api.h`.
3. **Rust Core Atomic Rough-Cut Commands (`crates/nle-core`)**:
   - `BatchRippleDeleteRangesCommand`: sorts/merges ranges, splits/trims clips across all unlocked tracks, adds short anti-pop audio fades, shifts subsequent clips & subtitles, 1-step `Undo/Redo`.
   - `AutoBeatSyncAssembleCommand`: filters beats (`Every1Beat` / `Every2Beats` / `Every4Beats` / `DownbeatsOnly`) and lays out media pool clips seamlessly onto target video track, 1-step `Undo/Redo`.
   - `DeleteSubtitleCuesCommand`: deletes subtitle cues with optional synchronized timeline ripple delete.
4. **3-Tab Smart Cut UI (`crates/nle-ui` & `crates/nle-app`)**:
   - `Beat-Sync`, `Silence Cut`, and `Text Rough-Cut` tabs in Video right panel + timeline ruler beat markers + bilingual `i18n`.

## 2. Verification Gates
- `gcc -std=c11 -Wall -Wextra -Wpedantic -Werror -Icpp/nle-engine/include -fsyntax-only cpp/nle-engine/include/nle_engine_c_api.h`
- CTest `nle_beat_detector_tests` + full Native & ALL-OFF Fallback CTest (`7/7 PASSED`)
- `cargo check --workspace --tests` (0 warnings) & `cargo test --workspace` (100% pass)
- `scripts/run_automated_tests.ps1` (**8/8 stages PASS**) & `< 400 MB` portable bundle.
