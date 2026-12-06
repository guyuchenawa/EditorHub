//! FFI gate: EBU R128 Integrated LUFS within ±0.5 LU of −14 and −23 targets.

use nle_engine_ffi::measure_loudness;

fn peak_for_rms_dbfs(rms_dbfs: f64) -> f64 {
    10f64.powf(rms_dbfs / 20.0) * std::f64::consts::SQRT_2
}

fn mono_tone(sr: u32, seconds: f64, hz: f64, peak: f64) -> Vec<f32> {
    let n = (sr as f64 * seconds) as usize;
    let mut pcm = vec![0.0f32; n];
    for i in 0..n {
        let t = i as f64 / sr as f64;
        pcm[i] = (peak * (2.0 * std::f64::consts::PI * hz * t).sin()) as f32;
    }
    pcm
}

fn stereo_tone(sr: u32, seconds: f64, hz: f64, peak: f64) -> Vec<f32> {
    let n = (sr as f64 * seconds) as usize;
    let mut pcm = vec![0.0f32; n * 2];
    for i in 0..n {
        let t = i as f64 / sr as f64;
        let s = (peak * (2.0 * std::f64::consts::PI * hz * t).sin()) as f32;
        pcm[i * 2] = s;
        pcm[i * 2 + 1] = s;
    }
    pcm
}

#[test]
fn integrated_lufs_minus_23_mono_within_half_lu() {
    let sr = 48_000u32;
    let pcm = mono_tone(sr, 4.0, 1000.0, peak_for_rms_dbfs(-23.0));
    let m = measure_loudness(&pcm, sr, 1).expect("measure");
    assert!(
        (m.integrated_lufs + 23.0).abs() <= 0.5,
        "expected −23±0.5 LUFS, got {}",
        m.integrated_lufs
    );
    assert!(m.momentary_lufs.is_finite());
    assert!(m.short_term_lufs.is_finite());
    assert!(m.true_peak_dbtp.is_finite());
}

#[test]
fn integrated_lufs_minus_14_stereo_within_half_lu() {
    let sr = 48_000u32;
    // 1 kHz stereo: Integrated ≈ RMS_dBFS + ~3 → −17 dBFS RMS ≈ −14 LUFS
    let pcm = stereo_tone(sr, 4.0, 1000.0, peak_for_rms_dbfs(-17.0));
    let m = measure_loudness(&pcm, sr, 2).expect("measure");
    assert!(
        (m.integrated_lufs + 14.0).abs() <= 0.5,
        "expected −14±0.5 LUFS, got {}",
        m.integrated_lufs
    );
    assert!(m.momentary_lufs > -70.0);
    assert!(m.short_term_lufs > -70.0);
}

#[test]
fn stereo_minus23_dbfs_reads_about_minus20_lufs() {
    let sr = 48_000u32;
    let pcm = stereo_tone(sr, 4.0, 1000.0, peak_for_rms_dbfs(-23.0));
    let m = measure_loudness(&pcm, sr, 2).expect("measure");
    assert!(
        (m.integrated_lufs + 20.0).abs() <= 0.5,
        "expected −20±0.5 LUFS for −23 dBFS stereo, got {}",
        m.integrated_lufs
    );
}
