#include "midi/midi_engine.hpp"

#include "audio/vst3_host.hpp"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <fstream>
#include <limits>
#include <numbers>

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <mmsystem.h>
#endif

namespace nle::midi {

namespace {

constexpr double kTwoPi = 2.0 * std::numbers::pi_v<double>;

inline double midi_note_to_freq(double note_num) noexcept {
    return 440.0 * std::pow(2.0, (note_num - 69.0) / 12.0);
}

inline double poly_blep(double t, double dt) noexcept {
    if (dt <= 0.0) {
        return 0.0;
    }
    if (t < dt) {
        const double x = t / dt;
        return x + x - x * x - 1.0;
    }
    if (t > 1.0 - dt) {
        const double x = (t - 1.0) / dt;
        return x * x + x + x + 1.0;
    }
    return 0.0;
}

inline void copy_cstr(char* dst, size_t cap, const char* src) noexcept {
    if (!dst || cap == 0) {
        return;
    }
    if (!src) {
        dst[0] = '\0';
        return;
    }
    const size_t n = std::min(std::strlen(src), cap - 1);
    std::memcpy(dst, src, n);
    dst[n] = '\0';
}

uint16_t read_be16(const uint8_t* p) noexcept {
    return static_cast<uint16_t>((static_cast<uint16_t>(p[0]) << 8) | p[1]);
}

uint32_t read_be32(const uint8_t* p) noexcept {
    return (static_cast<uint32_t>(p[0]) << 24) |
           (static_cast<uint32_t>(p[1]) << 16) |
           (static_cast<uint32_t>(p[2]) << 8) |
           static_cast<uint32_t>(p[3]);
}

void write_be16(std::vector<uint8_t>& out, uint16_t v) {
    out.push_back(static_cast<uint8_t>((v >> 8) & 0xFFu));
    out.push_back(static_cast<uint8_t>(v & 0xFFu));
}

void write_be32(std::vector<uint8_t>& out, uint32_t v) {
    out.push_back(static_cast<uint8_t>((v >> 24) & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 16) & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 8) & 0xFFu));
    out.push_back(static_cast<uint8_t>(v & 0xFFu));
}

void write_le16(std::vector<uint8_t>& out, uint16_t v) {
    out.push_back(static_cast<uint8_t>(v & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 8) & 0xFFu));
}

void write_le32(std::vector<uint8_t>& out, uint32_t v) {
    out.push_back(static_cast<uint8_t>(v & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 8) & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 16) & 0xFFu));
    out.push_back(static_cast<uint8_t>((v >> 24) & 0xFFu));
}

bool read_vlq(const uint8_t* data, size_t end, size_t& pos, uint32_t& out_val) noexcept {
    out_val = 0;
    for (int i = 0; i < 4; ++i) {
        if (pos >= end) {
            return false;
        }
        const uint8_t b = data[pos++];
        out_val = (out_val << 7) | static_cast<uint32_t>(b & 0x7Fu);
        if ((b & 0x80u) == 0) {
            return true;
        }
    }
    return false;
}

void write_vlq(std::vector<uint8_t>& out, uint32_t value) {
    uint8_t buf[4];
    int count = 0;
    buf[count++] = static_cast<uint8_t>(value & 0x7Fu);
    value >>= 7;
    while (value > 0 && count < 4) {
        buf[count++] = static_cast<uint8_t>((value & 0x7Fu) | 0x80u);
        value >>= 7;
    }
    for (int i = count - 1; i >= 0; --i) {
        out.push_back(buf[i]);
    }
}

#if defined(_WIN32)
void CALLBACK winmm_midi_in_proc(
    HMIDIIN /*hMidiIn*/,
    UINT wMsg,
    DWORD_PTR dwInstance,
    DWORD_PTR dwParam1,
    DWORD_PTR /*dwParam2*/
) noexcept {
    if (wMsg != MIM_DATA || dwInstance == 0) {
        return;
    }
    auto* engine = reinterpret_cast<MidiEngine*>(dwInstance);
    const uint32_t msg = static_cast<uint32_t>(dwParam1);
    const uint8_t status = static_cast<uint8_t>(msg & 0xFFu);
    const uint8_t data1 = static_cast<uint8_t>((msg >> 8) & 0x7Fu);
    const uint8_t data2 = static_cast<uint8_t>((msg >> 16) & 0x7Fu);
    engine->on_hardware_midi_message(status, data1, data2);
}
#endif

} // namespace

// ==================== PolySynth ====================

PolySynth::PolySynth(uint32_t sample_rate) noexcept
    : sample_rate_(sample_rate == 0 ? 48000 : sample_rate) {}

void PolySynth::set_sample_rate(uint32_t sample_rate) noexcept {
    sample_rate_ = sample_rate == 0 ? 48000 : sample_rate;
}

void PolySynth::set_params(const NlePolySynthParams& params) noexcept {
    waveform_.store(std::min<uint32_t>(params.waveform, NLE_MIDI_OSC_TRIANGLE), std::memory_order_relaxed);
    if (std::isfinite(params.attack_sec)) {
        attack_sec_.store(std::clamp(params.attack_sec, 0.001f, 4.0f), std::memory_order_relaxed);
    }
    if (std::isfinite(params.decay_sec)) {
        decay_sec_.store(std::clamp(params.decay_sec, 0.005f, 5.0f), std::memory_order_relaxed);
    }
    if (std::isfinite(params.sustain_level)) {
        sustain_level_.store(std::clamp(params.sustain_level, 0.0f, 1.0f), std::memory_order_relaxed);
    }
    if (std::isfinite(params.release_sec)) {
        release_sec_.store(std::clamp(params.release_sec, 0.005f, 6.0f), std::memory_order_relaxed);
    }
    if (std::isfinite(params.filter_cutoff_hz)) {
        filter_cutoff_hz_.store(std::clamp(params.filter_cutoff_hz, 80.0f, 18000.0f), std::memory_order_relaxed);
    }
    if (std::isfinite(params.filter_resonance)) {
        filter_resonance_.store(std::clamp(params.filter_resonance, 0.0f, 0.92f), std::memory_order_relaxed);
    }
    if (std::isfinite(params.master_gain)) {
        master_gain_.store(std::clamp(params.master_gain, 0.0f, 1.5f), std::memory_order_relaxed);
    }
}

void PolySynth::get_params(NlePolySynthParams& out_params) const noexcept {
    out_params.waveform = waveform_.load(std::memory_order_relaxed);
    out_params.attack_sec = attack_sec_.load(std::memory_order_relaxed);
    out_params.decay_sec = decay_sec_.load(std::memory_order_relaxed);
    out_params.sustain_level = sustain_level_.load(std::memory_order_relaxed);
    out_params.release_sec = release_sec_.load(std::memory_order_relaxed);
    out_params.filter_cutoff_hz = filter_cutoff_hz_.load(std::memory_order_relaxed);
    out_params.filter_resonance = filter_resonance_.load(std::memory_order_relaxed);
    out_params.master_gain = master_gain_.load(std::memory_order_relaxed);
}

