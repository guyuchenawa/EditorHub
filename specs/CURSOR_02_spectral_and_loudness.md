# Spec CURSOR_02: C++20 High-Precision STFT Spectral Processor & EBU R128 Reference Loudness Meter

- **Task ID**: `CURSOR-02-SPECTRAL`
- **Owner**: `cursor-partner`
- **Worktree / Branch**: `d:\editorhub-cursor` (`feat/cursor-collab`)
- **Zero-Conflict Exclusive File Whitelist**:
  - `cpp/nle-engine/src/audio/spectral_processor.hpp` (NEW)
  - `cpp/nle-engine/src/audio/spectral_processor.cpp` (NEW)
  - `cpp/nle-engine/tests/test_spectral_processor.cpp` (NEW)
  - `cpp/nle-engine/CMakeLists.txt` (register `src/audio/spectral_processor.cpp` in `nle_engine` with `-Wno-maybe-uninitialized` under GCC for PocketFFT, and add `nle_spectral_processor_tests` CTest target)
- **Forbidden Files**: Do NOT modify `src/audio/spectral_engine.{hpp,cpp}` (keep existing FFI endpoints untouched until merge), `include/nle_engine_c_api.h`, `PROGRESS.md`, `HANDOFF_STATE.json`, `crates/nle-ui/`, or `crates/nle-app/`.

---

## 1. Engineering Objectives

Deliver a studio-grade C++20 spectral repair & broadcast loudness engine in `cpp/nle-engine/src/audio/spectral_processor.{hpp,cpp}` backed by the already-provisioned MinGW-w64-compatible single-header `PocketFFT` (`cpp/nle-engine/third_party/pocketfft/pocketfft_hdronly.h`, guarded by `#ifdef NLE_HAS_POCKETFFT` with clean radix-2 Cooley-Tukey fallback when `NLE_ENABLE_POCKETFFT=OFF`).

### 1.1 Public C++20 API (`nle::audio::SpectralProcessor`)
Namespace: `nle::audio`
- **Types**:
  ```cpp
  struct StftConfig {
      uint32_t sample_rate = 48000;
      uint32_t fft_size = 1024;   // power of 2 in [256, 8192]
      uint32_t hop_size = 256;    // 75% overlap Hann COLA by default
      uint32_t channels = 2;
  };

  struct NoisePrintProfile {
      uint32_t fft_size = 1024;
      uint32_t sample_rate = 48000;
      std::vector<float> mean_power; // size = fft_size / 2 + 1
      std::vector<float> std_power;  // size = fft_size / 2 + 1
  };

  struct SpectralPatch {
      double start_sec = 0.0;
      double end_sec = 0.0;
      float low_hz = 0.0f;
      float high_hz = 0.0f;
      float attenuation_db = -24.0f; // <= 0.0 dB
      float feather_ratio = 0.15f;   // cosine taper at edges [0.0, 0.45] to prevent musical artifacts
  };

  struct EbuR128Report {
      float momentary_lufs = -70.0f;   // 400ms window
      float short_term_lufs = -70.0f;  // 3.0s window
      float integrated_lufs = -70.0f;  // ITU-R BS.1770-4 absolute (-70 LUFS) + relative (-10 LU) dual-gate
      float loudness_range_lu = 0.0f;  // LRA (10th to 95th percentile of gated short-term blocks)
      float true_peak_dbtp = -120.0f;  // 4x polyphase FIR oversampled true peak
  };
  ```
