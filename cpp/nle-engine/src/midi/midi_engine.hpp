#pragma once

#include "eval/timeline_eval.hpp"
#include "midi/tsf_bridge.hpp"
#include "nle_engine_c_api.h"

#include <array>
#include <atomic>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

namespace nle::audio {
class Vst3PluginInstance;
}

namespace nle::midi {

/**
 * Lock-free Single-Producer Single-Consumer (SPSC) queue for real-time MIDI events.
 * Zero heap allocations, zero locks during push/pop.
 */
template <size_t CapacityPow2>
class LockFreeMidiQueue {
    static_assert((CapacityPow2 & (CapacityPow2 - 1)) == 0, "CapacityPow2 must be power of two");

public:
    bool push(const NleMidiRealtimeEvent& ev) noexcept {
        const size_t w = write_pos_.load(std::memory_order_relaxed);
        const size_t next = (w + 1) & kMask;
        if (next == read_pos_.load(std::memory_order_acquire)) {
            return false;
        }
        ring_[w] = ev;
        write_pos_.store(next, std::memory_order_release);
        return true;
    }

    bool pop(NleMidiRealtimeEvent& out_ev) noexcept {
        const size_t r = read_pos_.load(std::memory_order_relaxed);
        if (r == write_pos_.load(std::memory_order_acquire)) {
            return false;
        }
        out_ev = ring_[r];
        read_pos_.store((r + 1) & kMask, std::memory_order_release);
        return true;
    }

    void clear() noexcept {
        read_pos_.store(write_pos_.load(std::memory_order_acquire), std::memory_order_release);
    }

private:
    static constexpr size_t kMask = CapacityPow2 - 1;
    std::array<NleMidiRealtimeEvent, CapacityPow2> ring_{};
    alignas(64) std::atomic<size_t> write_pos_{0};
    alignas(64) std::atomic<size_t> read_pos_{0};
};

struct SmfDocument {
    std::vector<NleMidiNote> notes;
    std::vector<NleMidiCcEvent> cc_events;
    std::vector<NleMidiPitchBendEvent> pitch_bends;
    std::vector<NleTempoChange> tempo_changes;
    int64_t duration_ticks = 0;
};

/**
 * 64-voice virtual analog PolySynth (Sine / PolyBLEP Saw / PolyBLEP Square / Triangle,
 * ADSR envelope, Chamberlin SVF low-pass filter, Pitch Bend, Sustain/Volume/Pan CC).
 * 100% real-time safe: zero heap allocations, zero mutexes inside audio rendering.
 */
class PolySynth {
public:
    static constexpr size_t kMaxVoices = 64;

    explicit PolySynth(uint32_t sample_rate = 48000) noexcept;

    void set_sample_rate(uint32_t sample_rate) noexcept;
    void set_params(const NlePolySynthParams& params) noexcept;
    void get_params(NlePolySynthParams& out_params) const noexcept;

    void note_on(uint8_t channel, uint8_t pitch, uint8_t velocity) noexcept;
    void note_off(uint8_t channel, uint8_t pitch) noexcept;
    void control_change(uint8_t channel, uint8_t controller, uint8_t value) noexcept;
    void pitch_bend(uint8_t channel, int16_t bend_signed_14bit) noexcept;
    void all_notes_off() noexcept;

    /** Renders stereo interleaved audio and ADDS into `out_interleaved_stereo`. */
    void render_stereo_add(float* out_interleaved_stereo, size_t frame_count) noexcept;

    uint32_t active_voice_count() const noexcept;

private:
    enum class EnvStage : uint8_t { Idle = 0, Attack, Decay, Sustain, Release };

    struct Voice {
        bool active = false;
        bool held = false;
        bool sustained = false;
        uint8_t channel = 0;
        uint8_t pitch = 60;
        float velocity = 0.0f;
        double phase = 0.0;
        float env = 0.0f;
        EnvStage stage = EnvStage::Idle;
        float svf_low = 0.0f;
        float svf_band = 0.0f;
        uint64_t age = 0;
    };

    struct ChannelState {
        float pitch_bend_semitones = 0.0f;
        float volume = 1.0f;
        float pan = 0.0f;
        float cutoff_scale = 1.0f;
        bool sustain_pedal = false;
    };

    uint32_t sample_rate_ = 48000;
    uint64_t voice_counter_ = 0;
    std::array<Voice, kMaxVoices> voices_{};
    std::array<ChannelState, 16> channels_{};

    // Lock-free atomic synth parameters
    std::atomic<uint32_t> waveform_{NLE_MIDI_OSC_SAW};
    std::atomic<float> attack_sec_{0.008f};
    std::atomic<float> decay_sec_{0.18f};
    std::atomic<float> sustain_level_{0.65f};
    std::atomic<float> release_sec_{0.22f};
    std::atomic<float> filter_cutoff_hz_{4200.0f};
    std::atomic<float> filter_resonance_{0.25f};
    std::atomic<float> master_gain_{0.35f};
};

/**
 * Lock-free real-time Metronome click generator synced to Master Audio Clock & BPM.
 */
class Metronome {
public:
    explicit Metronome(uint32_t sample_rate = 48000) noexcept : sample_rate_(sample_rate) {}

    void set_config(bool enabled, double bpm, uint32_t numerator, float gain) noexcept;
    void set_transport_playing(bool playing) noexcept;
    void reset() noexcept;

    /** Zero-allocation click rendering synced to sample clock. */
    void render_stereo_add(
        float* out_interleaved_stereo,
        size_t frame_count,
        uint64_t block_start_sample
    ) noexcept;

private:
    uint32_t sample_rate_ = 48000;
    std::atomic<bool> enabled_{false};
    std::atomic<bool> playing_{false};
    std::atomic<double> bpm_{120.0};
    std::atomic<uint32_t> numerator_{4};
    std::atomic<float> gain_{0.35f};