void PolySynth::note_on(uint8_t channel, uint8_t pitch, uint8_t velocity) noexcept {
    channel &= 0x0Fu;
    pitch &= 0x7Fu;
    if (velocity == 0) {
        note_off(channel, pitch);
        return;
    }

    // Prefer reusing existing voice on same channel+pitch, then any idle voice, else oldest voice
    size_t target_idx = kMaxVoices;
    uint64_t oldest_age = std::numeric_limits<uint64_t>::max();
    size_t oldest_idx = 0;

    for (size_t i = 0; i < kMaxVoices; ++i) {
        if (voices_[i].active && voices_[i].channel == channel && voices_[i].pitch == pitch) {
            target_idx = i;
            break;
        }
        if (!voices_[i].active && target_idx == kMaxVoices) {
            target_idx = i;
        }
        if (voices_[i].age < oldest_age) {
            oldest_age = voices_[i].age;
            oldest_idx = i;
        }
    }
    if (target_idx == kMaxVoices) {
        target_idx = oldest_idx;
    }

    Voice& v = voices_[target_idx];
    v.active = true;
    v.held = true;
    v.sustained = false;
    v.channel = channel;
    v.pitch = pitch;
    v.velocity = std::clamp(static_cast<float>(velocity) / 127.0f, 0.01f, 1.0f);
    v.phase = 0.0;
    v.env = 0.0f;
    v.stage = EnvStage::Attack;
    v.svf_low = 0.0f;
    v.svf_band = 0.0f;
    v.age = ++voice_counter_;
}

void PolySynth::note_off(uint8_t channel, uint8_t pitch) noexcept {
    channel &= 0x0Fu;
    pitch &= 0x7Fu;
    const bool sustain_on = channels_[channel].sustain_pedal;
    for (auto& v : voices_) {
        if (v.active && v.channel == channel && v.pitch == pitch && v.held) {
            v.held = false;
            if (sustain_on) {
                v.sustained = true;
            } else {
                v.stage = EnvStage::Release;
            }
        }
    }
}

void PolySynth::control_change(uint8_t channel, uint8_t controller, uint8_t value) noexcept {
    channel &= 0x0Fu;
    auto& ch = channels_[channel];
    switch (controller) {
        case 7: // Channel Volume
            ch.volume = static_cast<float>(value & 0x7Fu) / 127.0f;
            break;
        case 10: // Pan
            ch.pan = (static_cast<float>(value & 0x7Fu) / 63.5f) - 1.0f;
            break;
        case 64: // Sustain Pedal
        {
            const bool down = (value >= 64);
            ch.sustain_pedal = down;
            if (!down) {
                for (auto& v : voices_) {
                    if (v.active && v.channel == channel && v.sustained) {
                        v.sustained = false;
                        v.stage = EnvStage::Release;
                    }
                }
            }
            break;
        }
        case 74: // Filter Brightness
            ch.cutoff_scale = 0.25f + (static_cast<float>(value & 0x7Fu) / 127.0f) * 1.75f;
            break;
        case 120: // All Sound Off
        case 123: // All Notes Off
            for (auto& v : voices_) {
                if (v.active && v.channel == channel) {
                    v.held = false;
                    v.sustained = false;
                    v.stage = EnvStage::Release;
                }
            }
            break;
        default:
            break;
    }
}

void PolySynth::pitch_bend(uint8_t channel, int16_t bend_signed_14bit) noexcept {
    channel &= 0x0Fu;
    const float norm = std::clamp(static_cast<float>(bend_signed_14bit) / 8192.0f, -1.0f, 1.0f);
    channels_[channel].pitch_bend_semitones = norm * 2.0f;
}

void PolySynth::all_notes_off() noexcept {
    for (auto& v : voices_) {
        v.active = false;
        v.held = false;
        v.sustained = false;
        v.env = 0.0f;
        v.stage = EnvStage::Idle;
    }
}

uint32_t PolySynth::active_voice_count() const noexcept {
    uint32_t count = 0;
    for (const auto& v : voices_) {
        if (v.active) {
            ++count;
        }
    }
    return count;
}

void PolySynth::render_stereo_add(float* out_interleaved_stereo, size_t frame_count) noexcept {
    if (!out_interleaved_stereo || frame_count == 0) {
        return;
    }

    const float sr = static_cast<float>(sample_rate_);
    const uint32_t wf = waveform_.load(std::memory_order_relaxed);
    const float attack_step = 1.0f / std::max(1.0f, attack_sec_.load(std::memory_order_relaxed) * sr);
    const float sustain = sustain_level_.load(std::memory_order_relaxed);
    const float decay_step = (1.0f - sustain) / std::max(1.0f, decay_sec_.load(std::memory_order_relaxed) * sr);
    const float release_step = 1.0f / std::max(1.0f, release_sec_.load(std::memory_order_relaxed) * sr);
    const float base_cutoff = filter_cutoff_hz_.load(std::memory_order_relaxed);
    const float res = filter_resonance_.load(std::memory_order_relaxed);
    const float q_damp = std::clamp(1.0f - res, 0.08f, 1.0f);
    const float master = master_gain_.load(std::memory_order_relaxed);

    for (auto& v : voices_) {
        if (!v.active) {
            continue;
        }
        const auto& ch = channels_[v.channel];
        const double freq = midi_note_to_freq(static_cast<double>(v.pitch) + static_cast<double>(ch.pitch_bend_semitones));
        const double phase_inc = std::clamp(freq / static_cast<double>(sample_rate_), 0.0, 0.45);

        const float cutoff = std::clamp(base_cutoff * ch.cutoff_scale, 80.0f, sr * 0.42f);
        const float svf_f = std::min(1.5f, 2.0f * std::sin(std::numbers::pi_v<float> * cutoff / sr));

        const float angle = (std::clamp(ch.pan, -1.0f, 1.0f) + 1.0f) * 0.25f * std::numbers::pi_v<float>;
        const float gain_l = std::cos(angle) * v.velocity * ch.volume * master;
        const float gain_r = std::sin(angle) * v.velocity * ch.volume * master;

        for (size_t i = 0; i < frame_count; ++i) {
            switch (v.stage) {
                case EnvStage::Attack:
                    v.env += attack_step;
                    if (v.env >= 1.0f) {
                        v.env = 1.0f;
                        v.stage = EnvStage::Decay;
                    }
                    break;
                case EnvStage::Decay:
                    v.env -= decay_step;
                    if (v.env <= sustain) {
                        v.env = sustain;
                        v.stage = EnvStage::Sustain;
                    }
                    break;
                case EnvStage::Sustain:
                    break;
                case EnvStage::Release:
                    v.env -= release_step * std::max(0.15f, v.env + 0.05f);
                    if (v.env <= 1e-4f) {
                        v.env = 0.0f;
                        v.active = false;
                        v.stage = EnvStage::Idle;
                    }
                    break;
                case EnvStage::Idle:
                    v.active = false;
                    break;
            }
            if (!v.active) {
                break;
            }

            float osc = 0.0f;
            const double p = v.phase;
            switch (wf) {
                case NLE_MIDI_OSC_SINE:
                    osc = static_cast<float>(std::sin(kTwoPi * p));
                    break;
                case NLE_MIDI_OSC_SAW:
                    osc = static_cast<float>(2.0 * p - 1.0 - poly_blep(p, phase_inc));
                    break;
                case NLE_MIDI_OSC_SQUARE:
                {
                    double sq = (p < 0.5) ? 1.0 : -1.0;
                    sq += poly_blep(p, phase_inc);
                    double p2 = p + 0.5;
                    if (p2 >= 1.0) {
                        p2 -= 1.0;
                    }
                    sq -= poly_blep(p2, phase_inc);
                    osc = static_cast<float>(sq);
                    break;
                }
                case NLE_MIDI_OSC_TRIANGLE:
                default:
                    osc = static_cast<float>(1.0 - 4.0 * std::abs(p - 0.5));
                    break;
            }

            v.phase += phase_inc;
            if (v.phase >= 1.0) {
                v.phase -= 1.0;
            }

            // Chamberlin SVF low-pass
            const float hp = osc - v.svf_low - q_damp * v.svf_band;
            v.svf_band += svf_f * hp;
            v.svf_low += svf_f * v.svf_band;

            const float sample = v.svf_low * v.env;
            out_interleaved_stereo[i * 2 + 0] += sample * gain_l;
            out_interleaved_stereo[i * 2 + 1] += sample * gain_r;
        }
    }
}