- **Core Methods**:
  1. `NleStatus capture_noise_print(const float* interleaved_pcm, size_t frame_count, const StftConfig& cfg, NoisePrintProfile& out_profile) noexcept;`
     - Computes per-bin mean and standard deviation power spectra over the noise-only segment using Hann-windowed STFT.
  2. `NleStatus denoise_wiener(const float* in_pcm, float* out_pcm, size_t frame_count, const StftConfig& cfg, const NoisePrintProfile& profile, float reduction_strength, float spectral_floor_db = -30.0f) noexcept;`
     - Performs COLA 75%-overlap Hann analysis/synthesis with **Ephraim-Malah / Wiener gain smoothing** (`alpha = 0.92` decision-directed a-priori SNR estimate) to suppress broadband noise without musical-noise ringing.
  3. `NleStatus attenuate_patches(const float* in_pcm, float* out_pcm, size_t frame_count, const StftConfig& cfg, const std::vector<SpectralPatch>& patches) noexcept;`
     - Applies smooth cosine-feathered time-frequency gain masks across one or more `SpectralPatch` regions and reconstructs via exact COLA overlap-add.
  4. `NleStatus measure_ebu_r128(const float* interleaved_pcm, size_t frame_count, uint32_t sample_rate, uint32_t channels, EbuR128Report& out_report) noexcept;`
     - Exact ITU-R BS.1770-4 Stage-1 pre-filter (+4 dB high-shelf at ~1681.97 Hz) + Stage-2 RLB high-pass (~38.13 Hz), bilinear-transformed for arbitrary sample rates (`44100`, `48000`, `96000`).
     - 400ms overlapping (100ms hop) blocks with absolute gate (`-70.0 LUFS`) followed by relative gate (`ungated_avg - 10.0 LU`).
     - 4x polyphase windowed-sinc FIR oversampling for True Peak (`dBTP`).
  5. **Strict Safety**: Never throw exceptions across APIs; validate null pointers, non-power-of-two `fft_size`, zero channels/frames, and `NaN`/`Inf` safety.

### 1.2 Standalone CTest Suite (`cpp/nle-engine/tests/test_spectral_processor.cpp`)
Register `nle_spectral_processor_tests` in `CMakeLists.txt`. Must verify quantitatively:
1. **COLA Perfect Reconstruction**: Passing an untouched multi-tone signal through `attenuate_patches` with empty patches yields `< -80 dB` reconstruction error (`RMS diff < 1e-4`).
2. **Noise Print + Wiener Denoise SNR Gain**: Synthesize 2 seconds of `1000 Hz` sine (`0.25` amplitude) + deterministic broadband white noise (`0.08` RMS) preceded by 0.5s noise-only lead-in; capture noise print from lead-in, run `denoise_wiener(..., 0.85f)`, and assert **SNR improvement >= +10.0 dB** while preserving the 1 kHz tone within `±2.0 dB`.
3. **Time-Frequency Region Repair**: Synthesize `440 Hz` voice tone + `3000 Hz` hum burst in `[0.5s, 1.5s]`; apply `SpectralPatch` over `[0.45s, 1.55s]`, `[2800 Hz, 3200 Hz]`, `-30 dB`; verify 3 kHz bin energy inside `[0.6s, 1.4s]` drops by **`>= 18 dB`** while 440 Hz tone energy stays within `±1.0 dB`.
4. **EBU R128 Calibration Accuracy**: Generate 4 seconds of stereo `1000 Hz` sine at `-23.0 dBFS` RMS (peak = `10^(-23/20) * sqrt(2)` per channel -> ITU-R BS.1770-4 stereo sum reads `-20.0 LUFS`, or single-channel / `-26.01 dBFS` per stereo channel reads `-23.0 LUFS`); verify `integrated_lufs` is within **`±0.5 LU`** of the exact ITU-R BS.1770-4 theoretical value AND verify `true_peak_dbtp` catches inter-sample peak > 0 dBTP on a `fs/4` phase-shifted `0 dBFS` sine!
5. **Fallback Build (`NLE_ENABLE_POCKETFFT=OFF`)**: Zero warnings and 100% pass with radix-2 fallback.

---

## 2. Verification Commands (Mandatory Evidence)

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\ProgramData\mingw64\mingw64\bin;$env:LOCALAPPDATA\Microsoft\WinGet\Links;$env:PATH"
cmake -S cpp/nle-engine -B cpp/nle-engine/build -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build cpp/nle-engine/build --parallel
ctest --test-dir cpp/nle-engine/build --output-on-failure
```