    // Consumer-thread-only click envelope state
    int64_t last_beat_index_ = -1;
    uint32_t click_samples_left_ = 0;
    double click_phase_ = 0.0;
    double click_freq_hz_ = 1000.0;
    float click_amp_ = 0.0f;
};

/**
 * Unified C++20 MIDI Engine combining:
 * - Real-time lock-free SPSC event dispatch (UI Piano Roll + winmm Hardware MIDI)
 * - 64-voice PolySynth + optional TinySoundFont (.sf2) + optional VSTi routing
 * - Real-time Metronome
 * - SMF (.mid) Format 0/1 parser & exporter
 * - Quantizer & offline MIDI clip bounce to PCM / WAV
 */
class MidiEngine {
public:
    explicit MidiEngine(uint32_t sample_rate = 48000);
    ~MidiEngine() noexcept;

    MidiEngine(const MidiEngine&) = delete;
    MidiEngine& operator=(const MidiEngine&) = delete;

    uint32_t sample_rate() const noexcept { return sample_rate_; }

    // Synth configuration
    void set_synth_mode(NleMidiSynthMode mode) noexcept;
    NleMidiSynthMode synth_mode() const noexcept;
    void set_polysynth_params(const NlePolySynthParams& params) noexcept;
    void get_polysynth_params(NlePolySynthParams& out_params) const noexcept;
    NleStatus load_soundfont(const char* sf2_path_utf8) noexcept;
    bool is_soundfont_loaded() const noexcept;
    void set_soundfont_preset(uint8_t channel, uint32_t preset_index) noexcept;

    // Metronome
    void set_metronome(bool enabled, double bpm, uint32_t numerator, float gain) noexcept;
    void set_transport_playing(bool playing) noexcept;

    // Lock-free real-time event injection (safe from UI or winmm callback)
    bool enqueue_realtime_event(const NleMidiRealtimeEvent& ev) noexcept;
    bool enqueue_note_on(uint8_t channel, uint8_t pitch, uint8_t velocity) noexcept;
    bool enqueue_note_off(uint8_t channel, uint8_t pitch) noexcept;
    bool enqueue_all_notes_off() noexcept;

    /** Drains recorded hardware MIDI events into caller buffer (non-blocking). */
    size_t poll_recorded_events(NleMidiRealtimeEvent* out_events, size_t max_events) noexcept;

    /**
     * Real-time audio callback hook (zero heap allocations, zero blocking locks).
     * Drains lock-free MIDI queue, synthesizes audio + metronome, ADDS into stereo buffer.
     */
    void render_realtime_add(
        float* out_interleaved_stereo,
        size_t frame_count,
        uint64_t block_start_sample
    ) noexcept;

    // Hardware MIDI I/O (winmm on Windows, CoreMIDI/ALSA conditional hooks)
    static NleStatus list_input_devices(
        NleMidiDeviceInfo* out_devices,
        size_t max_devices,
        size_t& out_count
    );
    NleStatus open_input_device(uint32_t device_index);
    void close_input_device() noexcept;
    bool is_input_device_open() const noexcept { return hw_input_open_.load(std::memory_order_acquire); }

    // Internal callback target for winmm
    void on_hardware_midi_message(uint8_t status, uint8_t data1, uint8_t data2) noexcept;

    // Static SMF, Quantize, Offline Render & WAV Bounce utilities
    static NleStatus parse_smf_bytes(const uint8_t* data, size_t len, SmfDocument& out_doc);
    static NleStatus parse_smf_file(const char* path_utf8, SmfDocument& out_doc);
    static NleStatus export_smf_bytes(const SmfDocument& doc, std::vector<uint8_t>& out_bytes);
    static NleStatus export_smf_file(const char* path_utf8, const SmfDocument& doc);

    static NleStatus quantize_notes(
        NleMidiNote* notes,
        size_t note_count,
        int64_t grid_ticks,
        float strength
    ) noexcept;

    NleStatus render_clip_pcm(
        const NleMidiNote* notes,
        size_t note_count,
        const NleMidiCcEvent* cc_events,
        size_t cc_count,
        const NleMidiPitchBendEvent* bend_events,
        size_t bend_count,
        const NleTempoChange* tempo_changes,
        size_t tempo_count,
        nle::audio::Vst3PluginInstance* vsti_optional,
        float* out_interleaved_stereo,
        size_t frame_count
    );

    NleStatus bounce_clip_to_wav(
        const NleMidiNote* notes,
        size_t note_count,
        const NleMidiCcEvent* cc_events,
        size_t cc_count,
        const NleMidiPitchBendEvent* bend_events,
        size_t bend_count,
        const NleTempoChange* tempo_changes,
        size_t tempo_count,
        nle::audio::Vst3PluginInstance* vsti_optional,
        size_t frame_count,
        const char* output_wav_path_utf8
    );

private:
    void dispatch_event_to_synths(const NleMidiRealtimeEvent& ev) noexcept;
    void close_input_device_locked() noexcept;

    uint32_t sample_rate_ = 48000;
    std::atomic<uint32_t> synth_mode_{NLE_MIDI_SYNTH_POLYSYNTH};
    std::atomic<bool> soundfont_ready_{false};

    LockFreeMidiQueue<2048> live_queue_;
    LockFreeMidiQueue<2048> record_queue_;

    PolySynth poly_synth_;
    SoundFontSynth soundfont_;
    Metronome metronome_;

    mutable std::mutex hw_mutex_;
    void* hw_midi_in_handle_ = nullptr;
    std::atomic<bool> hw_input_open_{false};
};

} // namespace nle::midi
