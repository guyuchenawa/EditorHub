use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn is_env_flag_enabled(name: &str) -> bool {
    match env::var(name) {
        Ok(val) => {
            let trimmed = val.trim().to_ascii_lowercase();
            !matches!(trimmed.as_str(), "off" | "0" | "false" | "no")
        }
        Err(_) => true,
    }
}

fn copy_ffmpeg_runtime_dlls(bin_dir: &Path, dest_dirs: &[PathBuf]) {
    let Ok(entries) = fs::read_dir(bin_dir) else {
        return;
    };
    let prefixes = [
        "avcodec-",
        "avformat-",
        "avutil-",
        "swscale-",
        "swresample-",
    ];
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".dll") || !prefixes.iter().any(|p| lower.starts_with(p)) {
            continue;
        }
        let src_len = entry.metadata().map(|m| m.len()).unwrap_or(0);
        for dir in dest_dirs {
            if !dir.exists() {
                let _ = fs::create_dir_all(dir);
            }
            let dst = dir.join(name);
            let needs_copy = match fs::metadata(&dst) {
                Ok(m) => m.len() != src_len,
                Err(_) => true,
            };
            if needs_copy {
                let _ = fs::copy(&path, &dst);
            }
        }
    }
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.join("../..");
    let cpp_dir = repo_root.join("cpp/nle-engine");

    for rel in [
        "CMakeLists.txt",
        "include/nle_engine_c_api.h",
        "src/c_api.cpp",
        "src/eval/timeline_eval.hpp",
        "src/eval/timeline_eval.cpp",
        "src/media/media_engine.hpp",
        "src/media/media_engine.cpp",
        "src/media/native_mov_demuxer.hpp",
        "src/media/native_mov_demuxer.cpp",
        "src/media/native_mf_decoder.hpp",
        "src/media/native_mf_decoder.cpp",
        "src/media/prores_entropy_decoder.hpp",
        "src/media/prores_entropy_decoder.cpp",
        "src/audio/audio_engine.hpp",
        "src/audio/audio_engine.cpp",
        "src/audio/beat_detector.cpp",
        "src/processing/fx_kernels.cpp",
        "src/processing/transform_compositor.hpp",
        "src/processing/transform_compositor.cpp",
        "src/audio/audio_device_miniaudio.cpp",
        "src/audio/spectral_engine.hpp",
        "src/audio/spectral_engine.cpp",
        "src/audio/vst3_host.cpp",
        "src/audio/vst3_host.hpp",
        "src/midi/midi_engine.hpp",
        "src/midi/midi_engine.cpp",
        "src/midi/tsf_bridge.hpp",
        "src/midi/tsf_bridge.cpp",
        "src/processing/color_processing.hpp",
        "src/processing/color_processing.cpp",
        "src/processing/image_encode.hpp",
        "src/processing/image_encode.cpp",
        "src/processing/matting_engine.hpp",
        "src/processing/matting_engine.cpp",
        "src/processing/subtitle_engine.hpp",
        "src/processing/subtitle_engine.cpp",
        "src/raster/tile_store.hpp",
        "src/raster/tile_store.cpp",
        "src/raster/image_io.hpp",
        "src/raster/image_io.cpp",
        "src/raster/selection_engine.hpp",
        "src/raster/selection_engine.cpp",
        "src/raster/brush_engine.hpp",
        "src/raster/brush_engine.cpp",
        "src/raster/raster_filters.hpp",
        "src/raster/raster_filters.cpp",
        "src/raster/raster_engine.hpp",
        "src/raster/raster_engine.cpp",
        "src/encoder/encoder_engine.hpp",
        "src/encoder/encoder_engine.cpp",
        "src/interop/interop_common.hpp",
        "src/interop/interop_common.cpp",
        "src/interop/psd_codec.hpp",
        "src/interop/psd_codec.cpp",
        "src/interop/fcp7_xml.hpp",
        "src/interop/fcp7_xml.cpp",
        "src/interop/edl_codec.hpp",
        "src/interop/edl_codec.cpp",
        "src/interop/prproj_importer.hpp",
        "src/interop/prproj_importer.cpp",
        "src/interop/sesx_codec.hpp",
        "src/interop/sesx_codec.cpp",
        "src/interop/epr_importer.hpp",
        "src/interop/epr_importer.cpp",
        "third_party/miniaudio/miniaudio.h",
        "third_party/tsf/tsf.h",
        "third_party/stb/stb_image_write.h",
        "third_party/stb/stb_image.h",
        "third_party/pocketfft/pocketfft_hdronly.h",
        "third_party/pugixml/pugixml.hpp",
        "third_party/pugixml/pugixml.cpp",
        "third_party/miniz/miniz.h",
        "third_party/miniz/miniz.c",
    ] {
        println!("cargo:rerun-if-changed={}", cpp_dir.join(rel).display());
    }
    println!("cargo:rerun-if-env-changed=FFMPEG_DIR");
    println!("cargo:rerun-if-env-changed=NLE_ENABLE_FFMPEG");
    println!("cargo:rerun-if-env-changed=NLE_ENABLE_MINIAUDIO");

    let target = env::var("TARGET").unwrap_or_default();
    let ffmpeg_enabled = is_env_flag_enabled("NLE_ENABLE_FFMPEG");
    let miniaudio_header_exists = cpp_dir.join("third_party/miniaudio/miniaudio.h").exists();
    let miniaudio_enabled = is_env_flag_enabled("NLE_ENABLE_MINIAUDIO") && miniaudio_header_exists;

    let resolved_ffmpeg_dir: Option<PathBuf> = if ffmpeg_enabled {
        let env_dir = env::var("FFMPEG_DIR")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        let auto_dir = repo_root.join(".ffmpeg");
        let candidate = env_dir.or_else(|| {
            if auto_dir.join("include/libavcodec/avcodec.h").exists() {
                Some(auto_dir)
            } else {
                None
            }
        });
        candidate.filter(|dir| {
            dir.join("include/libavcodec/avcodec.h").exists() && dir.join("lib").exists()
        })
    } else {
        None
    };

    let mut cfg = cmake::Config::new(&cpp_dir);
    cfg.define("NLE_BUILD_TESTS", "OFF");

    if target.contains("windows-gnu") {
        // Explicitly select Ninja or MinGW Makefiles so CMake uses GCC/G++ instead of MSVC
        if Command::new("ninja").arg("--version").output().is_ok() {
            cfg.generator("Ninja");
        } else {
            cfg.generator("MinGW Makefiles");
        }
        cfg.define("CMAKE_C_COMPILER", "gcc");
        cfg.define("CMAKE_CXX_COMPILER", "g++");
    }

    cfg.define("NLE_ENABLE_FFMPEG", if ffmpeg_enabled { "ON" } else { "OFF" });
    cfg.define("NLE_ENABLE_MINIAUDIO", if miniaudio_enabled { "ON" } else { "OFF" });
    if let Some(ref ffmpeg_dir) = resolved_ffmpeg_dir {
        cfg.define("FFMPEG_DIR", ffmpeg_dir);
    }

    let dst = cfg.build();
    println!("cargo:rustc-link-search=native={}", dst.join("lib").display());
    println!("cargo:rustc-link-lib=static=nle_engine");

    // Link C++ standard library depending on target toolchain
    if target.contains("apple") {
        println!("cargo:rustc-link-lib=dylib=c++");
    } else if target.contains("windows-gnu") {
        // Discover active g++ lib search dirs dynamically and link libstdc++ + libwinpthread
        // statically to avoid Windows PATH DLL mismatches (0xC0000139).
        for lib_file in ["libstdc++.a", "libgcc.a", "libwinpthread.a"] {
            if let Ok(out) = Command::new("g++").arg(format!("-print-file-name={lib_file}")).output() {
                if out.status.success() {
                    let path_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    let path = PathBuf::from(&path_str);
                    if let Some(parent) = path.parent() {
                        if parent.exists() {
                            println!("cargo:rustc-link-search=native={}", parent.display());
                        }
                    }
                }
            }
        }
        println!("cargo:rustc-link-lib=static=stdc++");
        println!("cargo:rustc-link-lib=static=winpthread");
    } else if target.contains("gnu") || target.contains("linux") {
        println!("cargo:rustc-link-lib=dylib=stdc++");
    }

    // Link system audio, hardware MIDI & OS-native Media Foundation / D3D11 libraries
    if target.contains("windows") {
        println!("cargo:rustc-link-lib=winmm");
        println!("cargo:rustc-link-lib=mfplat");
        println!("cargo:rustc-link-lib=mfreadwrite");
        println!("cargo:rustc-link-lib=mfuuid");
        println!("cargo:rustc-link-lib=d3d11");
    }
    if miniaudio_enabled {
        if target.contains("windows") {
            println!("cargo:rustc-link-lib=ole32");
            println!("cargo:rustc-link-lib=uuid");
        } else if target.contains("linux") {
            println!("cargo:rustc-link-lib=pthread");
            println!("cargo:rustc-link-lib=dl");
            println!("cargo:rustc-link-lib=m");
        }
    }

    // Link FFmpeg libraries ONLY when enabled and present; copy runtime DLLs for Windows cargo test/run
    if let Some(ref ffmpeg_dir) = resolved_ffmpeg_dir {
        let lib_dir = ffmpeg_dir.join("lib");
        println!("cargo:rustc-link-search=native={}", lib_dir.display());
        for lib in ["avformat", "avcodec", "avutil", "swscale", "swresample"] {
            println!("cargo:rustc-link-lib={lib}");
        }

        if target.contains("windows") {
            let bin_dir = ffmpeg_dir.join("bin");
            if bin_dir.exists() {
                if let Ok(out_dir_str) = env::var("OUT_DIR") {
                    let out_dir = PathBuf::from(out_dir_str);
                    // Support both Cargo <1.9x (`target/<profile>/build/<pkg>-<hash>/out`)
                    // and Cargo >=1.100 (`target/<profile>/build/<pkg>/<hash>/out`).
                    if let Some(build_dir) = out_dir
                        .ancestors()
                        .find(|p| p.file_name().is_some_and(|n| n == "build"))
                    {
                        if let Some(profile_dir) = build_dir.parent() {
                            let dests = [profile_dir.to_path_buf(), profile_dir.join("deps")];
                            copy_ffmpeg_runtime_dlls(&bin_dir, &dests);
                        }
                    }
                }
            }
        }
    }
}
