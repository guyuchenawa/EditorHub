//! Standalone C ABI boundary tests: null handles, rejected ranges, and curated LUT load.

use std::ffi::{c_char, CString};
use std::ptr;

use nle_engine_ffi::sys::{self, NleStatus};
use nle_engine_ffi::{AudioEngine, DspParams, EngineConfig, NleEngine};

fn repo_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn null_and_out_of_range_abi_calls_return_invalid_arg() {
    unsafe {
        sys::nle_engine_version(ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
        sys::nle_engine_destroy(ptr::null_mut());
        sys::nle_audio_destroy(ptr::null_mut());
        sys::nle_lut_destroy(ptr::null_mut());
        sys::nle_midi_destroy(ptr::null_mut());
        sys::nle_raster_destroy(ptr::null_mut());
        sys::nle_vst3_unload_plugin(ptr::null_mut());
        sys::nle_frame_buffer_release(ptr::null_mut());
        sys::nle_audio_device_stop(ptr::null_mut());
        sys::nle_media_cache_clear(ptr::null_mut());

        assert_eq!(
            sys::nle_engine_create(ptr::null(), ptr::null_mut()),
            NleStatus::ErrInvalidArg
        );
        assert!(sys::nle_frame_buffer_data(ptr::null()).is_null());
        assert_eq!(
            sys::nle_frame_buffer_info(ptr::null(), ptr::null_mut()),
            NleStatus::ErrInvalidArg
        );
        assert_eq!(sys::nle_media_cache_hits(ptr::null()), 0);
        assert_eq!(sys::nle_audio_clock_samples(ptr::null()), 0);
        assert_eq!(sys::nle_audio_device_is_running(ptr::null()), 0);
        assert_eq!(sys::nle_lut_grid_size(ptr::null()), 0);
        assert!(sys::nle_audio_get_midi_engine(ptr::null_mut()).is_null());

        let mut info = sys::NleMediaInfo::default();
        assert_eq!(
            sys::nle_media_probe(ptr::null_mut(), ptr::null(), &mut info),
            NleStatus::ErrInvalidArg
        );
        assert_eq!(
            sys::nle_media_decode_frame_rgba8(ptr::null_mut(), ptr::null(), 0, ptr::null_mut()),
            NleStatus::ErrInvalidArg
        );

        let mut audio = ptr::null_mut();
        assert_eq!(
            sys::nle_audio_create(0, 2, 128, &mut audio),
            NleStatus::ErrInvalidArg
        );
        assert!(audio.is_null());
        assert_eq!(
            sys::nle_audio_create(48_000, 0, 128, &mut audio),
            NleStatus::ErrInvalidArg
        );
        assert_eq!(
            sys::nle_audio_create(48_000, 9, 128, &mut audio),
            NleStatus::ErrInvalidArg
        );
        assert_eq!(
            sys::nle_audio_create(48_000, 2, 128, ptr::null_mut()),
            NleStatus::ErrInvalidArg
        );
        assert_eq!(
            sys::nle_audio_render_mix(ptr::null_mut(), ptr::null_mut(), 32),
            NleStatus::ErrInvalidArg
        );
        assert_eq!(
            sys::nle_audio_push_pcm(ptr::null_mut(), ptr::null(), 1, ptr::null_mut()),
            NleStatus::ErrInvalidArg
        );
        assert_eq!(
            sys::nle_audio_set_dsp(ptr::null_mut(), ptr::null()),
            NleStatus::ErrInvalidArg
        );
        assert_eq!(
            sys::nle_audio_mix_tracks(ptr::null(), 0, ptr::null_mut(), 8),
            NleStatus::ErrInvalidArg
        );
        assert_eq!(
            sys::nle_audio_compute_peaks(
                ptr::null(),
                4,
                2,
                1,
                ptr::null_mut(),
                1,
                ptr::null_mut()
            ),
            NleStatus::ErrInvalidArg
        );

        assert_eq!(
            sys::nle_lut_load_cube_memory(ptr::null(), 0, ptr::null_mut()),
            NleStatus::ErrInvalidArg
        );
        assert_eq!(
            sys::nle_lut_apply_rgba8_inplace(ptr::null(), ptr::null_mut(), 1, 1, 1.0),
            NleStatus::ErrInvalidArg
        );

        let y = [16u8; 8];
        let uv = [128u8; 8];
        let mut rgba = [0u8; 64];
        assert_eq!(
            sys::nle_proc_nv12_to_rgba8(
                y.as_ptr(),
                1,
                uv.as_ptr(),
                2,
                4,
                2,
                rgba.as_mut_ptr(),
                16
            ),
            NleStatus::ErrInvalidArg,
            "y stride shorter than width is rejected"
        );
        assert_eq!(
            sys::nle_proc_nv12_to_rgba8(
                ptr::null(),
                4,
                uv.as_ptr(),
                4,
                2,
                2,
                rgba.as_mut_ptr(),
                8
            ),
            NleStatus::ErrInvalidArg
        );

        let mut raster = ptr::null_mut();
        assert_eq!(
            sys::nle_raster_create(8, 64, &mut raster),
            NleStatus::ErrInvalidArg
        );
        assert!(raster.is_null());
        assert_eq!(
            sys::nle_raster_create(64, 64, ptr::null_mut()),
            NleStatus::ErrInvalidArg
        );

        let cue_count = 7usize;
        assert_eq!(
            sys::nle_subtitle_transcribe_pcm(
                ptr::null(),
                0,
                0,
                0,
                ptr::null(),
                ptr::null_mut(),
                0,
                ptr::null_mut()
            ),
            NleStatus::ErrInvalidArg
        );
        assert_eq!(cue_count, 7);
    }
}

#[test]
fn peak_bins_are_clamped_to_caller_capacity() {
    let pcm = [0.25f32, -0.5, 0.75, -0.25, 0.1, 0.1, -0.8, 0.2];
    let mut bins = [sys::NlePeakBin::default(); 1];
    let mut count = 99usize;
    let status = unsafe {
        sys::nle_audio_compute_peaks(pcm.as_ptr(), 4, 2, 1, bins.as_mut_ptr(), 1, &mut count)
    };
    assert_eq!(status, NleStatus::Ok);
    assert_eq!(count, 1, "writer must not exceed max_bins");
    assert!(bins[0].max_sample >= 0.25);
}

#[test]
fn proxy_uri_buffer_below_two_bytes_is_rejected() {
    let mut handle = ptr::null_mut();
    let cfg = sys::NleEngineConfig {
        frame_cache_max_bytes: 1024 * 1024,
        decode_threads: 1,
        prefer_hw_decode: 0,
    };
    let status = unsafe { sys::nle_engine_create(&cfg, &mut handle) };
    assert_eq!(status, NleStatus::Ok);
    assert!(!handle.is_null());

    let path = CString::new("synthetic://bars?w=16&h=16&fps=30&dur=1").unwrap();
    let proxy = sys::NleProxyConfig {
        target_width: 8,
        target_height: 8,
        bitrate_kbps: 200,
    };
    let mut tiny = [0 as c_char; 1];
    let rejected = unsafe {
        sys::nle_media_generate_proxy(
            handle,
            path.as_ptr(),
            ptr::null(),
            &proxy,
            tiny.as_mut_ptr(),
            1,
        )
    };
    assert_eq!(rejected, NleStatus::ErrInvalidArg);
    unsafe { sys::nle_engine_destroy(handle) };
}

#[test]
fn curated_luts_parse_and_grade_mid_gray() {
    let root = repo_root().join("assets/luts");
    let cases = [
        ("editorhub_neutral.cube", 0i16),
        ("editorhub_tungsten.cube", 1),
        ("editorhub_moonlight.cube", -1),
    ];
    for (name, warmth) in cases {
        let text = std::fs::read_to_string(root.join(name)).expect(name);
        let mut lut = ptr::null_mut();
        let status = unsafe {
            sys::nle_lut_load_cube_memory(text.as_ptr() as *const c_char, text.len(), &mut lut)
        };
        assert_eq!(status, NleStatus::Ok, "{name} parse");
        assert_eq!(unsafe { sys::nle_lut_grid_size(lut) }, 17);
        assert_eq!(
            unsafe { sys::nle_lut_apply_rgba8_inplace(lut, ptr::null_mut(), 1, 1, 1.0) },
            NleStatus::ErrInvalidArg
        );

        let mut px = [128u8, 128, 128, 255];
        let applied = unsafe {
            sys::nle_lut_apply_rgba8_inplace(lut, px.as_mut_ptr(), 1, 1, 1.0)
        };
        assert_eq!(applied, NleStatus::Ok);
        assert_eq!(px[3], 255);
        match warmth {
            0 => {
                assert!((px[0] as i16 - 128).abs() <= 12, "{name} R {}", px[0]);
                assert!((px[0] as i16 - px[2] as i16).abs() <= 4);
            }
            1 => assert!(px[0] > px[2], "{name} should warm R={} B={}", px[0], px[2]),
            _ => assert!(px[2] > px[0], "{name} should cool B={} R={}", px[2], px[0]),
        }
        unsafe { sys::nle_lut_destroy(lut) };
    }
}

#[test]
fn audio_render_mix_underrun_is_silence_and_advances_clock() {
    let audio = AudioEngine::new(48_000, 2, 256).expect("audio");
    audio
        .set_dsp(DspParams {
            gain_db: 0.0,
            limiter_ceiling: 0.98,
            muted: 0,
        })
        .expect("dsp");
    let mut out = vec![1.0f32; 32 * 2];
    audio.render_mix(&mut out).expect("render underrun");
    assert!(out.iter().all(|s| *s == 0.0));
    assert_eq!(audio.clock_samples(), 32);

    let engine = NleEngine::new(EngineConfig {
        frame_cache_max_bytes: 4 * 1024 * 1024,
        decode_threads: 1,
        prefer_hw_decode: false,
    })
    .expect("engine");
    let info = engine
        .probe("synthetic://bars?w=32&h=18&fps=30&dur=1")
        .expect("probe");
    assert_eq!(info.width, 32);
    assert_eq!(info.height, 18);
}
