//! Standalone schema and malformed-input checks for `presets/encoder/*.json`.
//! S12 will deserialize these documents as `nle-core::EncoderPreset`; this test
//! does not depend on that type existing yet.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;

const FIELDS: &[&str] = &[
    "id",
    "name",
    "category",
    "description",
    "container",
    "video_codec",
    "audio_codec",
    "width",
    "height",
    "fps_num",
    "fps_den",
    "scale_mode",
    "rate_control",
    "video_bitrate_kbps",
    "crf",
    "audio_sample_rate",
    "audio_channels",
    "audio_bitrate_kbps",
    "burn_timecode",
    "watermark_text",
    "lut_cube_path",
];

const CATEGORIES: &[&str] = &["Video", "Audio", "Proxy", "Custom"];
const CONTAINERS: &[&str] = &[
    "mp4", "mov", "mkv", "webm", "gif", "png_seq", "wav", "m4a", "flac",
];
const VIDEO_CODECS: &[&str] = &[
    "h264",
    "hevc",
    "prores_422_proxy",
    "dnxhd",
    "vp9",
    "av1",
    "gif",
    "png_sequence",
    "none",
];
const AUDIO_CODECS: &[&str] = &["aac", "flac", "pcm_s24le", "opus", "mp2", "mp3", "none"];
const SCALE_MODES: &[&str] = &["fit_letterbox", "fill_crop", "stretch"];
const RATE_CONTROLS: &[&str] = &["vbr", "cbr", "crf"];
const SAMPLE_RATES: &[u64] = &[8000, 16000, 22050, 44100, 48000, 88200, 96000];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn presets_dir() -> PathBuf {
    repo_root().join("presets/encoder")
}

#[derive(Debug)]
struct Preset {
    id: String,
    category: String,
    width: u64,
    height: u64,
    audio_sample_rate: u64,
}

fn validate_preset(value: &Value) -> Result<Preset, String> {
    let obj = value.as_object().ok_or("preset must be a JSON object")?;
    for key in obj.keys() {
        if !FIELDS.contains(&key.as_str()) {
            return Err(format!("unknown field '{key}'"));
        }
    }
    for key in FIELDS {
        if !obj.contains_key(*key) {
            return Err(format!("missing field '{key}'"));
        }
    }

    let id = require_str(obj, "id")?;
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        return Err(format!("invalid id '{id}'"));
    }
    let name = require_str(obj, "name")?;
    if name.trim().is_empty() {
        return Err("name must be non-empty".into());
    }
    let description = require_str(obj, "description")?;
    let category = require_enum(obj, "category", CATEGORIES)?;
    let container = require_enum(obj, "container", CONTAINERS)?;
    let video_codec = require_enum(obj, "video_codec", VIDEO_CODECS)?;
    let audio_codec = require_enum(obj, "audio_codec", AUDIO_CODECS)?;
    let scale_mode = require_enum(obj, "scale_mode", SCALE_MODES)?;
    let rate_control = require_enum(obj, "rate_control", RATE_CONTROLS)?;
    let _ = (scale_mode, container);

    let width = require_u32(obj, "width")?;
    let height = require_u32(obj, "height")?;
    let fps_num = require_u32(obj, "fps_num")?;
    let fps_den = require_u32(obj, "fps_den")?;
    let video_bitrate = require_u32(obj, "video_bitrate_kbps")?;
    let crf = require_u32(obj, "crf")?;
    let sample_rate = require_u32(obj, "audio_sample_rate")?;
    let channels = require_u32(obj, "audio_channels")?;
    let audio_bitrate = require_u32(obj, "audio_bitrate_kbps")?;
    let _burn = obj
        .get("burn_timecode")
        .and_then(|v| v.as_bool())
        .ok_or("burn_timecode must be a bool")?;
    let watermark = require_str(obj, "watermark_text")?;
    let lut = require_str(obj, "lut_cube_path")?;

    for text in [id, name, description, watermark, lut] {
        reject_secret(text)?;
    }

    let has_video = video_codec != "none";
    if has_video {
        if width == 0 || height == 0 {
            return Err(format!("{id}: video preset needs non-zero dimensions"));
        }
        if fps_num == 0 || fps_den == 0 {
            return Err(format!("{id}: video preset needs a positive frame rate"));
        }
    }
    if category == "Audio" {
        if video_codec != "none" {
            return Err(format!("{id}: audio preset must set video_codec to none"));
        }
        if !SAMPLE_RATES.contains(&sample_rate) {
            return Err(format!("{id}: invalid audio sample rate {sample_rate}"));
        }
        if channels == 0 || channels > 8 {
            return Err(format!("{id}: invalid audio channel count {channels}"));
        }
    }
    if audio_codec != "none" && category != "Audio" && !SAMPLE_RATES.contains(&sample_rate) {
        return Err(format!("{id}: invalid audio sample rate {sample_rate}"));
    }
    if rate_control == "crf" && !(1..=51).contains(&crf) {
        return Err(format!("{id}: crf {crf} is outside 1..=51"));
    }
    if matches!(video_codec, "h264" | "hevc" | "vp9" | "av1" | "prores_422_proxy" | "dnxhd")
        && video_bitrate == 0
        && rate_control != "crf"
    {
        return Err(format!("{id}: video bitrate must be non-zero"));
    }
    let _ = audio_bitrate;

    Ok(Preset {
        id: id.to_string(),
        category: category.to_string(),
        width,
        height,
        audio_sample_rate: sample_rate,
    })
}