// ==================== Metronome ====================

void Metronome::set_config(bool enabled, double bpm, uint32_t numerator, float gain) noexcept {
    enabled_.store(enabled, std::memory_order_relaxed);
    if (std::isfinite(bpm) && bpm >= 20.0 && bpm <= 400.0) {
        bpm_.store(bpm, std::memory_order_relaxed);
    }
    numerator_.store(numerator == 0 ? 4 : numerator, std::memory_order_relaxed);
    if (std::isfinite(gain)) {
        gain_.store(std::clamp(gain, 0.0f, 1.0f), std::memory_order_relaxed);
    }
}

void Metronome::set_transport_playing(bool playing) noexcept {
    playing_.store(playing, std::memory_order_relaxed);
}

void Metronome::reset() noexcept {
    last_beat_index_ = -1;
    click_samples_left_ = 0;
    click_phase_ = 0.0;
    click_amp_ = 0.0f;
}

void Metronome::render_stereo_add(
    float* out_interleaved_stereo,
    size_t frame_count,
    uint64_t block_start_sample
) noexcept {
    if (!out_interleaved_stereo || frame_count == 0) {
        return;
    }
    if (!enabled_.load(std::memory_order_relaxed) || !playing_.load(std::memory_order_relaxed)) {
        last_beat_index_ = -1;
        click_samples_left_ = 0;
        return;
    }

    const double bpm = bpm_.load(std::memory_order_relaxed);
    const uint32_t num = std::max<uint32_t>(1, numerator_.load(std::memory_order_relaxed));
    const float gain = gain_.load(std::memory_order_relaxed);
    const double samples_per_beat = (60.0 / bpm) * static_cast<double>(sample_rate_);
    const uint32_t click_len = std::max<uint32_t>(1, sample_rate_ / 35); // ~28ms crisp click

    for (size_t i = 0; i < frame_count; ++i) {
        const uint64_t s = block_start_sample + i;
        const int64_t beat_idx = static_cast<int64_t>(static_cast<double>(s) / samples_per_beat);
        if (beat_idx != last_beat_index_) {
            last_beat_index_ = beat_idx;
            const bool accent = (beat_idx % static_cast<int64_t>(num)) == 0;
            click_freq_hz_ = accent ? 1567.98 : 1046.50; // G6 / C6
            click_amp_ = accent ? gain : (gain * 0.65f);
            click_samples_left_ = click_len;
            click_phase_ = 0.0;
        }

        if (click_samples_left_ > 0) {
            const float env = static_cast<float>(click_samples_left_) / static_cast<float>(click_len);
            const float v = static_cast<float>(std::sin(click_phase_)) * env * env * click_amp_;
            click_phase_ += kTwoPi * click_freq_hz_ / static_cast<double>(sample_rate_);
            --click_samples_left_;
            out_interleaved_stereo[i * 2 + 0] += v;
            out_interleaved_stereo[i * 2 + 1] += v;
        }
    }
}

// ==================== MidiEngine ====================

MidiEngine::MidiEngine(uint32_t sample_rate)
    : sample_rate_(sample_rate == 0 ? 48000 : sample_rate),
      poly_synth_(sample_rate_),
      metronome_(sample_rate_) {}

MidiEngine::~MidiEngine() noexcept {
    close_input_device();
}

void MidiEngine::set_synth_mode(NleMidiSynthMode mode) noexcept {
    synth_mode_.store(static_cast<uint32_t>(mode), std::memory_order_release);
}

NleMidiSynthMode MidiEngine::synth_mode() const noexcept {
    return static_cast<NleMidiSynthMode>(synth_mode_.load(std::memory_order_acquire));
}

void MidiEngine::set_polysynth_params(const NlePolySynthParams& params) noexcept {
    poly_synth_.set_params(params);
}

void MidiEngine::get_polysynth_params(NlePolySynthParams& out_params) const noexcept {
    poly_synth_.get_params(out_params);
}

NleStatus MidiEngine::load_soundfont(const char* sf2_path_utf8) noexcept {
    // Pause SF2 playback during load to guarantee audio thread safety
    soundfont_ready_.store(false, std::memory_order_release);
    const NleStatus st = soundfont_.load_file(sf2_path_utf8, sample_rate_);
    if (st == NLE_OK) {
        soundfont_ready_.store(true, std::memory_order_release);
    }
    return st;
}

bool MidiEngine::is_soundfont_loaded() const noexcept {
    return soundfont_ready_.load(std::memory_order_acquire) && soundfont_.is_loaded();
}

void MidiEngine::set_soundfont_preset(uint8_t channel, uint32_t preset_index) noexcept {
    if (soundfont_ready_.load(std::memory_order_acquire)) {
        soundfont_.set_channel_preset(channel, preset_index);
    }
}

