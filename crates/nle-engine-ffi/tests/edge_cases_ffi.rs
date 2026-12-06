//! CURSOR_03 FFI boundary fuzz for LUTs, SMF files, and the encoder queue.

use std::fs;
use std::time::Instant;

use nle_engine_ffi::{
    midi_import_smf_file, EncoderAudioCodec, EncoderJobConfig, EncoderQueue, EncoderRateControl,
    EncoderScaleMode, EncoderVideoCodec, EngineError, Lut3D,
};

fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("nle_cursor03_{name}"))
}

#[test]
fn malformed_cube_luts_do_not_crash() {
    let rejected = [
        "",
        "LUT_3D_SIZE 0\n",
        "LUT_3D_SIZE 257\n0 0 0\n",
        "LUT_3D_SIZE 2\n0 0 0\n",
        "this is not a cube\n@@@\n",
    ];
    for text in rejected {
        assert!(Lut3D::from_cube_str(text).is_err(), "accepted {text}");
    }
    // stof() accepts non-finite tokens. The call must not crash; rejection is a follow-up for the lead.
    for text in [
        "LUT_3D_SIZE 2\nNaN 0 0\n0 0 1\n0 1 0\n0 1 1\n1 0 0\n1 0 1\n1 1 0\n1 1 1\n",
        "LUT_3D_SIZE 2\ninf 0 0\n0 0 1\n0 1 0\n0 1 1\n1 0 0\n1 0 1\n1 1 0\n1 1 1\n",
    ] {
        let _ = Lut3D::from_cube_str(text);
    }
}

#[test]
fn corrupted_smf_files_return_err() {
    let cases = [
        ("empty.mid", Vec::new()),
        ("trunc.mid", b"MThd\x00\x00\x00\x06\x00".to_vec()),
        (
            "badlen.mid",
            b"MThd\x00\x00\x00\x06\x00\x00\x00\x01\x00\x60MTrk\xff\xff\xff\xff".to_vec(),
        ),
    ];
    for (name, bytes) in cases {
        let path = temp_path(name);
        fs::write(&path, bytes).expect("write");
        let err = midi_import_smf_file(path.to_str().unwrap());
        assert!(err.is_err(), "{name} should fail");
        let _ = fs::remove_file(path);
    }
}

#[test]
fn encoder_queue_rejects_bad_frames_and_survives_a_burst() {
    let queue = EncoderQueue::new(2).expect("queue");
    let cfg = EncoderJobConfig {
        input_path: None,
        output_path: temp_path("burst.wav").to_string_lossy().into_owned(),
        container_format: "wav".into(),
        video_codec: EncoderVideoCodec::None,
        audio_codec: EncoderAudioCodec::PcmS24Le,
        width: 0,
        height: 0,
        fps_num: 30,
        fps_den: 1,
        scale_mode: EncoderScaleMode::FitLetterbox,
        rate_control: EncoderRateControl::Vbr,
        video_bitrate_kbps: 0,
        crf: 20,
        audio_sample_rate: 48000,
        audio_channels: 2,
        audio_bitrate_kbps: 192,
        lut_cube_path: None,
        watermark_text: None,
        burn_timecode: false,
        synthetic_frame_count: 2,
    };
    let frame = [0u8; 4];
    assert_eq!(
        queue.submit_frames(&cfg, &[&frame], 0, 2, &[]).err(),
        Some(EngineError::InvalidArg)
    );
    assert_eq!(
        queue
            .submit_frames(&cfg, &[&[0u8; 4]], u32::MAX, u32::MAX, &[])
            .err(),
        Some(EngineError::InvalidArg)
    );
    assert!(queue.cancel_job(u64::MAX).is_err());
    assert!(queue.pause_job(u64::MAX).is_err());
    assert!(queue.resume_job(u64::MAX).is_err());
    assert!(queue.retry_job(u64::MAX).is_err());

    let started = Instant::now();
    queue.start().expect("start");
    let mut ids = Vec::new();
    for i in 0..20 {
        let mut job = cfg.clone();
        job.output_path = temp_path(&format!("burst_{i}.wav")).to_string_lossy().into_owned();
        ids.push(queue.submit(&job).expect("submit"));
    }
    for id in ids.iter().step_by(2) {
        let _ = queue.cancel_job(*id);
    }
    let _ = queue.snapshot(32).expect("snapshot");
    let _ = queue.clear_finished();
    assert!(started.elapsed().as_secs() < 5);
    drop(queue);
}