fn require_str<'a>(obj: &'a serde_json::Map<String, Value>, key: &str) -> Result<&'a str, String> {
    obj.get(key)
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("{key} must be a string"))
}

fn require_enum<'a>(
    obj: &'a serde_json::Map<String, Value>,
    key: &str,
    allowed: &[&str],
) -> Result<&'a str, String> {
    let value = require_str(obj, key)?;
    if !allowed.contains(&value) {
        return Err(format!("{key} value '{value}' is not allowed"));
    }
    Ok(value)
}

fn require_u32(obj: &serde_json::Map<String, Value>, key: &str) -> Result<u64, String> {
    let value = obj
        .get(key)
        .and_then(|v| v.as_u64())
        .ok_or_else(|| format!("{key} must be a non-negative integer"))?;
    if value > u64::from(u32::MAX) {
        return Err(format!("{key} exceeds u32"));
    }
    Ok(value)
}

fn reject_secret(text: &str) -> Result<(), String> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("api_key") || lower.contains("sk-") || lower.contains("bearer ") {
        return Err("preset contains an API key string".into());
    }
    Ok(())
}

fn parse_preset(json: &str) -> Result<Preset, String> {
    let value: Value = serde_json::from_str(json).map_err(|e| format!("malformed json: {e}"))?;
    validate_preset(&value)
}