void MidiEngine::set_metronome(bool enabled, double bpm, uint32_t numerator, float gain) noexcept {
    metronome_.set_config(enabled, bpm, numerator, gain);
}

void MidiEngine::set_transport_playing(bool playing) noexcept {
    metronome_.set_transport_playing(playing);
}

bool MidiEngine::enqueue_realtime_event(const NleMidiRealtimeEvent& ev) noexcept {
    return live_queue_.push(ev);
}

bool MidiEngine::enqueue_note_on(uint8_t channel, uint8_t pitch, uint8_t velocity) noexcept {
    NleMidiRealtimeEvent ev{};
    ev.sample_offset = 0;
    ev.status = static_cast<uint8_t>(0x90u | (channel & 0x0Fu));
    ev.data1 = pitch & 0x7Fu;
    ev.data2 = velocity & 0x7Fu;
    return live_queue_.push(ev);
}

bool MidiEngine::enqueue_note_off(uint8_t channel, uint8_t pitch) noexcept {
    NleMidiRealtimeEvent ev{};
    ev.sample_offset = 0;
    ev.status = static_cast<uint8_t>(0x80u | (channel & 0x0Fu));
    ev.data1 = pitch & 0x7Fu;
    ev.data2 = 0;
    return live_queue_.push(ev);
}

bool MidiEngine::enqueue_all_notes_off() noexcept {
    bool ok = true;
    for (uint8_t ch = 0; ch < 16; ++ch) {
        NleMidiRealtimeEvent ev{};
        ev.status = static_cast<uint8_t>(0xB0u | ch);
        ev.data1 = 123;
        ev.data2 = 0;
        ok = live_queue_.push(ev) && ok;
    }
    return ok;
}

size_t MidiEngine::poll_recorded_events(NleMidiRealtimeEvent* out_events, size_t max_events) noexcept {
    if (!out_events || max_events == 0) {
        return 0;
    }
    size_t count = 0;
    NleMidiRealtimeEvent ev{};
    while (count < max_events && record_queue_.pop(ev)) {
        out_events[count++] = ev;
    }
    return count;
}

void MidiEngine::on_hardware_midi_message(uint8_t status, uint8_t data1, uint8_t data2) noexcept {
    NleMidiRealtimeEvent ev{};
    ev.sample_offset = 0;
    ev.status = status;
    ev.data1 = data1;
    ev.data2 = data2;
    (void)live_queue_.push(ev);
    (void)record_queue_.push(ev);
}

void MidiEngine::dispatch_event_to_synths(const NleMidiRealtimeEvent& ev) noexcept {
    const uint8_t type = ev.status & 0xF0u;
    const uint8_t ch = ev.status & 0x0Fu;
    const bool use_sf2 = (synth_mode() == NLE_MIDI_SYNTH_SOUNDFONT) &&
                         soundfont_ready_.load(std::memory_order_acquire);

    if (type == 0x90u) {
        if (ev.data2 > 0) {
            if (use_sf2) {
                soundfont_.note_on(ch, ev.data1, static_cast<float>(ev.data2) / 127.0f);
            } else {
                poly_synth_.note_on(ch, ev.data1, ev.data2);
            }
        } else {
            if (use_sf2) {
                soundfont_.note_off(ch, ev.data1);
            } else {
                poly_synth_.note_off(ch, ev.data1);
            }
        }
    } else if (type == 0x80u) {
        if (use_sf2) {
            soundfont_.note_off(ch, ev.data1);
        } else {
            poly_synth_.note_off(ch, ev.data1);
        }
    } else if (type == 0xB0u) {
        if (use_sf2) {
            soundfont_.control_change(ch, ev.data1, ev.data2);
        }
        poly_synth_.control_change(ch, ev.data1, ev.data2);
    } else if (type == 0xE0u) {
        const int16_t bend = static_cast<int16_t>(
            ((static_cast<int>(ev.data2 & 0x7Fu) << 7) | static_cast<int>(ev.data1 & 0x7Fu)) - 8192
        );
        if (use_sf2) {
            soundfont_.pitch_bend(ch, bend);
        }
        poly_synth_.pitch_bend(ch, bend);
    }
}

void MidiEngine::render_realtime_add(
    float* out_interleaved_stereo,
    size_t frame_count,
    uint64_t block_start_sample
) noexcept {
    if (!out_interleaved_stereo || frame_count == 0) {
        return;
    }

    NleMidiRealtimeEvent ev{};
    while (live_queue_.pop(ev)) {
        dispatch_event_to_synths(ev);
    }

    const bool use_sf2 = (synth_mode() == NLE_MIDI_SYNTH_SOUNDFONT) &&
                         soundfont_ready_.load(std::memory_order_acquire);
    if (use_sf2) {
        soundfont_.render_stereo_add(out_interleaved_stereo, frame_count);
    } else {
        poly_synth_.render_stereo_add(out_interleaved_stereo, frame_count);
    }

    metronome_.render_stereo_add(out_interleaved_stereo, frame_count, block_start_sample);
}

// ==================== Hardware MIDI I/O ====================

NleStatus MidiEngine::list_input_devices(
    NleMidiDeviceInfo* out_devices,
    size_t max_devices,
    size_t& out_count
) {
    out_count = 0;
    if (!out_devices || max_devices == 0) {
        return NLE_ERR_INVALID_ARG;
    }
#if defined(_WIN32)
    const UINT num = midiInGetNumDevs();
    for (UINT i = 0; i < num && out_count < max_devices; ++i) {
        MIDIINCAPSA caps{};
        if (midiInGetDevCapsA(i, &caps, sizeof(caps)) == MMSYSERR_NOERROR) {
            out_devices[out_count].device_index = i;
            copy_cstr(out_devices[out_count].name, sizeof(out_devices[out_count].name), caps.szPname);
            ++out_count;
        }
    }
    return NLE_OK;
#else
    // CoreMIDI / ALSA enumeration hook (safe 0-device fallback on headless hosts)
    return NLE_OK;
#endif
}

NleStatus MidiEngine::open_input_device(uint32_t device_index) {
    std::lock_guard<std::mutex> lock(hw_mutex_);
    if (hw_midi_in_handle_) {
        close_input_device_locked();
    }
#if defined(_WIN32)
    if (device_index >= midiInGetNumDevs()) {
        return NLE_ERR_INVALID_ARG;
    }
    HMIDIIN handle = nullptr;
    const MMRESULT rc = midiInOpen(
        &handle,
        device_index,
        reinterpret_cast<DWORD_PTR>(&winmm_midi_in_proc),
        reinterpret_cast<DWORD_PTR>(this),
        CALLBACK_FUNCTION
    );
    if (rc != MMSYSERR_NOERROR || !handle) {
        return NLE_ERR_IO;
    }
    if (midiInStart(handle) != MMSYSERR_NOERROR) {
        midiInClose(handle);
        return NLE_ERR_IO;
    }
    hw_midi_in_handle_ = static_cast<void*>(handle);
    hw_input_open_.store(true, std::memory_order_release);
    return NLE_OK;
#else
    (void)device_index;
    return NLE_ERR_UNSUPPORTED;
#endif
}

