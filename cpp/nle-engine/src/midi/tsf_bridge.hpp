#pragma once

#include "nle_engine_c_api.h"

#include <cstddef>
#include <cstdint>
#include <string>

struct tsf;

namespace nle::midi {

/**
 * Isolated RAII wrapper around single-header TinySoundFont (`tsf.h`).
 * When compiled without `NLE_HAS_TSF`, smoothly degrades so PolySynth remains active.
 */
class SoundFontSynth {
public:
    SoundFontSynth() noexcept = default;
    ~SoundFontSynth() noexcept;

    SoundFontSynth(const SoundFontSynth&) = delete;
    SoundFontSynth& operator=(const SoundFontSynth&) = delete;

    static bool has_tsf() noexcept;

    NleStatus load_file(const char* sf2_path_utf8, uint32_t sample_rate) noexcept;
    void unload() noexcept;
    bool is_loaded() const noexcept { return handle_ != nullptr; }

    uint32_t preset_count() const noexcept;
    void set_channel_preset(uint8_t channel, uint32_t preset_index) noexcept;

    // Real-time safe (no heap allocation once loaded and pre-configured)
    void note_on(uint8_t channel, uint8_t pitch, float velocity_0_1) noexcept;
    void note_off(uint8_t channel, uint8_t pitch) noexcept;
    void all_notes_off() noexcept;
    void control_change(uint8_t channel, uint8_t controller, uint8_t value) noexcept;
    void pitch_bend(uint8_t channel, int16_t bend_signed_14bit) noexcept;

    void render_stereo_add(float* out_interleaved_stereo, size_t frame_count) noexcept;

private:
    tsf* handle_ = nullptr;
    uint32_t sample_rate_ = 48000;
};

} // namespace nle::midi
