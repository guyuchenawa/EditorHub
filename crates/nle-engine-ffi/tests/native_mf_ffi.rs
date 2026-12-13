use nle_engine_ffi::NativeMediaDecoder;

#[test]
fn native_media_decoder_availability_and_error_handling() {
    #[cfg(target_os = "windows")]
    assert!(NativeMediaDecoder::is_available());

    let err = NativeMediaDecoder::open("Z:/definitely_missing_phase2_video.mp4");
    assert!(err.is_err());
}
