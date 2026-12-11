//! CURSOR_07: truncated and malformed Adobe interop inputs return Err and do not panic.

use std::fs;
use std::path::{Path, PathBuf};

use nle_engine_ffi::interop;

fn scratch(name: &str, bytes: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir().join("editorhub-cursor07");
    fs::create_dir_all(&dir).expect("scratch dir");
    let path = dir.join(name);
    fs::write(&path, bytes).expect("write scratch");
    path
}

fn assert_rejected(label: &str, rejected: bool) {
    assert!(rejected, "{label} should reject malformed input");
}

fn path_str(path: &Path) -> &str {
    path.to_str().expect("utf-8 temp path")
}

#[test]
fn truncated_and_malformed_adobe_files_return_err() {
    let missing = std::env::temp_dir().join("editorhub-cursor07-missing.psd");
    let _ = fs::remove_file(&missing);

    assert_rejected(
        "missing psd",
        interop::import_psd_with_report(path_str(&missing)).is_err(),
    );
    assert_rejected("empty psd path", interop::import_psd_with_report("").is_err());
    assert_rejected(
        "truncated psd",
        interop::import_psd_with_report(path_str(&scratch("trunc.psd", b"8BPS"))).is_err(),
    );
    assert_rejected(
        "garbage psd",
        interop::import_psd_with_report(path_str(&scratch(
            "garbage.psd",
            b"not a photoshop file at all!!",
        )))
        .is_err(),
    );

    assert_rejected("empty xml path", interop::import_fcp7_xml("").is_err());
    assert_rejected(
        "truncated xml",
        interop::import_fcp7_xml(path_str(&scratch("bad.xml", b"<xmeml><sequence>"))).is_err(),
    );
    assert_rejected(
        "binary xml",
        interop::import_fcp7_xml(path_str(&scratch("bin.xml", &[0, 1, 2, 3, 255, 254]))).is_err(),
    );

    assert_rejected("empty prproj path", interop::import_prproj("").is_err());
    assert_rejected(
        "short prproj",
        interop::import_prproj(path_str(&scratch("short.prproj", b"short"))).is_err(),
    );
    assert_rejected(
        "plain prproj",
        interop::import_prproj(path_str(&scratch(
            "plain.prproj",
            b"this is not a premiere project file",
        )))
        .is_err(),
    );

    assert_rejected("empty sesx path", interop::import_sesx("").is_err());
    assert_rejected(
        "malformed sesx",
        interop::import_sesx(path_str(&scratch("bad.sesx", b"<<<not sesx"))).is_err(),
    );

    assert_rejected("empty epr path", interop::import_epr_preset("").is_err());
    assert_rejected(
        "malformed epr",
        interop::import_epr_preset(path_str(&scratch("bad.epr", b"<<<not epr"))).is_err(),
    );
}