#[test]
fn every_builtin_encoder_preset_matches_the_schema() {
    let dir = presets_dir();
    let mut paths: Vec<_> = fs::read_dir(&dir)
        .expect("presets/encoder")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    paths.sort();

    let mut total_bytes = 0u64;
    let mut ids = BTreeSet::new();
    let mut presets = Vec::new();
    for path in &paths {
        let raw = fs::read_to_string(path).expect("read preset");
        total_bytes += raw.len() as u64;
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let preset = parse_preset(&raw).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(preset.id, name, "id must match the file name");
        assert!(ids.insert(preset.id.clone()), "duplicate id {}", preset.id);
        presets.push(preset);
    }

    let expected = [
        "h264_1080p_hq",
        "h264_4k_web",
        "vertical_9x16_short",
        "prores_422_proxy",
        "webm_vp9_web",
        "animated_gif",
        "png_image_sequence",
        "wav_48k_24bit_master",
        "aac_256k",
        "flac_lossless",
        "h264_720p_draft",
        "hevc_1080p_web",
        "hevc_4k_master",
        "dnxhd_1080p_proxy",
        "square_1x1_social",
        "opus_128k_podcast",
        "mp2_broadcast_audio",
        "h264_1080p_60fps",
    ];
    assert_eq!(
        ids,
        expected.into_iter().map(str::to_string).collect::<BTreeSet<_>>()
    );
    assert!(total_bytes < 100 * 1024, "preset directory is {total_bytes} bytes");

    let by_id = |id: &str| presets.iter().find(|p| p.id == id).expect(id);
    assert_eq!(by_id("h264_1080p_hq").width, 1920);
    assert_eq!(by_id("h264_1080p_hq").height, 1080);
    assert_eq!(by_id("h264_4k_web").width, 3840);
    assert_eq!(by_id("h264_4k_web").height, 2160);
    assert_eq!(by_id("vertical_9x16_short").width, 1080);
    assert_eq!(by_id("vertical_9x16_short").height, 1920);
    assert_eq!(by_id("animated_gif").width, 640);
    assert_eq!(by_id("animated_gif").height, 360);
    assert_eq!(by_id("prores_422_proxy").category, "Proxy");
    assert_eq!(by_id("h264_720p_draft").width, 1280);
    assert_eq!(by_id("h264_720p_draft").height, 720);
    assert_eq!(by_id("square_1x1_social").width, 1080);
    assert_eq!(by_id("square_1x1_social").height, 1080);
    assert_eq!(by_id("dnxhd_1080p_proxy").category, "Proxy");
    for id in ["wav_48k_24bit_master", "aac_256k", "flac_lossless", "opus_128k_podcast", "mp2_broadcast_audio"] {
        let preset = by_id(id);
        assert_eq!(preset.category, "Audio");
        assert_eq!(preset.audio_sample_rate, 48000);
    }
}

#[test]
fn malformed_presets_are_rejected() {
    let Ok(base) = fs::read_to_string(presets_dir().join("h264_1080p_hq.json")) else {
        panic!("builtin preset missing");
    };
    let mut good: Value = serde_json::from_str(&base).unwrap();

    assert!(parse_preset("{").is_err());
    assert!(parse_preset(r#"{"id":"x"}"#).is_err());

    good["category"] = Value::String("video".into());
    assert!(validate_preset(&good).unwrap_err().contains("category"));

    good["category"] = Value::String("Video".into());
    good["container"] = Value::String("avi".into());
    assert!(validate_preset(&good).unwrap_err().contains("container"));

    good["container"] = Value::String("mp4".into());
    good["video_codec"] = Value::String("h265".into());
    assert!(validate_preset(&good).unwrap_err().contains("video_codec"));

    good["video_codec"] = Value::String("h264".into());
    good["width"] = Value::from(0);
    assert!(validate_preset(&good).unwrap_err().contains("non-zero"));

    good["width"] = Value::from(1920);
    good["fps_den"] = Value::from(0);
    assert!(validate_preset(&good).unwrap_err().contains("frame rate"));

    good["fps_den"] = Value::from(1);
    good["rate_control"] = Value::String("abr".into());
    assert!(validate_preset(&good).unwrap_err().contains("rate_control"));

    good["rate_control"] = Value::String("crf".into());
    good["crf"] = Value::from(80);
    assert!(validate_preset(&good).unwrap_err().contains("crf"));

    good["rate_control"] = Value::String("vbr".into());
    good["crf"] = Value::from(20);
    good["video_bitrate_kbps"] = Value::from(-1);
    assert!(validate_preset(&good).unwrap_err().contains("video_bitrate_kbps"));

    good["video_bitrate_kbps"] = Value::from(12000);
    good["description"] = Value::String("sk-live-should-never-ship".into());
    assert!(validate_preset(&good).unwrap_err().contains("API key"));

    good["description"] = Value::String("clean".into());
    good["api_key"] = Value::String("sk-live-should-never-ship".into());
    assert!(validate_preset(&good).unwrap_err().contains("unknown field"));

    let mut audio: Value = serde_json::from_str(
        &fs::read_to_string(presets_dir().join("aac_256k.json")).unwrap(),
    )
    .unwrap();
    audio["audio_sample_rate"] = Value::from(12345);
    assert!(validate_preset(&audio).unwrap_err().contains("sample rate"));
    audio["audio_sample_rate"] = Value::from(48000);
    audio["audio_channels"] = Value::from(0);
    assert!(validate_preset(&audio).unwrap_err().contains("channel"));
}
