//! CURSOR_04: every packaged LUT stays under 1 MiB, preserves alpha, and the new looks differ.

use std::fs;
use std::path::PathBuf;

use nle_engine_ffi::Lut3D;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

const NEW_LUTS: &[&str] = &[
    "editorhub_cinematic_teal.cube",
    "editorhub_kodak_2383.cube",
    "editorhub_fuji_velvia.cube",
    "editorhub_bleach_bypass.cube",
    "editorhub_golden_hour.cube",
    "editorhub_nordic_cold.cube",
    "editorhub_cyber_dusk.cube",
    "editorhub_vintage_sepia.cube",
    "editorhub_mono_tri_x.cube",
    "editorhub_pastel_matte.cube",
];

fn sample_frame() -> Vec<u8> {
    let mut rgba = vec![0u8; 8 * 8 * 4];
    for y in 0..8 {
        for x in 0..8 {
            let i = (y * 8 + x) * 4;
            rgba[i] = (x * 36) as u8;
            rgba[i + 1] = (y * 36) as u8;
            rgba[i + 2] = ((x + y) * 18) as u8;
            rgba[i + 3] = 255;
        }
    }
    rgba
}

#[test]
fn all_luts_parse_and_new_looks_are_distinct() {
    let dir = repo_root().join("assets/luts");
    let mut cubes: Vec<_> = fs::read_dir(&dir)
        .expect("luts")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("cube"))
        .collect();
    cubes.sort();
    assert!(cubes.len() >= 13, "found {}", cubes.len());

    let mut total = 0u64;
    let mut graded = Vec::new();
    for path in &cubes {
        let text = fs::read_to_string(path).expect("read lut");
        total += text.len() as u64;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("lut");
        let lut = Lut3D::from_cube_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(lut.grid_size() >= 2, "{name}");
        let mut frame = sample_frame();
        lut.apply_rgba8_inplace(&mut frame, 8, 8, 1.0).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(frame.chunks_exact(4).all(|px| px[3] == 255), "{name} alpha");
        assert!(frame.chunks_exact(4).any(|px| px[0] > 0 || px[1] > 0 || px[2] > 0), "{name} crushed");
        if NEW_LUTS.contains(&name) {
            graded.push((name.to_string(), frame));
        }
    }
    assert!(total < 1_048_576, "LUT pack is {total} bytes");
    assert_eq!(graded.len(), NEW_LUTS.len());
    for i in 0..graded.len() {
        for j in (i + 1)..graded.len() {
            assert_ne!(
                graded[i].1, graded[j].1,
                "{} matches {}",
                graded[i].0, graded[j].0
            );
        }
    }
}
