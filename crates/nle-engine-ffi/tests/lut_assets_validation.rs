//! S09: every packaged `.cube` LUT, plus regressions for the NV12 stride guard
//! and the MIDI input-device mutex re-entrancy fix.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use nle_engine_ffi::sys::{self, NleStatus};
use nle_engine_ffi::{midi_list_input_devices, nv12_to_rgba8, EngineError, Lut3D, MidiEngine};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn every_packaged_cube_parses_and_grades_in_range() {
    let dir = repo_root().join("assets/luts");
    let mut cubes: Vec<_> = fs::read_dir(&dir)
        .expect("assets/luts")
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("cube"))
        .collect();
    cubes.sort();
    assert!(
        cubes.len() >= 3,
        "expected the curated LUT pack, found {}",
        cubes.len()
    );

    let mut total_bytes = 0u64;
    for path in &cubes {
        let text = fs::read_to_string(path).expect("read cube");
        total_bytes += text.len() as u64;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("cube");
        assert!(text.contains("LUT_3D_SIZE"), "{name} missing LUT_3D_SIZE");
        assert!(!text.to_ascii_lowercase().contains("sk-"), "{name} contains a secret token");

        let lut = Lut3D::from_cube_str(&text).unwrap_or_else(|e| panic!("{name} failed to parse: {e}"));
        assert!(lut.grid_size() >= 2, "{name} grid {}", lut.grid_size());

        let mut rgba = vec![0u8; 4 * 4 * 4];
        for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
            let v = (40 + i * 50) as u8;
            px.copy_from_slice(&[v, 255 - v, 128, 255]);
        }
        let original = rgba.clone();
        lut.apply_rgba8_inplace(&mut rgba, 4, 4, 0.0)
            .unwrap_or_else(|e| panic!("{name} intensity 0: {e}"));
        assert_eq!(rgba, original, "{name} intensity 0 must be a no-op");

        lut.apply_rgba8_inplace(&mut rgba, 4, 4, 1.0)
            .unwrap_or_else(|e| panic!("{name} apply: {e}"));
        let again = {
            let mut second = original.clone();
            lut.apply_rgba8_inplace(&mut second, 4, 4, 1.0).expect("reapply");
            second
        };
        assert_eq!(rgba, again, "{name} grade must be deterministic");
        for px in rgba.chunks_exact(4) {
            assert_eq!(px[3], 255, "{name} must preserve alpha");
        }
        assert!(
            rgba.chunks_exact(4).any(|px| px[0] > 0 || px[1] > 0 || px[2] > 0),
            "{name} crushed the frame to black"
        );
    }
    assert!(total_bytes < 1_048_576, "LUT pack is {total_bytes} bytes");
}

#[test]
fn nv12_rejects_short_uv_stride_and_accepts_a_legal_plane() {
    let y = [16u8, 235, 16, 235, 16, 235, 16, 235];
    let uv = [128u8, 128, 128, 128];
    let mut rgba = [7u8; 32];

    let short_uv = unsafe {
        sys::nle_proc_nv12_to_rgba8(y.as_ptr(), 4, uv.as_ptr(), 0, 4, 2, rgba.as_mut_ptr(), 16)
    };
    assert_eq!(short_uv, NleStatus::ErrInvalidArg);
    assert_eq!(rgba[0], 7, "rejected call must not write the output");

    let narrow_uv = unsafe {
        sys::nle_proc_nv12_to_rgba8(y.as_ptr(), 4, uv.as_ptr(), 2, 4, 2, rgba.as_mut_ptr(), 16)
    };
    assert_eq!(narrow_uv, NleStatus::ErrInvalidArg);

    assert_eq!(
        nv12_to_rgba8(&y, 4, &uv, 0, 4, 2),
        Err(EngineError::InvalidArg)
    );

    let converted = nv12_to_rgba8(&y, 4, &uv, 4, 4, 2).expect("legal nv12");
    assert_eq!(converted.len(), 4 * 2 * 4);
    assert!(converted.chunks_exact(4).all(|px| px[3] == 255));
}

#[test]
fn midi_input_reopen_returns_without_deadlock() {
    let devices = midi_list_input_devices().unwrap_or_default();
    let index = devices.first().map(|d| d.device_index).unwrap_or(0);
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        let engine = MidiEngine::new(48_000).expect("midi engine");
        let first = engine.open_input_device(index);
        let second = engine.open_input_device(index);
        engine.close_input_device();
        engine.close_input_device();
        let still_open = engine.is_input_device_open();
        let _ = tx.send((first.is_ok(), second.is_ok(), still_open));
    });

    let (first_ok, second_ok, still_open) = rx
        .recv_timeout(Duration::from_secs(3))
        .expect("open/close/open deadlocked on hw_mutex_");
    assert!(!still_open, "device must be closed after the re-entrant sequence");
    if devices.is_empty() {
        assert!(!first_ok && !second_ok);
    } else if first_ok {
        assert!(second_ok, "re-open of an already open device must return");
    }
}
