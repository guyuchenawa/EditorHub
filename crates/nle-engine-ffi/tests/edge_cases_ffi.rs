//! FFI boundary checks for LUT / MIDI parsers (CURSOR_04 / Task 4).

use std::fs;

use nle_engine_ffi::{midi_import_smf_file, Lut3D};

fn tiny_valid_cube() -> &'static str {
    "\
LUT_3D_SIZE 2
DOMAIN_MIN 0.0 0.0 0.0
DOMAIN_MAX 1.0 1.0 1.0
0.0 0.0 0.0
1.0 0.0 0.0
0.0 1.0 0.0
1.0 1.0 0.0
0.0 0.0 1.0
1.0 0.0 1.0
0.0 1.0 1.0
1.0 1.0 1.0
"
}

#[test]
fn malformed_cube_is_rejected() {
    assert!(Lut3D::from_cube_str("").is_err());
    assert!(Lut3D::from_cube_str("TITLE only\n").is_err());
    assert!(Lut3D::from_cube_str("LUT_3D_SIZE 2\n0 0 0\n").is_err()); // truncated table
    assert!(Lut3D::from_cube_str("LUT_1D_SIZE 2\n0 0 0\n1 1 1\n").is_err());
    assert!(Lut3D::from_cube_str("LUT_3D_SIZE 1\n0 0 0\n").is_err()); // size < 2
    assert!(Lut3D::from_cube_str("LUT_3D_SIZE abc\n").is_err());
    assert!(Lut3D::from_cube_str("not_a_token 1 2 3\n").is_err());
}

#[test]
fn nan_and_inf_cube_entries_currently_parse() {
    // Documented MEDIUM finding: std::stof accepts nan/inf and no isfinite guard exists.
    // This test locks current behavior so a hardening fix can flip the expectation.
    let mut body = String::from(
        "LUT_3D_SIZE 2\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 1 1 1\n",
    );
    // 8 RGB triples; inject one NaN and one Inf.
    let rows = [
        "0 0 0",
        "nan 0 0",
        "0 1 0",
        "1 1 0",
        "0 0 1",
        "inf 0 1",
        "0 1 1",
        "1 1 1",
    ];
    for r in rows {
        body.push_str(r);
        body.push('\n');
    }
    let parsed = Lut3D::from_cube_str(&body);
    assert!(
        parsed.is_ok(),
        "current parser accepts nan/inf via stof; got err={}",
        parsed.err().map(|e| e.to_string()).unwrap_or_default()
    );
    assert_eq!(parsed.unwrap().grid_size(), 2);
}

#[test]
fn valid_minimal_cube_loads() {
    let lut = Lut3D::from_cube_str(tiny_valid_cube()).expect("valid cube");
    assert_eq!(lut.grid_size(), 2);
}

#[test]
fn malformed_midi_file_is_rejected() {
    let dir = std::env::temp_dir().join("editorhub_edge_midi");
    let _ = fs::create_dir_all(&dir);
    let bad = dir.join("garbage.mid");
    fs::write(&bad, b"NOT_A_MIDI_FILE").expect("write garbage mid");
    let err = midi_import_smf_file(bad.to_str().expect("utf8 path"));
    assert!(err.is_err(), "garbage MIDI must fail, got {err:?}");

    let empty = dir.join("empty.mid");
    fs::write(&empty, b"").expect("write empty");
    assert!(midi_import_smf_file(empty.to_str().unwrap()).is_err());

    let truncated = dir.join("truncated.mid");
    fs::write(&truncated, b"MThd\x00\x00\x00\x06").expect("write truncated");
    assert!(midi_import_smf_file(truncated.to_str().unwrap()).is_err());
}
