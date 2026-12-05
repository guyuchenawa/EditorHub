#pragma once

#include "nle_engine_c_api.h"

#include <array>
#include <atomic>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>

namespace nle::midi {
class PolySynth;
}

namespace nle::audio {

/**
 * Cross-platform VST3 Audio Plugin Host wrapper.
 * Supports scanning `.vst3` bundle directories, probing native VST3 module entry points,
 * and executing lock-free stereo processing (including built-in reference host plugins
 * `builtin://stereo-widener` and `builtin://warm-tape` for zero-dependency verification).
 */
class Vst3PluginInstance {
public:
    static constexpr size_t kMaxParams = 8;

    enum class Kind {
        BuiltinStereoWidener,
        BuiltinWarmTape,
        BuiltinPolySynthVsti,
        NativeVst3Module,
    };

    Vst3PluginInstance(std::string path, std::string name, Kind kind, void* native_lib);
    ~Vst3PluginInstance() noexcept;

    Vst3PluginInstance(const Vst3PluginInstance&) = delete;
    Vst3PluginInstance& operator=(const Vst3PluginInstance&) = delete;

    const std::string& name() const noexcept { return name_; }
    uint32_t param_count() const noexcept { return param_count_; }

    NleStatus set_param(uint32_t index, float normalized_value) noexcept;
    NleStatus get_param(uint32_t index, float& out_value) const noexcept;

    /** Real-time safe, zero-allocation stereo audio processing. */
    NleStatus process_stereo(float* interleaved_stereo, size_t frame_count) noexcept;

    /** Real-time safe, sample-accurate MIDI event delivery + stereo synthesis for VSTi plugins. */
    NleStatus process_midi_stereo(
        const NleMidiRealtimeEvent* events,
        size_t event_count,
        float* interleaved_stereo,
        size_t frame_count,
        uint32_t sample_rate
    ) noexcept;

    static NleStatus scan_directory(
        const char* dir_utf8,
        NleVst3PluginInfo* out_plugins,
        size_t max_plugins,
        size_t& out_count
    );

    static NleStatus load(
        const char* plugin_path_utf8,
        std::unique_ptr<Vst3PluginInstance>& out_instance
    );

private:
    std::string path_;
    std::string name_;
    Kind kind_;
    void* native_lib_ = nullptr;
    uint32_t param_count_ = 2;
    std::array<std::atomic<float>, kMaxParams> params_{};
    std::unique_ptr<nle::midi::PolySynth> vsti_synth_;
};

} // namespace nle::audio
