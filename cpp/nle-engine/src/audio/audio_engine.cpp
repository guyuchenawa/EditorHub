#include "audio/audio_engine.hpp"
#include "midi/midi_engine.hpp"

#include <algorithm>
#include <cmath>
#include <cstring>

namespace nle::audio {

namespace {

constexpr float kPi = 3.14159265358979323846f;

size_t next_power_of_two(size_t v) noexcept {
    if (v < 64) {
        return 64;
    }
    --v;
    v |= v >> 1;
    v |= v >> 2;
    v |= v >> 4;
    v |= v >> 8;
    v |= v >> 16;
    if constexpr (sizeof(size_t) >= 8) {
        v |= v >> 32;
    }
    return v + 1;
}

inline float db_to_linear(float db) noexcept {
    if (db <= -95.9f) {
        return 0.0f;
    }
    return std::pow(10.0f, db / 20.0f);
}

inline float apply_soft_limiter(float sample, float ceiling) noexcept {
    const float abs_s = std::fabs(sample);
    if (abs_s <= ceiling) {
        return sample;
    }
    const float sign = (sample >= 0.0f) ? 1.0f : -1.0f;
    const float excess = abs_s - ceiling;
    const float compressed = ceiling * (1.0f - (0.05f / (1.0f + excess * 20.0f)));
    return sign * std::min(ceiling, compressed);
}

inline float process_biquad(float x, const BiquadCoeffs& c, BiquadState& st) noexcept {
    const float y = c.b0 * x + st.z1;
    st.z1 = c.b1 * x - c.a1 * y + st.z2;
    st.z2 = c.b2 * x - c.a2 * y;
    return y;
}

BiquadCoeffs make_low_shelf(float fs, float f0, float gain_db) noexcept {
    if (std::fabs(gain_db) < 0.05f) {
        return BiquadCoeffs{};
    }
    const float a = std::pow(10.0f, gain_db / 40.0f);
    const float w0 = 2.0f * kPi * std::clamp(f0, 20.0f, fs * 0.45f) / fs;
    const float cos_w = std::cos(w0);
    const float sin_w = std::sin(w0);
    const float alpha = sin_w * 0.70710678f;
    const float two_sqrt_a_alpha = 2.0f * std::sqrt(a) * alpha;

    const float b0 = a * ((a + 1.0f) - (a - 1.0f) * cos_w + two_sqrt_a_alpha);
    const float b1 = 2.0f * a * ((a - 1.0f) - (a + 1.0f) * cos_w);
    const float b2 = a * ((a + 1.0f) - (a - 1.0f) * cos_w - two_sqrt_a_alpha);
    const float a0 = (a + 1.0f) + (a - 1.0f) * cos_w + two_sqrt_a_alpha;
    const float a1 = -2.0f * ((a - 1.0f) + (a + 1.0f) * cos_w);
    const float a2 = (a + 1.0f) + (a - 1.0f) * cos_w - two_sqrt_a_alpha;
    return BiquadCoeffs{b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0};
}

BiquadCoeffs make_peaking(float fs, float f0, float gain_db, float q) noexcept {
    if (std::fabs(gain_db) < 0.05f) {
        return BiquadCoeffs{};
    }
    const float a = std::pow(10.0f, gain_db / 40.0f);
    const float w0 = 2.0f * kPi * std::clamp(f0, 40.0f, fs * 0.45f) / fs;
    const float cos_w = std::cos(w0);
    const float alpha = std::sin(w0) / (2.0f * q);

    const float b0 = 1.0f + alpha * a;
    const float b1 = -2.0f * cos_w;
    const float b2 = 1.0f - alpha * a;
    const float a0 = 1.0f + alpha / a;
    const float a1 = -2.0f * cos_w;
    const float a2 = 1.0f - alpha / a;
    return BiquadCoeffs{b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0};
}

BiquadCoeffs make_high_shelf(float fs, float f0, float gain_db) noexcept {
    if (std::fabs(gain_db) < 0.05f) {
        return BiquadCoeffs{};
    }
    const float a = std::pow(10.0f, gain_db / 40.0f);
    const float w0 = 2.0f * kPi * std::clamp(f0, 1000.0f, fs * 0.45f) / fs;
    const float cos_w = std::cos(w0);
    const float sin_w = std::sin(w0);
    const float alpha = sin_w * 0.70710678f;
    const float two_sqrt_a_alpha = 2.0f * std::sqrt(a) * alpha;

    const float b0 = a * ((a + 1.0f) + (a - 1.0f) * cos_w + two_sqrt_a_alpha);
    const float b1 = -2.0f * a * ((a - 1.0f) + (a + 1.0f) * cos_w);
    const float b2 = a * ((a + 1.0f) + (a - 1.0f) * cos_w - two_sqrt_a_alpha);
    const float a0 = (a + 1.0f) - (a - 1.0f) * cos_w + two_sqrt_a_alpha;
    const float a1 = 2.0f * ((a - 1.0f) - (a + 1.0f) * cos_w);
    const float a2 = (a + 1.0f) - (a - 1.0f) * cos_w - two_sqrt_a_alpha;
    return BiquadCoeffs{b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0};
}

} // namespace

LockFreeAudioRingBuffer::LockFreeAudioRingBuffer(size_t capacity_frames, uint32_t channels)
    : capacity_frames_(next_power_of_two(capacity_frames)),
      mask_(capacity_frames_ - 1),
      channels_(channels),
      buffer_(capacity_frames_ * channels, 0.0f) {}

size_t LockFreeAudioRingBuffer::push_frames(const float* interleaved_src, size_t frame_count) noexcept {
    if (!interleaved_src || frame_count == 0) {
        return 0;
    }

    const size_t w = write_pos_.load(std::memory_order_relaxed);
    const size_t r = read_pos_.load(std::memory_order_acquire);
    const size_t used = w - r;
    const size_t free_frames = capacity_frames_ - used;
    const size_t to_write = std::min(frame_count, free_frames);

    if (to_write == 0) {
        return 0;
    }

    const size_t start_idx = w & mask_;
    const size_t first_chunk = std::min(to_write, capacity_frames_ - start_idx);
    const size_t second_chunk = to_write - first_chunk;

    std::memcpy(
        buffer_.data() + start_idx * channels_,
        interleaved_src,
        first_chunk * channels_ * sizeof(float)
    );
    if (second_chunk > 0) {
        std::memcpy(
            buffer_.data(),
            interleaved_src + first_chunk * channels_,
            second_chunk * channels_ * sizeof(float)
        );
    }

    write_pos_.store(w + to_write, std::memory_order_release);
    return to_write;
}

size_t LockFreeAudioRingBuffer::pop_frames(float* interleaved_dst, size_t frame_count) noexcept {
    if (!interleaved_dst || frame_count == 0) {
        return 0;
    }

    const size_t r = read_pos_.load(std::memory_order_relaxed);
    const size_t w = write_pos_.load(std::memory_order_acquire);
    const size_t available = w - r;
    const size_t to_read = std::min(frame_count, available);

    if (to_read == 0) {
        return 0;
    }

    const size_t start_idx = r & mask_;
    const size_t first_chunk = std::min(to_read, capacity_frames_ - start_idx);
    const size_t second_chunk = to_read - first_chunk;

    std::memcpy(
        interleaved_dst,
        buffer_.data() + start_idx * channels_,
        first_chunk * channels_ * sizeof(float)
    );
    if (second_chunk > 0) {
        std::memcpy(
            interleaved_dst + first_chunk * channels_,
            buffer_.data(),
            second_chunk * channels_ * sizeof(float)
        );
    }

    read_pos_.store(r + to_read, std::memory_order_release);
    return to_read;
}

AudioEngine::AudioEngine(uint32_t sample_rate, uint32_t channels, size_t ring_capacity_frames)
    : sample_rate_(sample_rate),
      channels_(channels),
      ring_(ring_capacity_frames == 0 ? 16384 : ring_capacity_frames, channels),
      midi_engine_(std::make_unique<nle::midi::MidiEngine>(sample_rate)) {}

AudioEngine::~AudioEngine() noexcept {
    stop_device();
}

bool AudioEngine::is_device_running() const noexcept {
    return device_running_.load(std::memory_order_acquire);
}

uint64_t AudioEngine::clock_samples() const noexcept {
    return master_clock_samples_.load(std::memory_order_acquire);
}

double AudioEngine::clock_seconds() const noexcept {
    return static_cast<double>(clock_samples()) / static_cast<double>(sample_rate_);
}

void AudioEngine::reset_clock(uint64_t sample_pos) noexcept {
    master_clock_samples_.store(sample_pos, std::memory_order_release);
}

NleStatus AudioEngine::set_dsp(const NleDspParams& params) noexcept {
    if (!std::isfinite(params.gain_db) || !std::isfinite(params.limiter_ceiling)) {
        return NLE_ERR_INVALID_ARG;
    }
    const float clamped_db = std::clamp(params.gain_db, -96.0f, 36.0f);
    const float ceiling = std::clamp(params.limiter_ceiling, 0.05f, 1.0f);

    linear_gain_.store(db_to_linear(clamped_db), std::memory_order_relaxed);
    limiter_ceiling_.store(ceiling, std::memory_order_relaxed);
    muted_.store(params.muted != 0, std::memory_order_relaxed);
    return NLE_OK;
}

NleStatus AudioEngine::set_dsp_chain(const NleDspChainParams& params) noexcept {
    if (!std::isfinite(params.gain_db) || !std::isfinite(params.limiter_ceiling) ||
        !std::isfinite(params.eq_low_db) || !std::isfinite(params.eq_mid_db) ||
        !std::isfinite(params.eq_high_db) || !std::isfinite(params.comp_threshold_db) ||
        !std::isfinite(params.comp_ratio) || !std::isfinite(params.denoise_floor_db) ||
        !std::isfinite(params.denoise_strength)) {
        return NLE_ERR_INVALID_ARG;
    }

    linear_gain_.store(db_to_linear(std::clamp(params.gain_db, -96.0f, 36.0f)), std::memory_order_relaxed);
    limiter_ceiling_.store(std::clamp(params.limiter_ceiling, 0.05f, 1.0f), std::memory_order_relaxed);
    muted_.store(params.muted != 0, std::memory_order_relaxed);

    const float low_db = std::clamp(params.eq_low_db, -12.0f, 12.0f);
    const float mid_db = std::clamp(params.eq_mid_db, -12.0f, 12.0f);
    const float high_db = std::clamp(params.eq_high_db, -12.0f, 12.0f);
    const float fs = static_cast<float>(sample_rate_);

    const uint32_t next_idx = 1u - active_eq_bank_.load(std::memory_order_relaxed);
    eq_banks_[next_idx].low = make_low_shelf(fs, 120.0f, low_db);
    eq_banks_[next_idx].mid = make_peaking(fs, 1000.0f, mid_db, 1.0f);
    eq_banks_[next_idx].high = make_high_shelf(fs, 8000.0f, high_db);
    eq_banks_[next_idx].active = (std::fabs(low_db) >= 0.05f || std::fabs(mid_db) >= 0.05f || std::fabs(high_db) >= 0.05f);
    active_eq_bank_.store(next_idx, std::memory_order_release);

    comp_threshold_lin_.store(db_to_linear(std::clamp(params.comp_threshold_db, -48.0f, 0.0f)), std::memory_order_relaxed);
    comp_ratio_.store(std::clamp(params.comp_ratio, 1.0f, 20.0f), std::memory_order_relaxed);
    denoise_floor_lin_.store(db_to_linear(std::clamp(params.denoise_floor_db, -80.0f, -10.0f)), std::memory_order_relaxed);
    denoise_strength_.store(std::clamp(params.denoise_strength, 0.0f, 1.0f), std::memory_order_relaxed);
    return NLE_OK;
}

void AudioEngine::get_meter_levels(NleAudioMeterLevels& out_levels) const noexcept {
    out_levels.peak_l = meter_peak_l_.load(std::memory_order_relaxed);
    out_levels.peak_r = meter_peak_r_.load(std::memory_order_relaxed);
    out_levels.rms_l = meter_rms_l_.load(std::memory_order_relaxed);
    out_levels.rms_r = meter_rms_r_.load(std::memory_order_relaxed);
}

size_t AudioEngine::push_pcm(const float* interleaved, size_t frame_count) noexcept {
    return ring_.push_frames(interleaved, frame_count);
}

NleStatus AudioEngine::render_mix_external(float* out_interleaved, size_t frame_count) noexcept {
    if (!out_interleaved) {
        return NLE_ERR_INVALID_ARG;
    }
    if (device_running_.load(std::memory_order_acquire)) {
        return NLE_ERR_INTERNAL;
    }
    render_mix_core(out_interleaved, frame_count);
    return NLE_OK;
}

void AudioEngine::render_mix_device(float* out_interleaved, size_t frame_count) noexcept {
    render_mix_core(out_interleaved, frame_count);
}

void AudioEngine::render_mix_core(float* out_interleaved, size_t frame_count) noexcept {
    if (!out_interleaved || frame_count == 0) {
        return;
    }

    const size_t read_frames = ring_.pop_frames(out_interleaved, frame_count);
    const size_t total_samples = frame_count * channels_;
    const size_t read_samples = read_frames * channels_;

    if (read_samples < total_samples) {
        std::memset(
            out_interleaved + read_samples,
            0,
            (total_samples - read_samples) * sizeof(float)
        );
    }

    const uint64_t block_start_sample = master_clock_samples_.load(std::memory_order_relaxed);
    if (midi_engine_ && channels_ == 2) {
        midi_engine_->render_realtime_add(out_interleaved, frame_count, block_start_sample);
    }

    const bool is_muted = muted_.load(std::memory_order_relaxed);
    float peak_l = 0.0f;
    float peak_r = 0.0f;
    double sum_sq_l = 0.0;
    double sum_sq_r = 0.0;

    if (is_muted) {
        std::memset(out_interleaved, 0, total_samples * sizeof(float));
    } else {
        const float gain = linear_gain_.load(std::memory_order_relaxed);
        const float ceiling = limiter_ceiling_.load(std::memory_order_relaxed);
        const EqCoeffBank& eq = eq_banks_[active_eq_bank_.load(std::memory_order_acquire)];
        const float comp_thresh = comp_threshold_lin_.load(std::memory_order_relaxed);
        const float comp_ratio = comp_ratio_.load(std::memory_order_relaxed);
        const float denoise_floor = denoise_floor_lin_.load(std::memory_order_relaxed);
        const float denoise_strength = denoise_strength_.load(std::memory_order_relaxed);
        const uint32_t ch = std::min<uint32_t>(channels_, static_cast<uint32_t>(kMaxChannels));

        for (size_t f = 0; f < frame_count; ++f) {
            float* frame_ptr = out_interleaved + f * channels_;
            float frame_peak = 0.0f;

            // 1. 3-Band Biquad EQ per channel
            for (uint32_t c = 0; c < ch; ++c) {
                float s = frame_ptr[c];
                if (eq.active) {
                    s = process_biquad(s, eq.low, low_state_[c]);
                    s = process_biquad(s, eq.mid, mid_state_[c]);
                    s = process_biquad(s, eq.high, high_state_[c]);
                }
                frame_ptr[c] = s;
                frame_peak = std::max(frame_peak, std::fabs(s));
            }

            // 2. Real-time Denoiser Gate / Expander
            float gate_gain = 1.0f;
            if (denoise_strength > 1e-4f) {
                const float target = (frame_peak < denoise_floor) ? (1.0f - denoise_strength) : 1.0f;
                const float coeff = (target < gate_env_) ? 0.005f : 0.05f;
                gate_env_ += (target - gate_env_) * coeff;
                gate_gain = gate_env_;
            }

            // 3. Dynamic Range Compressor
            float comp_gain = 1.0f;
            if (comp_ratio > 1.01f) {
                const float env_coeff = (frame_peak > comp_env_) ? 0.02f : 0.002f;
                comp_env_ += (frame_peak - comp_env_) * env_coeff;
                if (comp_env_ > comp_thresh && comp_env_ > 1e-6f) {
                    const float over_ratio = comp_env_ / std::max(comp_thresh, 1e-6f);
                    const float reduced = std::pow(over_ratio, (1.0f / comp_ratio) - 1.0f);
                    comp_gain = std::clamp(reduced, 0.05f, 1.0f);
                }
            }

            // 4. Gain + Soft Limiter + Stereo VU Metering
            const float combined_gain = gain * gate_gain * comp_gain;
            for (uint32_t c = 0; c < channels_; ++c) {
                const float out_s = apply_soft_limiter(frame_ptr[c] * combined_gain, ceiling);
                frame_ptr[c] = out_s;
                const float abs_s = std::fabs(out_s);
                if (c == 0) {
                    peak_l = std::max(peak_l, abs_s);
                    sum_sq_l += static_cast<double>(out_s) * static_cast<double>(out_s);
                } else if (c == 1) {
                    peak_r = std::max(peak_r, abs_s);
                    sum_sq_r += static_cast<double>(out_s) * static_cast<double>(out_s);
                }
            }
        }
    }

    const float rms_l = static_cast<float>(std::sqrt(sum_sq_l / static_cast<double>(frame_count)));
    const float rms_r = (channels_ > 1)
        ? static_cast<float>(std::sqrt(sum_sq_r / static_cast<double>(frame_count)))
        : rms_l;
    meter_peak_l_.store(peak_l, std::memory_order_relaxed);
    meter_peak_r_.store((channels_ > 1) ? peak_r : peak_l, std::memory_order_relaxed);
    meter_rms_l_.store(rms_l, std::memory_order_relaxed);
    meter_rms_r_.store(rms_r, std::memory_order_relaxed);

    master_clock_samples_.fetch_add(frame_count, std::memory_order_release);
}

NleStatus AudioEngine::mix_tracks(
    const NleAudioMixTrack* tracks,
    size_t track_count,
    float* out_interleaved_stereo,
    size_t frame_count
) noexcept {
    if (!out_interleaved_stereo) {
        return NLE_ERR_INVALID_ARG;
    }
    std::memset(out_interleaved_stereo, 0, frame_count * 2 * sizeof(float));
    if (!tracks || track_count == 0 || frame_count == 0) {
        return NLE_OK;
    }

    bool any_solo = false;
    for (size_t t = 0; t < track_count; ++t) {
        if (tracks[t].solo != 0) {
            any_solo = true;
            break;
        }
    }

    for (size_t t = 0; t < track_count; ++t) {
        const auto& tr = tracks[t];
        if (!tr.interleaved_pcm || tr.frame_count == 0) {
            continue;
        }
        if (tr.muted != 0) {
            continue;
        }
        if (any_solo && tr.solo == 0) {
            continue;
        }

        const float gain = db_to_linear(std::clamp(tr.gain_db, -96.0f, 24.0f));
        const float pan = std::clamp(tr.pan, -1.0f, 1.0f);
        // Constant-power pan law
        const float angle = (pan + 1.0f) * (kPi * 0.25f);
        const float gain_l = gain * std::cos(angle) * 1.41421356f;
        const float gain_r = gain * std::sin(angle) * 1.41421356f;

        const size_t n = std::min(frame_count, tr.frame_count);
        for (size_t f = 0; f < n; ++f) {
            out_interleaved_stereo[f * 2 + 0] += tr.interleaved_pcm[f * 2 + 0] * gain_l;
            out_interleaved_stereo[f * 2 + 1] += tr.interleaved_pcm[f * 2 + 1] * gain_r;
        }
    }

    return NLE_OK;
}

NleStatus AudioEngine::compute_peaks(
    const float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    size_t frames_per_bin,
    NlePeakBin* out_bins,
    size_t max_bins,
    size_t& out_bin_count
) noexcept {
    if (!interleaved_pcm || !out_bins || channels == 0 || frames_per_bin == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    if (frame_count == 0) {
        out_bin_count = 0;
        return NLE_OK;
    }

    const size_t needed_bins = (frame_count + frames_per_bin - 1) / frames_per_bin;
    const size_t bins_to_write = std::min(needed_bins, max_bins);

    for (size_t b = 0; b < bins_to_write; ++b) {
        const size_t f_start = b * frames_per_bin;
        const size_t f_end = std::min(frame_count, f_start + frames_per_bin);
        float min_v = 1.0f;
        float max_v = -1.0f;
        double sum_sq = 0.0;
        size_t count = 0;

        for (size_t f = f_start; f < f_end; ++f) {
            const float* frame_ptr = interleaved_pcm + f * channels;
            for (uint32_t c = 0; c < channels; ++c) {
                const float s = frame_ptr[c];
                min_v = std::min(min_v, s);
                max_v = std::max(max_v, s);
                sum_sq += static_cast<double>(s) * static_cast<double>(s);
                ++count;
            }
        }

        out_bins[b].min_sample = count > 0 ? min_v : 0.0f;
        out_bins[b].max_sample = count > 0 ? max_v : 0.0f;
        out_bins[b].rms = count > 0 ? static_cast<float>(std::sqrt(sum_sq / static_cast<double>(count))) : 0.0f;
    }

    out_bin_count = bins_to_write;
    return NLE_OK;
}

} // namespace nle::audio