void MidiEngine::close_input_device() noexcept {
    std::lock_guard<std::mutex> lock(hw_mutex_);
    close_input_device_locked();
}

void MidiEngine::close_input_device_locked() noexcept {
    hw_input_open_.store(false, std::memory_order_release);
#if defined(_WIN32)
    if (hw_midi_in_handle_) {
        auto* handle = static_cast<HMIDIIN>(hw_midi_in_handle_);
        midiInStop(handle);
        midiInReset(handle);
        midiInClose(handle);
        hw_midi_in_handle_ = nullptr;
    }
#else
    hw_midi_in_handle_ = nullptr;
#endif
}

// ==================== SMF (.mid) Format 0 / Format 1 ====================

NleStatus MidiEngine::parse_smf_bytes(const uint8_t* data, size_t len, SmfDocument& out_doc) {
    out_doc = SmfDocument{};
    if (!data || len < 14) {
        return NLE_ERR_PARSE;
    }
    if (std::memcmp(data, "MThd", 4) != 0) {
        return NLE_ERR_PARSE;
    }
    const uint32_t hdr_len = read_be32(data + 4);
    if (hdr_len < 6 || 8 + hdr_len > len) {
        return NLE_ERR_PARSE;
    }
    const uint16_t format = read_be16(data + 8);
    const uint16_t num_tracks = read_be16(data + 10);
    const uint16_t division = read_be16(data + 12);
    if ((format != 0 && format != 1) || (division & 0x8000u) != 0 || division == 0) {
        return NLE_ERR_UNSUPPORTED;
    }

    const double tick_scale = static_cast<double>(eval::kMidiPpq) / static_cast<double>(division);
    auto scale_tick = [tick_scale](uint64_t raw_tick) -> int64_t {
        return static_cast<int64_t>(std::llround(static_cast<double>(raw_tick) * tick_scale));
    };

    size_t pos = 8 + hdr_len;
    int64_t max_tick = 0;

    for (uint16_t trk = 0; trk < num_tracks && pos + 8 <= len; ++trk) {
        if (std::memcmp(data + pos, "MTrk", 4) != 0) {
            return NLE_ERR_PARSE;
        }
        const uint32_t trk_len = read_be32(data + pos + 4);
        pos += 8;
        if (pos + trk_len > len) {
            return NLE_ERR_PARSE;
        }
        const size_t trk_end = pos + trk_len;

        uint64_t abs_raw_tick = 0;
        uint8_t running_status = 0;

        struct ActiveNote {
            bool active = false;
            int64_t start_tick = 0;
            uint8_t velocity = 100;
        };
        std::array<std::array<ActiveNote, 128>, 16> active_notes{};

        while (pos < trk_end) {
            uint32_t delta = 0;
            if (!read_vlq(data, trk_end, pos, delta)) {
                return NLE_ERR_PARSE;
            }
            abs_raw_tick += delta;
            if (pos >= trk_end) {
                break;
            }

            uint8_t status = data[pos];
            if ((status & 0x80u) != 0) {
                ++pos;
                if (status < 0xF0u) {
                    running_status = status;
                }
            } else {
                if (running_status == 0) {
                    return NLE_ERR_PARSE;
                }
                status = running_status;
            }

            const int64_t scaled_tick = scale_tick(abs_raw_tick);
            max_tick = std::max(max_tick, scaled_tick);

            if (status == 0xFFu) {
                if (pos >= trk_end) {
                    return NLE_ERR_PARSE;
                }
                const uint8_t meta_type = data[pos++];
                uint32_t meta_len = 0;
                if (!read_vlq(data, trk_end, pos, meta_len) || pos + meta_len > trk_end) {
                    return NLE_ERR_PARSE;
                }
                if (meta_type == 0x51u && meta_len == 3) {
                    const uint32_t usec_per_q =
                        (static_cast<uint32_t>(data[pos]) << 16) |
                        (static_cast<uint32_t>(data[pos + 1]) << 8) |
                        static_cast<uint32_t>(data[pos + 2]);
                    if (usec_per_q > 0) {
                        NleTempoChange tc{};
                        tc.tick = scaled_tick;
                        tc.bpm = 60'000'000.0 / static_cast<double>(usec_per_q);
                        tc.numerator = 4;
                        tc.denominator = 4;
                        out_doc.tempo_changes.push_back(tc);
                    }
                } else if (meta_type == 0x58u && meta_len >= 2) {
                    NleTempoChange tc{};
                    tc.tick = scaled_tick;
                    tc.bpm = out_doc.tempo_changes.empty() ? 120.0 : out_doc.tempo_changes.back().bpm;
                    tc.numerator = std::max<uint32_t>(1, data[pos]);
                    const uint32_t den_pow = std::min<uint32_t>(data[pos + 1], 6);
                    tc.denominator = 1u << den_pow;
                    out_doc.tempo_changes.push_back(tc);
                }
                pos += meta_len;
                if (meta_type == 0x2Fu) {
                    break;
                }
            } else if (status == 0xF0u || status == 0xF7u) {
                uint32_t sysex_len = 0;
                if (!read_vlq(data, trk_end, pos, sysex_len) || pos + sysex_len > trk_end) {
                    return NLE_ERR_PARSE;
                }
                pos += sysex_len;
            } else {
                const uint8_t type = status & 0xF0u;
                const uint8_t ch = status & 0x0Fu;
                if (type == 0xC0u || type == 0xD0u) {
                    if (pos + 1 > trk_end) {
                        return NLE_ERR_PARSE;
                    }
                    pos += 1;
                } else {
                    if (pos + 2 > trk_end) {
                        return NLE_ERR_PARSE;
                    }
                    const uint8_t d1 = data[pos++] & 0x7Fu;
                    const uint8_t d2 = data[pos++] & 0x7Fu;
                    if (type == 0x90u && d2 > 0) {
                        auto& slot = active_notes[ch][d1];
                        if (slot.active) {
                            const int64_t dur = std::max<int64_t>(1, scaled_tick - slot.start_tick);
                            out_doc.notes.push_back(NleMidiNote{slot.start_tick, dur, d1, slot.velocity, ch, 0});
                        }
                        slot.active = true;
                        slot.start_tick = scaled_tick;
                        slot.velocity = d2;
                    } else if (type == 0x80u || (type == 0x90u && d2 == 0)) {
                        auto& slot = active_notes[ch][d1];
                        if (slot.active) {
                            const int64_t dur = std::max<int64_t>(1, scaled_tick - slot.start_tick);
                            out_doc.notes.push_back(NleMidiNote{slot.start_tick, dur, d1, slot.velocity, ch, 0});
                            slot.active = false;
                        }
                    } else if (type == 0xB0u) {
                        out_doc.cc_events.push_back(NleMidiCcEvent{scaled_tick, d1, d2, ch, 0});
                    } else if (type == 0xE0u) {
                        const int16_t bend = static_cast<int16_t>(
                            ((static_cast<int>(d2) << 7) | static_cast<int>(d1)) - 8192
                        );
                        out_doc.pitch_bends.push_back(NleMidiPitchBendEvent{scaled_tick, bend, ch, 0});
                    }
                }
            }
        }

        // Flush any unclosed notes at track end
        for (uint8_t ch = 0; ch < 16; ++ch) {
            for (uint8_t p = 0; p < 128; ++p) {
                const auto& slot = active_notes[ch][p];
                if (slot.active) {
                    const int64_t dur = std::max<int64_t>(eval::kMidiPpq / 4, max_tick - slot.start_tick);
                    out_doc.notes.push_back(NleMidiNote{slot.start_tick, dur, p, slot.velocity, ch, 0});
                }
            }
        }

        pos = trk_end;
    }

    std::sort(out_doc.notes.begin(), out_doc.notes.end(), [](const NleMidiNote& a, const NleMidiNote& b) {
        if (a.start_tick != b.start_tick) {
            return a.start_tick < b.start_tick;
        }
        return a.pitch < b.pitch;
    });
    std::sort(out_doc.cc_events.begin(), out_doc.cc_events.end(), [](const NleMidiCcEvent& a, const NleMidiCcEvent& b) {
        return a.tick < b.tick;
    });
    std::sort(out_doc.pitch_bends.begin(), out_doc.pitch_bends.end(), [](const NleMidiPitchBendEvent& a, const NleMidiPitchBendEvent& b) {
        return a.tick < b.tick;
    });

    if (out_doc.tempo_changes.empty()) {
        out_doc.tempo_changes.push_back(NleTempoChange{0, 120.0, 4, 4});
    }
    for (const auto& n : out_doc.notes) {
        max_tick = std::max(max_tick, n.start_tick + n.duration_tick);
    }
    out_doc.duration_ticks = max_tick;
    return NLE_OK;
}

