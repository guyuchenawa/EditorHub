#include "midi/tsf_bridge.hpp"

#include <algorithm>
#include <cstring>

#if defined(NLE_HAS_TSF)
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wunused-function"
#pragma GCC diagnostic ignored "-Wunused-parameter"
#pragma GCC diagnostic ignored "-Wsign-compare"
#pragma GCC diagnostic ignored "-Wcast-qual"
#pragma GCC diagnostic ignored "-Wimplicit-fallthrough"
#pragma GCC diagnostic ignored "-Wconversion"
#endif
#define TSF_IMPLEMENTATION
#include "tsf.h"
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic pop
#endif
#endif

namespace nle::midi {

SoundFontSynth::~SoundFontSynth() noexcept {
    unload();
}

bool SoundFontSynth::has_tsf() noexcept {
#if defined(NLE_HAS_TSF)
    return true;
#else
    return false;
#endif
}

void SoundFontSynth::unload() noexcept {
#if defined(NLE_HAS_TSF)
    if (handle_) {
        tsf_close(handle_);
        handle_ = nullptr;
    }
#else
    handle_ = nullptr;
#endif
}

NleStatus SoundFontSynth::load_file(const char* sf2_path_utf8, uint32_t sample_rate) noexcept {
    if (!sf2_path_utf8 || sf2_path_utf8[0] == '\0' || sample_rate == 0) {
        return NLE_ERR_INVALID_ARG;
    }
#if defined(NLE_HAS_TSF)
    tsf* next = tsf_load_filename(sf2_path_utf8);
    if (!next) {
        return NLE_ERR_IO;
    }
    tsf_set_output(next, TSF_STEREO_INTERLEAVED, static_cast<int>(sample_rate), -3.0f);
    // Pre-allocate 64 voices upfront so real-time audio callbacks perform zero heap allocations
    tsf_set_max_voices(next, 64);
    for (int ch = 0; ch < 16; ++ch) {
        tsf_channel_set_bank_preset(next, ch, ch == 9 ? 128 : 0, 0);
    }
    unload();
    handle_ = next;
    sample_rate_ = sample_rate;
    return NLE_OK;
#else
    (void)sample_rate;
    return NLE_ERR_UNSUPPORTED;
#endif
}

uint32_t SoundFontSynth::preset_count() const noexcept {
#if defined(NLE_HAS_TSF)
    return handle_ ? static_cast<uint32_t>(std::max(0, tsf_get_presetcount(handle_))) : 0u;
#else
    return 0u;
#endif
}

void SoundFontSynth::set_channel_preset(uint8_t channel, uint32_t preset_index) noexcept {
#if defined(NLE_HAS_TSF)
    if (handle_) {
        tsf_channel_set_presetindex(handle_, channel & 0x0Fu, static_cast<int>(preset_index));
    }
#else
    (void)channel;
    (void)preset_index;
#endif
}

void SoundFontSynth::note_on(uint8_t channel, uint8_t pitch, float velocity_0_1) noexcept {
#if defined(NLE_HAS_TSF)
    if (handle_) {
        tsf_channel_note_on(handle_, channel & 0x0Fu, pitch & 0x7Fu, std::clamp(velocity_0_1, 0.0f, 1.0f));
    }
#else
    (void)channel;
    (void)pitch;
    (void)velocity_0_1;
#endif
}

void SoundFontSynth::note_off(uint8_t channel, uint8_t pitch) noexcept {
#if defined(NLE_HAS_TSF)
    if (handle_) {
        tsf_channel_note_off(handle_, channel & 0x0Fu, pitch & 0x7Fu);
    }
#else
    (void)channel;
    (void)pitch;
#endif
}

void SoundFontSynth::all_notes_off() noexcept {
#if defined(NLE_HAS_TSF)
    if (handle_) {
        tsf_note_off_all(handle_);
    }
#endif
}

void SoundFontSynth::control_change(uint8_t channel, uint8_t controller, uint8_t value) noexcept {
#if defined(NLE_HAS_TSF)
    if (handle_) {
        tsf_channel_midi_control(handle_, channel & 0x0Fu, controller & 0x7Fu, value & 0x7Fu);
    }
#else
    (void)channel;
    (void)controller;
    (void)value;
#endif
}

void SoundFontSynth::pitch_bend(uint8_t channel, int16_t bend_signed_14bit) noexcept {
#if defined(NLE_HAS_TSF)
    if (handle_) {
        const int wheel = std::clamp(static_cast<int>(bend_signed_14bit) + 8192, 0, 16383);
        tsf_channel_set_pitchwheel(handle_, channel & 0x0Fu, wheel);
    }
#else
    (void)channel;
    (void)bend_signed_14bit;
#endif
}

void SoundFontSynth::render_stereo_add(float* out_interleaved_stereo, size_t frame_count) noexcept {
#if defined(NLE_HAS_TSF)
    if (handle_ && out_interleaved_stereo && frame_count > 0) {
        tsf_render_float(handle_, out_interleaved_stereo, static_cast<int>(frame_count), 1);
    }
#else
    (void)out_interleaved_stereo;
    (void)frame_count;
#endif
}

} // namespace nle::midi
