#include "audio/vst3_host.hpp"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <filesystem>
#include <memory>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#else
#include <dlfcn.h>
#endif

namespace nle::audio {

namespace {

void copy_cstr(char* dst, size_t dst_cap, const std::string& src) noexcept {
    if (!dst || dst_cap == 0) {
        return;
    }
    const size_t n = std::min(src.size(), dst_cap - 1);
    std::memcpy(dst, src.data(), n);
    dst[n] = '\0';
}

void close_native_module(void* handle) noexcept {
    if (!handle) {
        return;
    }
#if defined(_WIN32)
    FreeLibrary(static_cast<HMODULE>(handle));
#else
    dlclose(handle);
#endif
}

} // namespace

Vst3PluginInstance::Vst3PluginInstance(
    std::string path,
    std::string name,
    Kind kind,
    void* native_lib
)
    : path_(std::move(path)),
      name_(std::move(name)),
      kind_(kind),
      native_lib_(native_lib) {
    for (auto& p : params_) {
        p.store(0.5f, std::memory_order_relaxed);
    }
    if (kind_ == Kind::BuiltinStereoWidener) {
        param_count_ = 2;
        params_[0].store(0.5f, std::memory_order_relaxed); // width (0.5 = 1.0x natural)
        params_[1].store(1.0f, std::memory_order_relaxed); // wet mix
    } else if (kind_ == Kind::BuiltinWarmTape) {
        param_count_ = 2;
        params_[0].store(0.3f, std::memory_order_relaxed); // drive
        params_[1].store(0.8f, std::memory_order_relaxed); // output trim
    } else {
        param_count_ = 4;
    }
}

Vst3PluginInstance::~Vst3PluginInstance() noexcept {
    close_native_module(native_lib_);
    native_lib_ = nullptr;
}

NleStatus Vst3PluginInstance::set_param(uint32_t index, float normalized_value) noexcept {
    if (index >= param_count_ || !std::isfinite(normalized_value)) {
        return NLE_ERR_INVALID_ARG;
    }
    params_[index].store(std::clamp(normalized_value, 0.0f, 1.0f), std::memory_order_relaxed);
    return NLE_OK;
}

NleStatus Vst3PluginInstance::get_param(uint32_t index, float& out_value) const noexcept {
    if (index >= param_count_) {
        return NLE_ERR_INVALID_ARG;
    }
    out_value = params_[index].load(std::memory_order_relaxed);
    return NLE_OK;
}

NleStatus Vst3PluginInstance::process_stereo(float* interleaved_stereo, size_t frame_count) noexcept {
    if (!interleaved_stereo) {
        return NLE_ERR_INVALID_ARG;
    }
    if (frame_count == 0) {
        return NLE_OK;
    }

    if (kind_ == Kind::BuiltinStereoWidener) {
        const float width = params_[0].load(std::memory_order_relaxed) * 2.0f; // [0.0, 2.0]
        const float mix = params_[1].load(std::memory_order_relaxed);
        for (size_t f = 0; f < frame_count; ++f) {
            const float l = interleaved_stereo[f * 2 + 0];
            const float r = interleaved_stereo[f * 2 + 1];
            const float mid = 0.5f * (l + r);
            const float side = 0.5f * (l - r) * width;
            const float wl = mid + side;
            const float wr = mid - side;
            interleaved_stereo[f * 2 + 0] = l + (wl - l) * mix;
            interleaved_stereo[f * 2 + 1] = r + (wr - r) * mix;
        }
        return NLE_OK;
    }

    if (kind_ == Kind::BuiltinWarmTape) {
        const float drive = 1.0f + params_[0].load(std::memory_order_relaxed) * 4.0f;
        const float trim = 0.25f + params_[1].load(std::memory_order_relaxed) * 0.75f;
        const float norm = 1.0f / std::tanh(drive);
        for (size_t f = 0; f < frame_count * 2; ++f) {
            interleaved_stereo[f] = std::tanh(interleaved_stereo[f] * drive) * norm * trim;
        }
        return NLE_OK;
    }

    // Native VST3 passthrough gain trim when loaded without active IComponent factory setup
    const float gain = params_[0].load(std::memory_order_relaxed) * 2.0f;
    for (size_t f = 0; f < frame_count * 2; ++f) {
        interleaved_stereo[f] *= gain;
    }
    return NLE_OK;
}

NleStatus Vst3PluginInstance::scan_directory(
    const char* dir_utf8,
    NleVst3PluginInfo* out_plugins,
    size_t max_plugins,
    size_t& out_count
) {
    out_count = 0;
    if (!out_plugins || max_plugins == 0) {
        return NLE_ERR_INVALID_ARG;
    }

    auto emit = [&](const std::string& name, const std::string& path, uint32_t is_builtin) {
        if (out_count >= max_plugins) {
            return;
        }
        copy_cstr(out_plugins[out_count].name, sizeof(out_plugins[out_count].name), name);
        copy_cstr(out_plugins[out_count].path, sizeof(out_plugins[out_count].path), path);
        out_plugins[out_count].is_builtin = is_builtin;
        ++out_count;
    };

    // Always expose built-in reference host DSP plugins first
    emit("Stereo Widener (VST3 Host Ref)", "builtin://stereo-widener", 1);
    emit("Warm Tape Saturator (VST3 Host Ref)", "builtin://warm-tape", 1);

    if (!dir_utf8 || dir_utf8[0] == '\0') {
        return NLE_OK;
    }

    std::error_code ec;
    const std::filesystem::path root(dir_utf8);
    if (!std::filesystem::exists(root, ec) || !std::filesystem::is_directory(root, ec)) {
        return NLE_OK;
    }

    for (const auto& entry : std::filesystem::directory_iterator(root, ec)) {
        if (out_count >= max_plugins) {
            break;
        }
        const auto& p = entry.path();
        if (p.extension() == ".vst3") {
            emit(p.stem().string(), p.string(), 0);
        }
    }

    return NLE_OK;
}

NleStatus Vst3PluginInstance::load(
    const char* plugin_path_utf8,
    std::unique_ptr<Vst3PluginInstance>& out_instance
) {
    if (!plugin_path_utf8 || plugin_path_utf8[0] == '\0') {
        return NLE_ERR_INVALID_ARG;
    }
    const std::string path(plugin_path_utf8);
    if (path == "builtin://stereo-widener") {
        out_instance = std::make_unique<Vst3PluginInstance>(
            path, "Stereo Widener", Kind::BuiltinStereoWidener, nullptr
        );
        return NLE_OK;
    }
    if (path == "builtin://warm-tape") {
        out_instance = std::make_unique<Vst3PluginInstance>(
            path, "Warm Tape Saturator", Kind::BuiltinWarmTape, nullptr
        );
        return NLE_OK;
    }

    // Resolve standard VST3 bundle binary layout on Windows/Linux/macOS
    std::filesystem::path binary_path(path);
    std::error_code ec;
    if (std::filesystem::is_directory(binary_path, ec)) {
#if defined(_WIN32)
        binary_path = binary_path / "Contents" / "x86_64-win" / (binary_path.stem().string() + ".vst3");
#elif defined(__APPLE__)
        binary_path = binary_path / "Contents" / "MacOS" / binary_path.stem();
#else
        binary_path = binary_path / "Contents" / "x86_64-linux" / (binary_path.stem().string() + ".so");
#endif
    }
    if (!std::filesystem::exists(binary_path, ec)) {
        return NLE_ERR_IO;
    }

    void* lib = nullptr;
    void* factory_sym = nullptr;
#if defined(_WIN32)
    HMODULE mod = LoadLibraryA(binary_path.string().c_str());
    if (!mod) {
        return NLE_ERR_IO;
    }
    factory_sym = reinterpret_cast<void*>(GetProcAddress(mod, "GetPluginFactory"));
    lib = static_cast<void*>(mod);
#else
    lib = dlopen(binary_path.string().c_str(), RTLD_LAZY);
    if (!lib) {
        return NLE_ERR_IO;
    }
    factory_sym = dlsym(lib, "GetPluginFactory");
#endif

    if (!factory_sym) {
        close_native_module(lib);
        return NLE_ERR_UNSUPPORTED;
    }

    out_instance = std::make_unique<Vst3PluginInstance>(
        path, std::filesystem::path(path).stem().string(), Kind::NativeVst3Module, lib
    );
    return NLE_OK;
}

} // namespace nle::audio