NleStatus MidiEngine::parse_smf_file(const char* path_utf8, SmfDocument& out_doc) {
    if (!path_utf8 || path_utf8[0] == '\0') {
        return NLE_ERR_INVALID_ARG;
    }
    std::ifstream in(path_utf8, std::ios::binary | std::ios::ate);
    if (!in.is_open()) {
        return NLE_ERR_IO;
    }
    const std::streamoff sz = in.tellg();
    if (sz <= 0 || sz > 64 * 1024 * 1024) {
        return NLE_ERR_PARSE;
    }
    std::vector<uint8_t> bytes(static_cast<size_t>(sz));
    in.seekg(0, std::ios::beg);
    in.read(reinterpret_cast<char*>(bytes.data()), sz);
    if (!in) {
        return NLE_ERR_IO;
    }
    return parse_smf_bytes(bytes.data(), bytes.size(), out_doc);
}

NleStatus MidiEngine::export_smf_bytes(const SmfDocument& doc, std::vector<uint8_t>& out_bytes) {
    out_bytes.clear();

    // Header chunk: Format 1, 2 tracks (conductor + performance), 960 PPQ
    out_bytes.insert(out_bytes.end(), {'M', 'T', 'h', 'd'});
    write_be32(out_bytes, 6);
    write_be16(out_bytes, 1);
    write_be16(out_bytes, 2);
    write_be16(out_bytes, static_cast<uint16_t>(eval::kMidiPpq));

    // Track 0: Tempo & Time Signature conductor track
    std::vector<uint8_t> t0;
    std::vector<NleTempoChange> tempos = doc.tempo_changes;
    if (tempos.empty()) {
        tempos.push_back(NleTempoChange{0, 120.0, 4, 4});
    }
    std::sort(tempos.begin(), tempos.end(), [](const NleTempoChange& a, const NleTempoChange& b) {
        return a.tick < b.tick;
    });
    int64_t prev_tick = 0;
    for (const auto& tc : tempos) {
        const int64_t tick = std::max<int64_t>(prev_tick, tc.tick);
        const uint32_t delta = static_cast<uint32_t>(tick - prev_tick);
        prev_tick = tick;

        // Meta Time Signature
        write_vlq(t0, delta);
        t0.push_back(0xFFu);
        t0.push_back(0x58u);
        t0.push_back(4);
        t0.push_back(static_cast<uint8_t>(std::clamp<uint32_t>(tc.numerator, 1, 32)));
        uint8_t den_pow = 2;
        uint32_t d = tc.denominator == 0 ? 4 : tc.denominator;
        den_pow = 0;
        while ((1u << den_pow) < d && den_pow < 6) {
            ++den_pow;
        }
        t0.push_back(den_pow);
        t0.push_back(24);
        t0.push_back(8);

        // Meta Tempo
        write_vlq(t0, 0);
        const double bpm = std::clamp(std::isfinite(tc.bpm) ? tc.bpm : 120.0, 20.0, 400.0);
        const uint32_t usec = static_cast<uint32_t>(std::llround(60'000'000.0 / bpm));
        t0.push_back(0xFFu);
        t0.push_back(0x51u);
        t0.push_back(3);
        t0.push_back(static_cast<uint8_t>((usec >> 16) & 0xFFu));
        t0.push_back(static_cast<uint8_t>((usec >> 8) & 0xFFu));
        t0.push_back(static_cast<uint8_t>(usec & 0xFFu));
    }
    // End of track 0
    write_vlq(t0, 0);
    t0.insert(t0.end(), {0xFFu, 0x2Fu, 0x00u});

    out_bytes.insert(out_bytes.end(), {'M', 'T', 'r', 'k'});
    write_be32(out_bytes, static_cast<uint32_t>(t0.size()));
    out_bytes.insert(out_bytes.end(), t0.begin(), t0.end());

    // Track 1: Notes + CC + Pitch Bend
    struct RawMsg {
        int64_t tick = 0;
        uint8_t order = 0; // 0=note_off, 1=cc/bend, 2=note_on
        uint8_t status = 0;
        uint8_t d1 = 0;
        uint8_t d2 = 0;
    };
    std::vector<RawMsg> msgs;
    msgs.reserve(doc.notes.size() * 2 + doc.cc_events.size() + doc.pitch_bends.size());

    for (const auto& n : doc.notes) {
        const int64_t st = std::max<int64_t>(0, n.start_tick);
        const int64_t dur = std::max<int64_t>(1, n.duration_tick);
        const uint8_t ch = n.channel & 0x0Fu;
        msgs.push_back(RawMsg{st, 2, static_cast<uint8_t>(0x90u | ch), static_cast<uint8_t>(n.pitch & 0x7Fu),
                              static_cast<uint8_t>(std::clamp<uint8_t>(n.velocity, 1, 127))});
        msgs.push_back(RawMsg{st + dur, 0, static_cast<uint8_t>(0x80u | ch), static_cast<uint8_t>(n.pitch & 0x7Fu), 0});
    }
    for (const auto& cc : doc.cc_events) {
        msgs.push_back(RawMsg{std::max<int64_t>(0, cc.tick), 1, static_cast<uint8_t>(0xB0u | (cc.channel & 0x0Fu)),
                              static_cast<uint8_t>(cc.controller & 0x7Fu), static_cast<uint8_t>(cc.value & 0x7Fu)});
    }
    for (const auto& pb : doc.pitch_bends) {
        const int val = std::clamp<int>(static_cast<int>(pb.value) + 8192, 0, 16383);
        msgs.push_back(RawMsg{std::max<int64_t>(0, pb.tick), 1, static_cast<uint8_t>(0xE0u | (pb.channel & 0x0Fu)),
                              static_cast<uint8_t>(val & 0x7Fu), static_cast<uint8_t>((val >> 7) & 0x7Fu)});
    }

    std::sort(msgs.begin(), msgs.end(), [](const RawMsg& a, const RawMsg& b) {
        if (a.tick != b.tick) {
            return a.tick < b.tick;
        }
        return a.order < b.order;
    });

    std::vector<uint8_t> t1;
    prev_tick = 0;
    for (const auto& m : msgs) {
        const uint32_t delta = static_cast<uint32_t>(std::max<int64_t>(0, m.tick - prev_tick));
        prev_tick = m.tick;
        write_vlq(t1, delta);
        t1.push_back(m.status);
        t1.push_back(m.d1);
        t1.push_back(m.d2);
    }
    write_vlq(t1, 0);
    t1.insert(t1.end(), {0xFFu, 0x2Fu, 0x00u});

    out_bytes.insert(out_bytes.end(), {'M', 'T', 'r', 'k'});
    write_be32(out_bytes, static_cast<uint32_t>(t1.size()));
    out_bytes.insert(out_bytes.end(), t1.begin(), t1.end());
    return NLE_OK;
}

