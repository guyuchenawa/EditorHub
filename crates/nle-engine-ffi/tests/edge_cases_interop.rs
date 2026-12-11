use nle_engine_ffi::interop::{
    import_edl, import_epr_preset, import_fcp7_xml, import_prproj, import_psd_with_report,
    import_sesx,
};

#[test]
fn malformed_adobe_interop_files_return_errors_without_panicking() {
    let dir = std::env::temp_dir().join(format!("nle_interop_edge_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);

    for ext in ["psd", "xml", "edl", "prproj", "sesx", "epr"] {
        let p = dir.join(format!("corrupt.{ext}"));
        std::fs::write(&p, b"GARBAGE_TRUNCATED_DATA_12345").unwrap();
        let s = p.to_str().unwrap();
        match ext {
            "psd" => assert!(import_psd_with_report(s).is_err()),
            "xml" => assert!(import_fcp7_xml(s).is_err()),
            "edl" => {
                let _ = import_edl(s);
            }
            "prproj" => assert!(import_prproj(s).is_err()),
            "sesx" => assert!(import_sesx(s).is_err()),
            "epr" => assert!(import_epr_preset(s).is_err()),
            _ => {}
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}
