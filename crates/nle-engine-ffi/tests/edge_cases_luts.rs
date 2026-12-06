//! Pack validation for assets/luts/*.cube (CURSOR_04 / Task 4).

use std::fs;
use std::path::PathBuf;

use nle_engine_ffi::Lut3D;

fn luts_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/luts")
}

#[test]
fn shipped_luts_are_size_9_under_1mib_and_load() {
    let dir = luts_dir();
    assert!(dir.is_dir(), "missing {}", dir.display());

    let mut total_bytes: u64 = 0;
    let mut count = 0usize;
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .expect("read luts dir")
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.path()
                .extension()
                .and_then(|x| x.to_str())
                .map(|x| x.eq_ignore_ascii_case("cube"))
                .unwrap_or(false)
        })
        .collect();
    entries.sort_by_key(|e| e.file_name());

    assert!(
        entries.len() >= 10,
        "expected >=10 cinematic LUTs, got {}",
        entries.len()
    );

    for entry in entries {
        let path = entry.path();
        let meta = entry.metadata().expect("meta");
        total_bytes += meta.len();
        count += 1;

        let text = fs::read_to_string(&path).expect("read cube");
        assert!(
            text.lines().any(|l| l.trim_start().starts_with("LUT_3D_SIZE 9")),
            "{} must declare LUT_3D_SIZE 9",
            path.display()
        );

        // R-fastest order: for size 9, first non-header triple after DOMAIN_* is index 0.
        let lut = Lut3D::from_cube_str(&text)
            .unwrap_or_else(|e| panic!("load {}: {e}", path.display()));
        assert_eq!(lut.grid_size(), 9, "{}", path.display());
    }

    assert!(count >= 10);
    assert!(
        total_bytes < 1024 * 1024,
        "assets/luts must stay under 1 MiB, got {total_bytes} bytes"
    );
}