NleStatus MidiEngine::export_smf_file(const char* path_utf8, const SmfDocument& doc) {
    if (!path_utf8 || path_utf8[0] == '\0') {
        return NLE_ERR_INVALID_ARG;
    }
    std::vector<uint8_t> bytes;
    const NleStatus st = export_smf_bytes(doc, bytes);
    if (st != NLE_OK) {
        return st;
    }
    std::ofstream out(path_utf8, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) {
        return NLE_ERR_IO;
    }
    out.write(reinterpret_cast<const char*>(bytes.data()), static_cast<std::streamsize>(bytes.size()));
    return out.good() ? NLE_OK : NLE_ERR_IO;
}

// ==================== Quantize & Offline Bounce ====================

NleStatus MidiEngine::quantize_notes(
    NleMidiNote* notes,
    size_t note_count,
    int64_t grid_ticks,
    float strength
) noexcept {
    if ((!notes && note_count > 0) || grid_ticks <= 0 || !std::isfinite(strength)) {
        return NLE_ERR_INVALID_ARG;
    }
    const double s = std::clamp(static_cast<double>(strength), 0.0, 1.0);
    const double g = static_cast<double>(grid_ticks);
    for (size_t i = 0; i < note_count; ++i) {
        const double orig = static_cast<double>(std::max<int64_t>(0, notes[i].start_tick));
        const double snapped = std::round(orig / g) * g;
        notes[i].start_tick = std::max<int64_t>(0, static_cast<int64_t>(std::llround(orig + (snapped - orig) * s)));
    }
    return NLE_OK;
}

