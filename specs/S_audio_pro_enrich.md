# Spec: `S_audio_pro_enrich` — Broadcast Audio DSP, Automation & Mic Capture

## 1. Scope & Guardrails
- **Real-Time Audio Safety**: Zero `new`/`malloc`, zero `std::vector` resizing, zero `std::mutex` locks in `AudioProRack::process` and `miniaudio` capture/playback callbacks.
- **C++20 Core (`cpp/nle-engine/src/audio/audio_pro_dsp.{hpp,cpp}` + `audio_engine.{hpp,cpp}` + `audio_device_miniaudio.cpp`)**:
  1. **8-Band Parametric EQ (`NleParamEqBand`, `nle_audio_eq_frequency_response`)**:
     - High-pass, Low-pass, Low-shelf, High-shelf, Peaking/Bell filters; double-buffered coefficients for lock-free updates.
  2. **Broadcast Dynamics & Space Rack (`NleAudioProRackHandle`)**:
     - Compressor (threshold, ratio, attack, release, makeup) with atomic `gain_reduction_db`.
     - True-Peak Brickwall Limiter (`<= ceiling`).
     - De-Esser (bandpass sibilance detector + dynamic attenuation).
     - Algorithmic Reverb (Schroeder/comb+allpass, preallocated fixed buffers) & Stereo Delay (preallocated fixed delay line).
  3. **Per-Sample Automation (`nle_audio_apply_automation_gain_pan`)**:
     - Smooth linear/bezier gain (dB) and constant-power pan interpolation.
  4. **One-Click Vocal Polish & EBU R128 Normalize (`nle_audio_vocal_polish_and_normalize`)**:
     - HPF + gentle denoise + vocal presence EQ + compression + de-ess + EBU R128 loudness normalization (`-14 / -16 / -23 LUFS`).
  5. **Pitch-Preserving Time-Stretch (`nle_audio_time_stretch_wsola`)**:
     - WSOLA overlap-add time-stretch (`0.25x..4.0x`) preserving pitch.
  6. **Lock-Free Mic Capture (`nle_audio_capture_*`)**:
     - Preallocated SPSC `LockFreeAudioRingBuffer` in `AudioEngine` + `miniaudio` capture device (`ma_device_type_capture`), atomic input peak level dB.
- **Rust Core (`crates/nle-core/src/audio_pro.rs`)**:
  - `ParamEqFilterKind`, `ParamEqBandConfig`, `AudioProRackState`, `AutomationPoint`, `TrackAutomationLanes` (Volume dB, Pan, Mute + `evaluate_at` + `generate_auto_ducking_points`), `LoudnessTarget`, `TrackRecordState`.
  - Undoable Commands: `SetAudioProRackCommand`, `UpsertAutomationPointCommand`, `DeleteAutomationPointCommand`, `ApplyAutoDuckingCommand`, `ApplyVocalPolishCommand`, `ToggleTrackRecordArmCommand`.
- **UI (`crates/nle-ui/src/audio_pro_panel.rs` + `studio_views.rs` + `workspace.rs`)**:
  - Interactive 8-Band Parametric EQ curve canvas + Broadcast Dynamics/Space Rack + GR meter.
  - Audio Track Automation Lanes, Auto-Ducking, One-Click Vocal Polish & Loudness Normalize, Mic Record Arm (`R`) + Count-in + Record Start/Stop, Preserve Pitch toggle.
