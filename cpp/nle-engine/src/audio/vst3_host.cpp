#include "audio/vst3_host.hpp"
#include "midi/midi_engine.hpp"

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
    } else if (kind_ == Kind::BuiltinPolySynthVsti) {
        param_count_ = 4;
        params_[0].store(0.45f, std::memory_order_relaxed); // filter cutoff norm
        params_[1].store(0.25f, std::memory_order_relaxed); // resonance
        params_[2].store(0.20f, std::memory_order_relaxed); // release
        params_[3].store(0.65f, std::memory_order_relaxed); // gain
        vsti_synth_ = std::make_unique<nle::midi::PolySynth>(48000);
    } else {
        param_count_ = 4;
        vsti_synth_ = std::make_unique<nle::midi::PolySynth>(48000);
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

NleStatus Vst3PluginInstance::process_midi_stereo(
    const NleMidiRealtimeEvent* events,
    size_t event_count,
    float* interleaved_stereo,
    size_t frame_count,
    uint32_t sample_rate
) noexcept {
    if (!interleaved_stereo) {
        return NLE_ERR_INVALID_ARG;
    }
    if (frame_count == 0) {
        return NLE_OK;
    }
    if (!vsti_synth_) {
        return process_stereo(interleaved_stereo, frame_count);
    }

    if (sample_rate > 0) {
        vsti_synth_->set_sample_rate(sample_rate);
    }
    NlePolySynthParams sp{};
    sp.waveform = NLE_MIDI_OSC_SAW;
    sp.attack_sec = 0.008f;
    sp.decay_sec = 0.16f;
    sp.sustain_level = 0.65f;
    sp.release_sec = 0.05f + params_[2].load(std::memory_order_relaxed) * 1.5f;
    sp.filter_cutoff_hz = 250.0f + params_[0].load(std::memory_order_relaxed) * 10000.0f;
    sp.filter_resonance = params_[1].load(std::memory_order_relaxed) * 0.85f;
    sp.master_gain = 0.15f + params_[3].load(std::memory_order_relaxed) * 0.6f;
    vsti_synth_->set_params(sp);

    // Sample-accurate sub-block splitting (strictly zero heap allocations)
    size_t cursor = 0;
    if (events) {
        for (size_t i = 0; i < event_count; ++i) {
            const auto& ev = events[i];
            const size_t ev_pos = std::min<size_t>(ev.sample_offset, frame_count);
            if (ev_pos > cursor) {
                vsti_synth_->render_stereo_add(interleaved_stereo + cursor * 2, ev_pos - cursor);
                cursor = ev_pos;
            }
            const uint8_t type = ev.status & 0xF0u;
            const uint8_t ch = ev.status & 0x0Fu;
            if (type == 0x90u && ev.data2 > 0) {
                vsti_synth_->note_on(ch, ev.data1, ev.data2);
            } else if (type == 0x80u || (type == 0x90u && ev.data2 == 0)) {
                vsti_synth_->note_off(ch, ev.data1);
            } else if (type == 0xB0u) {
                vsti_synth_->control_change(ch, ev.data1, ev.data2);
            } else if (type == 0xE0u) {
                const int16_t bend = static_cast<int16_t>(
                    ((static_cast<int>(ev.data2 & 0x7Fu) << 7) | static_cast<int>(ev.data1 & 0x7Fu)) - 8192
                );
                vsti_synth_->pitch_bend(ch, bend);
            }
        }
    }
    if (cursor < frame_count) {
        vsti_synth_->render_stereo_add(interleaved_stereo + cursor * 2, frame_count - cursor);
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

    // Always expose built-in reference host DSP & VSTi plugins first
    emit("Stereo Widener (VST3 Host Ref)", "builtin://stereo-widener", 1);
    emit("Warm Tape Saturator (VST3 Host Ref)", "builtin://warm-tape", 1);
    emit("Analog PolySynth (VSTi Ref)", "builtin://polysynth-vsti", 1);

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
    if (path == "builtin://polysynth-vsti") {
        out_instance = std::make_unique<Vst3PluginInstance>(
            path, "Analog PolySynth VSTi", Kind::BuiltinPolySynthVsti, nullptr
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