NleStatus MidiEngine::render_clip_pcm(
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
) {
    if (!out_interleaved_stereo || frame_count == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    std::memset(out_interleaved_stereo, 0, frame_count * 2 * sizeof(float));

    eval::TempoMap tempo_map(tempo_changes, tempo_count);

    struct TimedEvent {
        size_t sample = 0;
        uint8_t order = 0;
        NleMidiRealtimeEvent ev{};
    };
    std::vector<TimedEvent> events;
    events.reserve(note_count * 2 + cc_count + bend_count);

    if (notes) {
        for (size_t i = 0; i < note_count; ++i) {
            const auto& n = notes[i];
            const int64_t s_on = tempo_map.midi_tick_to_sample(n.start_tick, sample_rate_);
            const int64_t s_off = tempo_map.midi_tick_to_sample(n.start_tick + std::max<int64_t>(1, n.duration_tick), sample_rate_);
            const uint8_t ch = n.channel & 0x0Fu;
            if (s_on >= 0 && static_cast<size_t>(s_on) < frame_count) {
                events.push_back(TimedEvent{
                    static_cast<size_t>(s_on),
                    2,
                    NleMidiRealtimeEvent{0, static_cast<uint8_t>(0x90u | ch), static_cast<uint8_t>(n.pitch & 0x7Fu), n.velocity, 0}
                });
            }
            if (s_off >= 0 && static_cast<size_t>(s_off) < frame_count) {
                events.push_back(TimedEvent{
                    static_cast<size_t>(s_off),
                    0,
                    NleMidiRealtimeEvent{0, static_cast<uint8_t>(0x80u | ch), static_cast<uint8_t>(n.pitch & 0x7Fu), 0, 0}
                });
            }
        }
    }
    if (cc_events) {
        for (size_t i = 0; i < cc_count; ++i) {
            const auto& cc = cc_events[i];
            const int64_t s = tempo_map.midi_tick_to_sample(cc.tick, sample_rate_);
            if (s >= 0 && static_cast<size_t>(s) < frame_count) {
                events.push_back(TimedEvent{
                    static_cast<size_t>(s),
                    1,
                    NleMidiRealtimeEvent{0, static_cast<uint8_t>(0xB0u | (cc.channel & 0x0Fu)),
                                         static_cast<uint8_t>(cc.controller & 0x7Fu),
                                         static_cast<uint8_t>(cc.value & 0x7Fu), 0}
                });
            }
        }
    }
    if (bend_events) {
        for (size_t i = 0; i < bend_count; ++i) {
            const auto& pb = bend_events[i];
            const int64_t s = tempo_map.midi_tick_to_sample(pb.tick, sample_rate_);
            if (s >= 0 && static_cast<size_t>(s) < frame_count) {
                const int val = std::clamp<int>(static_cast<int>(pb.value) + 8192, 0, 16383);
                events.push_back(TimedEvent{
                    static_cast<size_t>(s),
                    1,
                    NleMidiRealtimeEvent{0, static_cast<uint8_t>(0xE0u | (pb.channel & 0x0Fu)),
                                         static_cast<uint8_t>(val & 0x7Fu),
                                         static_cast<uint8_t>((val >> 7) & 0x7Fu), 0}
                });
            }
        }
    }

    std::sort(events.begin(), events.end(), [](const TimedEvent& a, const TimedEvent& b) {
        if (a.sample != b.sample) {
            return a.sample < b.sample;
        }
        return a.order < b.order;
    });

    // Option A: Route to VSTi plugin with sample-accurate events
    if (synth_mode() == NLE_MIDI_SYNTH_VSTI && vsti_optional) {
        constexpr size_t kBlock = 256;
        size_t ev_idx = 0;
        std::vector<NleMidiRealtimeEvent> block_evs;
        block_evs.reserve(64);
        for (size_t offset = 0; offset < frame_count; offset += kBlock) {
            const size_t n = std::min(kBlock, frame_count - offset);
            block_evs.clear();
            while (ev_idx < events.size() && events[ev_idx].sample < offset + n) {
                NleMidiRealtimeEvent ev = events[ev_idx].ev;
                ev.sample_offset = static_cast<uint32_t>(events[ev_idx].sample - offset);
                block_evs.push_back(ev);
                ++ev_idx;
            }
            const NleStatus st = vsti_optional->process_midi_stereo(
                block_evs.empty() ? nullptr : block_evs.data(),
                block_evs.size(),
                out_interleaved_stereo + offset * 2,
                n,
                sample_rate_
            );
            if (st != NLE_OK) {
                return st;
            }
        }
        return NLE_OK;
    }

    // Option B: Isolated offline PolySynth (preserving live synth voices) or SoundFont
    PolySynth offline_poly(sample_rate_);
    NlePolySynthParams params{};
    poly_synth_.get_params(params);
    offline_poly.set_params(params);

    const bool use_sf2 = (synth_mode() == NLE_MIDI_SYNTH_SOUNDFONT) && is_soundfont_loaded();
    if (use_sf2) {
        soundfont_.all_notes_off();
    }

    size_t cursor = 0;
    for (const auto& te : events) {
        if (te.sample > cursor) {
            const size_t span = te.sample - cursor;
            if (use_sf2) {
                soundfont_.render_stereo_add(out_interleaved_stereo + cursor * 2, span);
            } else {
                offline_poly.render_stereo_add(out_interleaved_stereo + cursor * 2, span);
            }
            cursor = te.sample;
        }
        const uint8_t type = te.ev.status & 0xF0u;
        const uint8_t ch = te.ev.status & 0x0Fu;
        if (type == 0x90u && te.ev.data2 > 0) {
            if (use_sf2) {
                soundfont_.note_on(ch, te.ev.data1, static_cast<float>(te.ev.data2) / 127.0f);
            } else {
                offline_poly.note_on(ch, te.ev.data1, te.ev.data2);
            }
        } else if (type == 0x80u || (type == 0x90u && te.ev.data2 == 0)) {
            if (use_sf2) {
                soundfont_.note_off(ch, te.ev.data1);
            } else {
                offline_poly.note_off(ch, te.ev.data1);
            }
        } else if (type == 0xB0u) {
            if (use_sf2) {
                soundfont_.control_change(ch, te.ev.data1, te.ev.data2);
            } else {
                offline_poly.control_change(ch, te.ev.data1, te.ev.data2);
            }
        } else if (type == 0xE0u) {
            const int16_t bend = static_cast<int16_t>(
                ((static_cast<int>(te.ev.data2) << 7) | static_cast<int>(te.ev.data1)) - 8192
            );
            if (use_sf2) {
                soundfont_.pitch_bend(ch, bend);
            } else {
                offline_poly.pitch_bend(ch, bend);
            }
        }
    }

    if (cursor < frame_count) {
        const size_t span = frame_count - cursor;
        if (use_sf2) {
            soundfont_.render_stereo_add(out_interleaved_stereo + cursor * 2, span);
        } else {
            offline_poly.render_stereo_add(out_interleaved_stereo + cursor * 2, span);
        }
    }
    if (use_sf2) {
        soundfont_.all_notes_off();
    }

    // Soft-clip output safety
    for (size_t i = 0; i < frame_count * 2; ++i) {
        const float x = out_interleaved_stereo[i];
        if (std::abs(x) > 0.98f) {
            out_interleaved_stereo[i] = std::tanh(x);
        }
    }
    return NLE_OK;
}

NleStatus MidiEngine::bounce_clip_to_wav(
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
) {
    if (!output_wav_path_utf8 || output_wav_path_utf8[0] == '\0' || frame_count == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    std::vector<float> pcm(frame_count * 2, 0.0f);
    const NleStatus st = render_clip_pcm(
        notes, note_count,
        cc_events, cc_count,
        bend_events, bend_count,
        tempo_changes, tempo_count,
        vsti_optional,
        pcm.data(),
        frame_count
    );
    if (st != NLE_OK) {
        return st;
    }

    const uint16_t channels = 2;
    const uint16_t bits_per_sample = 16;
    const uint32_t data_bytes = static_cast<uint32_t>(frame_count * channels * (bits_per_sample / 8));

    std::vector<uint8_t> wav;
    wav.reserve(44 + data_bytes);
    wav.insert(wav.end(), {'R', 'I', 'F', 'F'});
    write_le32(wav, 36 + data_bytes);
    wav.insert(wav.end(), {'W', 'A', 'V', 'E'});
    wav.insert(wav.end(), {'f', 'm', 't', ' '});
    write_le32(wav, 16);
    write_le16(wav, 1); // PCM
    write_le16(wav, channels);
    write_le32(wav, sample_rate_);
    write_le32(wav, sample_rate_ * channels * (bits_per_sample / 8));
    write_le16(wav, static_cast<uint16_t>(channels * (bits_per_sample / 8)));
    write_le16(wav, bits_per_sample);
    wav.insert(wav.end(), {'d', 'a', 't', 'a'});
    write_le32(wav, data_bytes);

    for (float sample : pcm) {
        const float clamped = std::clamp(sample, -1.0f, 1.0f);
        const auto s16 = static_cast<int16_t>(std::lrint(clamped * 32767.0f));
        write_le16(wav, static_cast<uint16_t>(s16));
    }

    std::ofstream out(output_wav_path_utf8, std::ios::binary | std::ios::trunc);
    if (!out.is_open()) {
        return NLE_ERR_IO;
    }
    out.write(reinterpret_cast<const char*>(wav.data()), static_cast<std::streamsize>(wav.size()));
    return out.good() ? NLE_OK : NLE_ERR_IO;
}

} // namespace nle::midi
