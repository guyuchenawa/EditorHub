//! Safe Rust RAII bindings for the C++20 Adobe Creative Suite Interop Engine
//! (`nle_interop_*` C11 ABI: PSD, FCP7 XML, CMX 3600 EDL, `.prproj`, Audition `.sesx`, BWF `.wav`, `.epr`).

use std::ffi::{c_char, CStr, CString};
use std::ptr::{self, NonNull};

use nle_core::{
    encoder_preset_from_json, EncoderPreset, InteropAudioSession, InteropReport, InteropTimeline,
};

use crate::{check_status, sys, EngineError, RasterDocument};

const REPORT_BUF_CAP: usize = 16 * 1024;
const PAYLOAD_BUF_CAP: usize = 2 * 1024 * 1024;

fn parse_c_str(buf: &[c_char]) -> String {
    unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

fn decode_report(buf: &[c_char], fallback_format: &str, direction: &str) -> InteropReport {
    let raw = parse_c_str(buf);
    InteropReport::from_json(&raw).unwrap_or_else(|_| InteropReport {
        format: fallback_format.to_string(),
        direction: direction.to_string(),
        ok: false,
        summary: raw,
        warnings: Vec::new(),
    })
}

pub fn has_pugixml() -> bool {
    unsafe { sys::nle_interop_has_pugixml() != 0 }
}

pub fn has_miniz() -> bool {
    unsafe { sys::nle_interop_has_miniz() != 0 }
}

pub fn import_psd_with_report(path: &str) -> Result<(RasterDocument, InteropReport), EngineError> {
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    let mut raw: *mut sys::NleRasterDocHandle = ptr::null_mut();
    let mut report_buf = vec![0 as c_char; REPORT_BUF_CAP];
    let st = unsafe {
        sys::nle_interop_psd_import(
            c_path.as_ptr(),
            &mut raw,
            report_buf.as_mut_ptr(),
            report_buf.len(),
        )
    };
    check_status(st)?;
    let raw = NonNull::new(raw).ok_or(EngineError::Internal)?;
    let report = decode_report(&report_buf, "psd", "import");
    Ok((RasterDocument::from_raw(raw), report))
}

pub fn export_psd_with_report(
    doc: &mut RasterDocument,
    path: &str,
) -> Result<InteropReport, EngineError> {
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    let mut report_buf = vec![0 as c_char; REPORT_BUF_CAP];
    let st = unsafe {
        sys::nle_interop_psd_export(
            doc.as_raw_ptr(),
            c_path.as_ptr(),
            report_buf.as_mut_ptr(),
            report_buf.len(),
        )
    };
    check_status(st)?;
    Ok(decode_report(&report_buf, "psd", "export"))
}

pub fn import_fcp7_xml(path: &str) -> Result<(InteropTimeline, InteropReport), EngineError> {
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    let mut tl_buf = vec![0 as c_char; PAYLOAD_BUF_CAP];
    let mut report_buf = vec![0 as c_char; REPORT_BUF_CAP];
    let st = unsafe {
        sys::nle_interop_fcp7_xml_import(
            c_path.as_ptr(),
            tl_buf.as_mut_ptr(),
            tl_buf.len(),
            report_buf.as_mut_ptr(),
            report_buf.len(),
        )
    };
    check_status(st)?;
    let tl = InteropTimeline::from_json(&parse_c_str(&tl_buf)).map_err(|_| EngineError::Parse)?;
    let report = decode_report(&report_buf, "fcp7_xml", "import");
    Ok((tl, report))
}

pub fn export_fcp7_xml(
    timeline: &InteropTimeline,
    path: &str,
) -> Result<InteropReport, EngineError> {
    let json = timeline.to_json().map_err(|_| EngineError::Parse)?;
    let c_json = CString::new(json).map_err(|_| EngineError::InteriorNul)?;
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    let mut report_buf = vec![0 as c_char; REPORT_BUF_CAP];
    let st = unsafe {
        sys::nle_interop_fcp7_xml_export(
            c_json.as_ptr(),
            c_path.as_ptr(),
            report_buf.as_mut_ptr(),
            report_buf.len(),
        )
    };
    check_status(st)?;
    Ok(decode_report(&report_buf, "fcp7_xml", "export"))
}

pub fn import_edl(path: &str) -> Result<(InteropTimeline, InteropReport), EngineError> {
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    let mut tl_buf = vec![0 as c_char; PAYLOAD_BUF_CAP];
    let mut report_buf = vec![0 as c_char; REPORT_BUF_CAP];
    let st = unsafe {
        sys::nle_interop_edl_import(
            c_path.as_ptr(),
            tl_buf.as_mut_ptr(),
            tl_buf.len(),
            report_buf.as_mut_ptr(),
            report_buf.len(),
        )
    };
    check_status(st)?;
    let tl = InteropTimeline::from_json(&parse_c_str(&tl_buf)).map_err(|_| EngineError::Parse)?;
    let report = decode_report(&report_buf, "edl", "import");
    Ok((tl, report))
}

pub fn export_edl(timeline: &InteropTimeline, path: &str) -> Result<InteropReport, EngineError> {
    let json = timeline.to_json().map_err(|_| EngineError::Parse)?;
    let c_json = CString::new(json).map_err(|_| EngineError::InteriorNul)?;
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    let mut report_buf = vec![0 as c_char; REPORT_BUF_CAP];
    let st = unsafe {
        sys::nle_interop_edl_export(
            c_json.as_ptr(),
            c_path.as_ptr(),
            report_buf.as_mut_ptr(),
            report_buf.len(),
        )
    };
    check_status(st)?;
    Ok(decode_report(&report_buf, "edl", "export"))
}

pub fn import_prproj(path: &str) -> Result<(InteropTimeline, InteropReport), EngineError> {
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    let mut tl_buf = vec![0 as c_char; PAYLOAD_BUF_CAP];
    let mut report_buf = vec![0 as c_char; REPORT_BUF_CAP];
    let st = unsafe {
        sys::nle_interop_prproj_import(
            c_path.as_ptr(),
            tl_buf.as_mut_ptr(),
            tl_buf.len(),
            report_buf.as_mut_ptr(),
            report_buf.len(),
        )
    };
    check_status(st)?;
    let tl = InteropTimeline::from_json(&parse_c_str(&tl_buf)).map_err(|_| EngineError::Parse)?;
    let report = decode_report(&report_buf, "prproj", "import");
    Ok((tl, report))
}

pub fn import_sesx(path: &str) -> Result<(InteropAudioSession, InteropReport), EngineError> {
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    let mut sess_buf = vec![0 as c_char; PAYLOAD_BUF_CAP];
    let mut report_buf = vec![0 as c_char; REPORT_BUF_CAP];
    let st = unsafe {
        sys::nle_interop_sesx_import(
            c_path.as_ptr(),
            sess_buf.as_mut_ptr(),
            sess_buf.len(),
            report_buf.as_mut_ptr(),
            report_buf.len(),
        )
    };
    check_status(st)?;
    let sess =
        InteropAudioSession::from_json(&parse_c_str(&sess_buf)).map_err(|_| EngineError::Parse)?;
    let report = decode_report(&report_buf, "sesx", "import");
    Ok((sess, report))
}

pub fn export_sesx(
    session: &InteropAudioSession,
    path: &str,
) -> Result<InteropReport, EngineError> {
    let json = session.to_json().map_err(|_| EngineError::Parse)?;
    let c_json = CString::new(json).map_err(|_| EngineError::InteriorNul)?;
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    let mut report_buf = vec![0 as c_char; REPORT_BUF_CAP];
    let st = unsafe {
        sys::nle_interop_sesx_export(
            c_json.as_ptr(),
            c_path.as_ptr(),
            report_buf.as_mut_ptr(),
            report_buf.len(),
        )
    };
    check_status(st)?;
    Ok(decode_report(&report_buf, "sesx", "export"))
}

pub fn export_bwf_wav(
    path: &str,
    interleaved_stereo: &[f32],
    sample_rate: u32,
    time_reference_samples: u64,
    description: &str,
) -> Result<(), EngineError> {
    if interleaved_stereo.len() < 2 {
        return Err(EngineError::InvalidArg);
    }
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    let c_desc = CString::new(description).map_err(|_| EngineError::InteriorNul)?;
    let frames = interleaved_stereo.len() / 2;
    let st = unsafe {
        sys::nle_interop_bwf_wav_export(
            c_path.as_ptr(),
            interleaved_stereo.as_ptr(),
            frames,
            sample_rate,
            time_reference_samples,
            c_desc.as_ptr(),
        )
    };
    check_status(st)
}

pub fn import_epr_preset(path: &str) -> Result<(EncoderPreset, InteropReport), EngineError> {
    let c_path = CString::new(path).map_err(|_| EngineError::InteriorNul)?;
    let mut preset_buf = vec![0 as c_char; 64 * 1024];
    let mut report_buf = vec![0 as c_char; REPORT_BUF_CAP];
    let st = unsafe {
        sys::nle_interop_epr_import(
            c_path.as_ptr(),
            preset_buf.as_mut_ptr(),
            preset_buf.len(),
            report_buf.as_mut_ptr(),
            report_buf.len(),
        )
    };
    check_status(st)?;
    let preset =
        encoder_preset_from_json(&parse_c_str(&preset_buf)).map_err(|_| EngineError::Parse)?;
    let report = decode_report(&report_buf, "epr", "import");
    Ok((preset, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nle_core::{InteropAudioClip, InteropAudioTrack, InteropClip, InteropTrack, TICKS_PER_SECOND};

    #[test]
    fn ffi_s16_adobe_interop_psd_xml_edl_sesx_bwf_epr_roundtrip() {
        assert!(has_pugixml(), "pugixml should be enabled in native FFI build");
        assert!(has_miniz(), "miniz should be enabled in native FFI build");

        let dir = std::env::temp_dir().join("nle_ffi_s16_interop");
        let _ = std::fs::create_dir_all(&dir);

        // 1. PSD round-trip
        let mut doc = RasterDocument::new(32, 32).expect("raster doc");
        doc.fill_layer_solid(0, 60, 120, 180, 255).expect("fill");
        let psd_path = dir.join("ffi_test.psd").to_string_lossy().into_owned();
        let exp_rep = export_psd_with_report(&mut doc, &psd_path).expect("export psd");
        assert!(exp_rep.ok);
        let (re_doc, imp_rep) = import_psd_with_report(&psd_path).expect("import psd");
        assert!(imp_rep.ok);
        assert_eq!(re_doc.width(), 32);
        assert_eq!(re_doc.layer_count(), 2);

        // 2. FCP7 XML + EDL round-trip
        let tl = InteropTimeline {
            name: "FFI Sequence".into(),
            width: 1920,
            height: 1080,
            fps_num: 30,
            fps_den: 1,
            ntsc: false,
            tracks: vec![InteropTrack {
                name: "V1".into(),
                kind: "video".into(),
                muted: false,
                locked: false,
                clips: vec![InteropClip {
                    name: "Clip 1".into(),
                    media_path: "D:/clips/clip1.mp4".into(),
                    start_ticks: 0,
                    duration_ticks: 2 * TICKS_PER_SECOND,
                    ..Default::default()
                }],
            }],
            markers: Vec::new(),
        };
        let xml_path = dir.join("ffi_test.xml").to_string_lossy().into_owned();
        assert!(export_fcp7_xml(&tl, &xml_path).expect("export xml").ok);
        let (re_tl, xml_rep) = import_fcp7_xml(&xml_path).expect("import xml");
        assert!(xml_rep.ok);
        assert_eq!(re_tl.tracks[0].clips[0].duration_ticks, 2 * TICKS_PER_SECOND);

        let edl_path = dir.join("ffi_test.edl").to_string_lossy().into_owned();
        assert!(export_edl(&tl, &edl_path).expect("export edl").ok);
        let (re_edl, edl_rep) = import_edl(&edl_path).expect("import edl");
        assert!(edl_rep.ok);
        assert_eq!(re_edl.tracks[0].clips[0].media_path, "D:/clips/clip1.mp4");

        // 3. Audition .sesx + BWF .wav
        let sess = InteropAudioSession {
            name: "FFI Mix".into(),
            sample_rate: 48_000,
            bit_depth: 32,
            tracks: vec![InteropAudioTrack {
                name: "Vox".into(),
                muted: false,
                solo: false,
                gain_db: -1.0,
                pan: 0.0,
                clips: vec![InteropAudioClip {
                    name: "Take 1".into(),
                    file_path: "D:/audio/take1.wav".into(),
                    start_sample: 48_000,
                    length_samples: 96_000,
                    source_in_sample: 0,
                    gain_db: -1.0,
                    fade_in_samples: 1200,
                    fade_out_samples: 1200,
                }],
            }],
            markers: Vec::new(),
        };
        let sesx_path = dir.join("ffi_test.sesx").to_string_lossy().into_owned();
        assert!(export_sesx(&sess, &sesx_path).expect("export sesx").ok);
        let (re_sess, sesx_rep) = import_sesx(&sesx_path).expect("import sesx");
        assert!(sesx_rep.ok);
        assert_eq!(re_sess.tracks[0].clips[0].start_sample, 48_000);

        let bwf_path = dir.join("ffi_bwf.wav").to_string_lossy().into_owned();
        export_bwf_wav(&bwf_path, &vec![0.1_f32; 2048], 48_000, 48_000, "FFI BWF").expect("bwf");
        assert!(std::fs::metadata(&bwf_path).expect("bwf meta").len() > 650);

        // 4. Media Encoder .epr import
        let epr_path = dir.join("ffi_test.epr");
        std::fs::write(
            &epr_path,
            "<PremiereData><ExportPreset><PresetName>FFI 1080p</PresetName><Width>1920</Width><Height>1080</Height><FrameRate>30</FrameRate><TargetBitrate>15</TargetBitrate></ExportPreset></PremiereData>",
        )
        .expect("write epr");
        let (preset, epr_rep) =
            import_epr_preset(&epr_path.to_string_lossy()).expect("import epr");
        assert!(epr_rep.ok);
        assert_eq!(preset.width, 1920);
        assert_eq!(preset.video_bitrate_kbps, 15_000);
    }
}
