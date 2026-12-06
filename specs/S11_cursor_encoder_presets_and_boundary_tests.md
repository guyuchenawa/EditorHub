# Spec S11: Declarative Media Encoder Preset Library & Boundary Validation Tests

## 1. Goal & Context
Deliver the built-in declarative JSON preset library under `presets/encoder/` and standalone preset/boundary validation tests in parallel with `antigravity-lead`'s C++20 Encoder engine (`S10`) and UI/FFI (`S12`).

## 2. Owner & Scope
- **Owner**: `cursor-partner` (`d:\editorhub-cursor`, branch `feat/cursor-collab`, registered on `gilbarbara/agent-hub-mcp`)
- **Exclusive Write Whitelist** (ZERO overlap with `S10` / `S12`):
  - `presets/encoder/*.json` (all 10 built-in presets)
  - `crates/nle-core/tests/encoder_presets_schema.rs` (standalone JSON validation & malformed-preset boundary tests; do NOT edit `crates/*/src/` or `cpp/nle-engine/src/`)

## 3. Declarative Preset JSON Schema (`presets/encoder/*.json`)
Every preset JSON file MUST conform strictly to this schema (consumed directly by `nle-core::EncoderPreset` in `S12`):
```json
{
  "id": "h264_1080p_hq",
  "name": "H.264 1080p High Quality",
  "category": "Video",
  "description": "Hardware-accelerated 1080p MP4 for web and desktop playback",
  "container": "mp4",
  "video_codec": "h264",
  "audio_codec": "aac",
  "width": 1920,
  "height": 1080,
  "fps_num": 30,
  "fps_den": 1,
  "scale_mode": "fit_letterbox",
  "rate_control": "vbr",
  "video_bitrate_kbps": 12000,
  "crf": 20,
  "audio_sample_rate": 48000,
  "audio_channels": 2,
  "audio_bitrate_kbps": 192,
  "burn_timecode": false,
  "watermark_text": "",
  "lut_cube_path": ""
}
```
Allowed values:
- `category`: `"Video"` | `"Audio"` | `"Proxy"` | `"Custom"`
- `container`: `"mp4"` | `"mov"` | `"mkv"` | `"webm"` | `"gif"` | `"png_seq"` | `"wav"` | `"m4a"` | `"flac"`
- `video_codec`: `"h264"` | `"hevc"` | `"prores_422_proxy"` | `"dnxhd"` | `"vp9"` | `"av1"` | `"gif"` | `"png_sequence"` | `"none"`
- `audio_codec`: `"aac"` | `"flac"` | `"pcm_s24le"` | `"opus"` | `"mp2"` | `"mp3"` | `"none"`
- `scale_mode`: `"fit_letterbox"` | `"fill_crop"` | `"stretch"`
- `rate_control`: `"vbr"` | `"cbr"` | `"crf"`

## 4. Required 10 Built-in Presets (`presets/encoder/`)
1. `h264_1080p_hq.json` (`Video`, `mp4`, `h264`, `aac`, `1920x1080`, `30fps`, `12000 kbps`)
2. `h264_4k_web.json` (`Video`, `mp4`, `h264`, `aac`, `3840x2160`, `30fps`, `32000 kbps`)
3. `vertical_9x16_short.json` (`Video`, `mp4`, `h264`, `aac`, `1080x1920`, `30fps`, `fill_crop`, `10000 kbps`)
4. `prores_422_proxy.json` (`Proxy`, `mov`, `prores_422_proxy`, `pcm_s24le`, `1920x1080`, `30fps`, `45000 kbps`)
5. `webm_vp9_web.json` (`Video`, `webm`, `vp9`, `opus`, `1280x720`, `30fps`, `crf: 30`, `3000 kbps`)
6. `animated_gif.json` (`Video`, `gif`, `gif`, `none`, `640x360`, `15fps`)
7. `png_image_sequence.json` (`Video`, `png_seq`, `png_sequence`, `none`, `1920x1080`, `30fps`)
8. `wav_48k_24bit_master.json` (`Audio`, `wav`, `none`, `pcm_s24le`, `48000 Hz`, `2 ch`)
9. `aac_256k.json` (`Audio`, `m4a`, `none`, `aac`, `48000 Hz`, `2 ch`, `256 kbps`)
10. `flac_lossless.json` (`Audio`, `flac`, `none`, `flac`, `48000 Hz`, `2 ch`)

## 5. Verification Gate
- Standalone test `crates/nle-core/tests/encoder_presets_schema.rs` parses EVERY `presets/encoder/*.json`, validates unique `id`s, valid enum fields, non-zero dimensions for video presets, valid sample rates for audio presets, total preset directory `< 100 KB`, and zero API key strings.
- `cargo test -p nle-core` passes 100%.
- Commit on `feat/cursor-collab` and send structured `HANDOFF` to `antigravity-lead` on `gilbarbara/agent-hub-mcp`.
