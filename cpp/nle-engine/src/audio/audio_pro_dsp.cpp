#include "audio/audio_pro_dsp.hpp"
#include "audio/spectral_processor.hpp"

#include <algorithm>
#include <cmath>
#include <vector>

namespace nle::audio {

namespace {

constexpr float kPi = 3.14159265358979323846f;

ProBiquadCoeffs make_biquad(
    NleParamEqFilterType type,
    float freq_hz,
    float gain_db,
    float q,
    uint32_t sr
) noexcept {
    const float fs = static_cast<float>(std::max(sr, 8000u));
    const float f0 = std::clamp(freq_hz, 20.0f, fs * 0.45f);
    const float q_safe = std::clamp(q, 0.1f, 18.0f);
    const float w0 = 2.0f * kPi * f0 / fs;
    const float cos_w0 = std::cos(w0);
    const float sin_w0 = std::sin(w0);
    const float alpha = sin_w0 / (2.0f * q_safe);
    const float a_lin = std::pow(10.0f, std::clamp(gain_db, -24.0f, 24.0f) / 40.0f);

    float b0 = 1.0f, b1 = 0.0f, b2 = 0.0f, a0 = 1.0f, a1 = 0.0f, a2 = 0.0f;
    switch (type) {
        case NLE_EQ_PEAK:
            b0 = 1.0f + alpha * a_lin;
            b1 = -2.0f * cos_w0;
            b2 = 1.0f - alpha * a_lin;
            a0 = 1.0f + alpha / a_lin;
            a1 = -2.0f * cos_w0;
            a2 = 1.0f - alpha / a_lin;
            break;
        case NLE_EQ_LOW_SHELF: {
            const float sq = 2.0f * std::sqrt(a_lin) * alpha;
            b0 = a_lin * ((a_lin + 1.0f) - (a_lin - 1.0f) * cos_w0 + sq);
            b1 = 2.0f * a_lin * ((a_lin - 1.0f) - (a_lin + 1.0f) * cos_w0);
            b2 = a_lin * ((a_lin + 1.0f) - (a_lin - 1.0f) * cos_w0 - sq);
            a0 = (a_lin + 1.0f) + (a_lin - 1.0f) * cos_w0 + sq;
            a1 = -2.0f * ((a_lin - 1.0f) + (a_lin + 1.0f) * cos_w0);
            a2 = (a_lin + 1.0f) + (a_lin - 1.0f) * cos_w0 - sq;
            break;
        }
        case NLE_EQ_HIGH_SHELF: {
            const float sq = 2.0f * std::sqrt(a_lin) * alpha;
            b0 = a_lin * ((a_lin + 1.0f) + (a_lin - 1.0f) * cos_w0 + sq);
            b1 = -2.0f * a_lin * ((a_lin - 1.0f) + (a_lin + 1.0f) * cos_w0);
            b2 = a_lin * ((a_lin + 1.0f) + (a_lin - 1.0f) * cos_w0 - sq);
            a0 = (a_lin + 1.0f) - (a_lin - 1.0f) * cos_w0 + sq;
            a1 = 2.0f * ((a_lin - 1.0f) - (a_lin + 1.0f) * cos_w0);
            a2 = (a_lin + 1.0f) - (a_lin - 1.0f) * cos_w0 - sq;
            break;
        }
        case NLE_EQ_HIGH_PASS:
            b0 = (1.0f + cos_w0) * 0.5f;
            b1 = -(1.0f + cos_w0);
            b2 = (1.0f + cos_w0) * 0.5f;
            a0 = 1.0f + alpha;
            a1 = -2.0f * cos_w0;
            a2 = 1.0f - alpha;
            break;
        case NLE_EQ_LOW_PASS:
            b0 = (1.0f - cos_w0) * 0.5f;
            b1 = 1.0f - cos_w0;
            b2 = (1.0f - cos_w0) * 0.5f;
            a0 = 1.0f + alpha;
            a1 = -2.0f * cos_w0;
            a2 = 1.0f - alpha;
            break;
    }

    const float inv_a0 = (std::abs(a0) > 1e-12f) ? (1.0f / a0) : 1.0f;
    return ProBiquadCoeffs{
        b0 * inv_a0,
        b1 * inv_a0,
        b2 * inv_a0,
        a1 * inv_a0,
        a2 * inv_a0,
    };
}

inline float run_biquad(const ProBiquadCoeffs& c, ProBiquadState& s, float x) noexcept {
    const float y = c.b0 * x + s.z1;
    s.z1 = c.b1 * x - c.a1 * y + s.z2;
    s.z2 = c.b2 * x - c.a2 * y;
    return y;
}

float eval_curve_at(const NleAutomationPoint* pts, size_t count, double t, float fallback) noexcept {
    if (!pts || count == 0) return fallback;
    if (t <= pts[0].time_sec) return pts[0].value;
    if (t >= pts[count - 1].time_sec) return pts[count - 1].value;
    for (size_t i = 0; i + 1 < count; ++i) {
        if (t >= pts[i].time_sec && t <= pts[i + 1].time_sec) {
            const double span = pts[i + 1].time_sec - pts[i].time_sec;
            if (span <= 1e-9) return pts[i + 1].value;
            const float u = static_cast<float>((t - pts[i].time_sec) / span);
            return pts[i].value + (pts[i + 1].value - pts[i].value) * u;
        }
    }
    return pts[count - 1].value;
}

} // namespace

AudioProRack::AudioProRack(uint32_t sample_rate_hz, uint32_t channels) noexcept
    : sample_rate_(std::max(sample_rate_hz, 8000u)),
      channels_(std::clamp(channels, 1u, 2u)) {}

NleStatus AudioProRack::set_params(const NleAudioProRackParams& params) noexcept {
    const uint32_t cur = active_bank_.load(std::memory_order_relaxed);
    const uint32_t next = cur ^ 1u;
    ProRackCoeffBank& bank = banks_[next];
    bank.params = params;
    for (size_t i = 0; i < 8; ++i) {
        const auto& b = params.eq_bands[i];
        bank.eq_enabled[i] = (b.enabled != 0);
        if (bank.eq_enabled[i]) {
            bank.eq[i] = make_biquad(b.filter_type, b.freq_hz, b.gain_db, b.q, sample_rate_);
        }
    }
    bank.deess_bp = make_biquad(NLE_EQ_PEAK, std::clamp(params.deesser_freq_hz, 3000.0f, 12000.0f), 6.0f, 2.5f, sample_rate_);
    active_bank_.store(next, std::memory_order_release);
    return NLE_OK;
}

NleStatus AudioProRack::process(float* interleaved_pcm, size_t frame_count) noexcept {
    if (!interleaved_pcm || frame_count == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    const ProRackCoeffBank& bank = banks_[active_bank_.load(std::memory_order_acquire)];
    const auto& p = bank.params;
    const float fs = static_cast<float>(sample_rate_);

    const float comp_thresh = std::pow(10.0f, std::clamp(p.comp_threshold_db, -60.0f, 0.0f) / 20.0f);
    const float comp_ratio = std::max(1.0f, p.comp_ratio);
    const float comp_att = std::exp(-1.0f / (std::max(0.5f, p.comp_attack_ms) * 0.001f * fs));
    const float comp_rel = std::exp(-1.0f / (std::max(5.0f, p.comp_release_ms) * 0.001f * fs));
    const float comp_makeup = std::pow(10.0f, std::clamp(p.comp_makeup_db, -12.0f, 24.0f) / 20.0f);

    const float lim_ceil = std::pow(10.0f, std::clamp(p.limiter_ceiling_db, -12.0f, 0.0f) / 20.0f);
    const float deess_thresh = std::pow(10.0f, std::clamp(p.deesser_threshold_db, -48.0f, 0.0f) / 20.0f);
    const float deess_amt = std::clamp(p.deesser_amount, 0.0f, 1.0f);

    const size_t comb_tap = std::clamp(static_cast<size_t>(std::lround((0.020f + 0.055f * std::clamp(p.reverb_room_size, 0.0f, 1.0f)) * fs)), size_t{64}, kCombLen - 1);
    const float rev_fb = 0.25f + 0.55f * std::clamp(p.reverb_room_size, 0.0f, 1.0f);
    const float rev_damp = std::clamp(p.reverb_damping, 0.0f, 0.95f);
    const float rev_mix = std::clamp(p.reverb_mix, 0.0f, 1.0f);

    const size_t delay_tap = std::clamp(static_cast<size_t>(std::lround(std::clamp(p.delay_time_ms, 5.0f, 1500.0f) * 0.001f * fs)), size_t{1}, kDelayLen - 1);
    const float delay_fb = std::clamp(p.delay_feedback, 0.0f, 0.9f);
    const float delay_mix = std::clamp(p.delay_mix, 0.0f, 1.0f);

    float max_gr_db = 0.0f;

    for (size_t f = 0; f < frame_count; ++f) {
        float peak_abs = 0.0f;
        for (uint32_t c = 0; c < channels_; ++c) {
            float s = interleaved_pcm[f * channels_ + c];
            for (size_t b = 0; b < 8; ++b) {
                if (bank.eq_enabled[b]) {
                    s = run_biquad(bank.eq[b], eq_state_[b][c], s);
                }
            }
            if (p.deesser_enabled != 0) {
                const float sib = run_biquad(bank.deess_bp, deess_state_[c], s) - s;
                const float abs_sib = std::abs(sib);
                deess_env_ = 0.99f * deess_env_ + 0.01f * abs_sib;
                if (deess_env_ > deess_thresh && deess_env_ > 1e-6f) {
                    const float atten = 1.0f - deess_amt * std::clamp((deess_env_ - deess_thresh) / deess_env_, 0.0f, 0.85f);
                    s *= atten;
                }
            }
            interleaved_pcm[f * channels_ + c] = s;
            peak_abs = std::max(peak_abs, std::abs(s));
        }

        // Compressor
        float comp_gain = 1.0f;
        if (p.comp_enabled != 0) {
            const float coeff = (peak_abs > comp_env_) ? comp_att : comp_rel;
            comp_env_ = coeff * comp_env_ + (1.0f - coeff) * peak_abs;
            if (comp_env_ > comp_thresh && comp_env_ > 1e-7f) {
                const float env_db = 20.0f * std::log10(comp_env_);
                const float thr_db = 20.0f * std::log10(comp_thresh);
                const float over_db = env_db - thr_db;
                const float gr = over_db * (1.0f - 1.0f / comp_ratio);
                max_gr_db = std::max(max_gr_db, gr);
                comp_gain = std::pow(10.0f, -gr / 20.0f);
            }
            comp_gain *= comp_makeup;
        }

        for (uint32_t c = 0; c < channels_; ++c) {
            float s = interleaved_pcm[f * channels_ + c] * comp_gain;

            if (p.reverb_enabled != 0 && rev_mix > 0.0001f) {
                const size_t r_idx = (reverb_pos_ + kCombLen - comb_tap) % kCombLen;
                const float tap = reverb_buf_[c][r_idx];
                reverb_lp_[c] = reverb_lp_[c] * rev_damp + tap * (1.0f - rev_damp);
                reverb_buf_[c][reverb_pos_] = s + reverb_lp_[c] * rev_fb;
                s = s * (1.0f - rev_mix) + reverb_lp_[c] * rev_mix;
            }

            if (p.delay_enabled != 0 && delay_mix > 0.0001f) {
                const size_t d_idx = (delay_pos_ + kDelayLen - delay_tap) % kDelayLen;
                const float d_tap = delay_buf_[c][d_idx];
                delay_buf_[c][delay_pos_] = s + d_tap * delay_fb;
                s = s * (1.0f - delay_mix) + d_tap * delay_mix;
            }

            if (p.limiter_enabled != 0) {
                s = std::clamp(s, -lim_ceil, lim_ceil);
            }
            interleaved_pcm[f * channels_ + c] = s;
        }

        reverb_pos_ = (reverb_pos_ + 1) % kCombLen;
        delay_pos_ = (delay_pos_ + 1) % kDelayLen;
    }

    gr_db_.store(max_gr_db, std::memory_order_relaxed);
    return NLE_OK;
}

NleStatus compute_eq_frequency_response(
    const NleParamEqBand* bands,
    size_t band_count,
    uint32_t sample_rate_hz,
    const float* freqs_hz,
    float* out_mag_db,
    size_t point_count
) noexcept {
    if (!freqs_hz || !out_mag_db || point_count == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    const float fs = static_cast<float>(std::max(sample_rate_hz, 8000u));
    std::array<ProBiquadCoeffs, 16> coeffs{};
    std::array<bool, 16> enabled{};
    const size_t n_bands = std::min(band_count, size_t{16});
    for (size_t b = 0; b < n_bands; ++b) {
        enabled[b] = bands && (bands[b].enabled != 0);
        if (enabled[b]) {
            coeffs[b] = make_biquad(bands[b].filter_type, bands[b].freq_hz, bands[b].gain_db, bands[b].q, sample_rate_hz);
        }
    }

    for (size_t i = 0; i < point_count; ++i) {
        const float w = 2.0f * kPi * std::clamp(freqs_hz[i], 10.0f, fs * 0.49f) / fs;
        const float cos_w = std::cos(w);
        const float sin_w = std::sin(w);
        const float cos_2w = std::cos(2.0f * w);
        const float sin_2w = std::sin(2.0f * w);

        float total_mag2 = 1.0f;
        for (size_t b = 0; b < n_bands; ++b) {
            if (!enabled[b]) continue;
            const auto& c = coeffs[b];
            const float num_re = c.b0 + c.b1 * cos_w + c.b2 * cos_2w;
            const float num_im = -c.b1 * sin_w - c.b2 * sin_2w;
            const float den_re = 1.0f + c.a1 * cos_w + c.a2 * cos_2w;
            const float den_im = -c.a1 * sin_w - c.a2 * sin_2w;
            const float num2 = num_re * num_re + num_im * num_im;
            const float den2 = std::max(1e-12f, den_re * den_re + den_im * den_im);
            total_mag2 *= (num2 / den2);
        }
        out_mag_db[i] = 10.0f * std::log10(std::max(1e-9f, total_mag2));
    }
    return NLE_OK;
}

NleStatus apply_automation_gain_pan(
    float* interleaved_stereo_pcm,
    size_t frame_count,
    uint32_t sample_rate_hz,
    double start_time_sec,
    const NleAutomationPoint* vol_db_points,
    size_t vol_count,
    const NleAutomationPoint* pan_points,
    size_t pan_count
) noexcept {
    if (!interleaved_stereo_pcm || frame_count == 0 || sample_rate_hz == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    const double inv_sr = 1.0 / static_cast<double>(sample_rate_hz);
    for (size_t f = 0; f < frame_count; ++f) {
        const double t = start_time_sec + static_cast<double>(f) * inv_sr;
        const float vol_db = eval_curve_at(vol_db_points, vol_count, t, 0.0f);
        const float gain = std::pow(10.0f, std::clamp(vol_db, -96.0f, 12.0f) / 20.0f);
        const float pan = std::clamp(eval_curve_at(pan_points, pan_count, t, 0.0f), -1.0f, 1.0f);
        const float angle = (pan + 1.0f) * 0.25f * kPi;
        const float lg = gain * std::cos(angle) * 1.4142135f;
        const float rg = gain * std::sin(angle) * 1.4142135f;
        interleaved_stereo_pcm[f * 2 + 0] *= lg;
        interleaved_stereo_pcm[f * 2 + 1] *= rg;
    }
    return NLE_OK;
}

NleStatus vocal_polish_and_normalize(
    float* interleaved_pcm,
    size_t frame_count,
    uint32_t channels,
    uint32_t sample_rate_hz,
    float target_lufs,
    float& out_measured_lufs
) noexcept {
    if (!interleaved_pcm || frame_count == 0 || channels == 0 || channels > 2) {
        return NLE_ERR_INVALID_ARG;
    }

    AudioProRack rack(sample_rate_hz, channels);
    NleAudioProRackParams p{};
    // 1. HPF 85Hz, 2. Presence +3dB @ 3.2kHz, 3. Air +2dB @ 10kHz
    p.eq_bands[0] = NleParamEqBand{1, NLE_EQ_HIGH_PASS, 85.0f, 0.0f, 0.707f};
    p.eq_bands[1] = NleParamEqBand{1, NLE_EQ_PEAK, 3200.0f, 3.0f, 1.2f};
    p.eq_bands[2] = NleParamEqBand{1, NLE_EQ_HIGH_SHELF, 10000.0f, 2.0f, 0.707f};
    p.comp_enabled = 1;
    p.comp_threshold_db = -18.0f;
    p.comp_ratio = 3.0f;
    p.comp_attack_ms = 8.0f;
    p.comp_release_ms = 80.0f;
    p.comp_makeup_db = 2.0f;
    p.deesser_enabled = 1;
    p.deesser_freq_hz = 6500.0f;
    p.deesser_threshold_db = -20.0f;
    p.deesser_amount = 0.45f;
    p.limiter_enabled = 1;
    p.limiter_ceiling_db = -1.0f;
    rack.set_params(p);
    rack.process(interleaved_pcm, frame_count);

    NleLoudnessMetrics lm{};
    if (nle_audio_measure_loudness(interleaved_pcm, frame_count, channels, sample_rate_hz, &lm) == NLE_OK) {
        const float cur = lm.integrated_lufs;
        const float delta_db = std::clamp(target_lufs - cur, -24.0f, 24.0f);
        const float gain = std::pow(10.0f, delta_db / 20.0f);
        const size_t total = frame_count * channels;
        for (size_t i = 0; i < total; ++i) {
            interleaved_pcm[i] = std::clamp(interleaved_pcm[i] * gain, -0.95f, 0.95f);
        }
        if (nle_audio_measure_loudness(interleaved_pcm, frame_count, channels, sample_rate_hz, &lm) == NLE_OK) {
            out_measured_lufs = lm.integrated_lufs;
        } else {
            out_measured_lufs = target_lufs;
        }
    } else {
        out_measured_lufs = target_lufs;
    }
    return NLE_OK;
}

NleStatus time_stretch_wsola(
    const float* in_interleaved,
    size_t in_frames,
    uint32_t channels,
    uint32_t sample_rate_hz,
    float speed_ratio,
    float* out_interleaved,
    size_t max_out_frames,
    size_t& out_frames
) noexcept {
    if (!in_interleaved || !out_interleaved || in_frames == 0 || channels == 0 || max_out_frames == 0) {
        return NLE_ERR_INVALID_ARG;
    }
    const float ratio = std::clamp(speed_ratio, 0.25f, 4.0f);
    const size_t target_out = std::min(
        max_out_frames,
        std::max<size_t>(1, static_cast<size_t>(std::llround(static_cast<double>(in_frames) / ratio)))
    );

    const size_t win = std::clamp(static_cast<size_t>(sample_rate_hz / 40u), size_t{256}, size_t{2048}); // ~25ms
    const size_t hop_out = win / 2;
    const double hop_in = static_cast<double>(hop_out) * ratio;

    std::fill(out_interleaved, out_interleaved + target_out * channels, 0.0f);
    std::vector<float> norm(target_out, 0.0f);

    double in_pos = 0.0;
    for (size_t out_pos = 0; out_pos < target_out; out_pos += hop_out) {
        const size_t src_start = std::min(in_frames - 1, static_cast<size_t>(in_pos));
        for (size_t k = 0; k < win && (out_pos + k) < target_out; ++k) {
            const float w = 0.5f * (1.0f - std::cos(2.0f * kPi * static_cast<float>(k) / static_cast<float>(win)));
            const size_t s_idx = std::min(in_frames - 1, src_start + k);
            for (uint32_t c = 0; c < channels; ++c) {
                out_interleaved[(out_pos + k) * channels + c] += in_interleaved[s_idx * channels + c] * w;
            }
            norm[out_pos + k] += w;
        }
        in_pos += hop_in;
        if (in_pos >= static_cast<double>(in_frames)) break;
    }

    for (size_t i = 0; i < target_out; ++i) {
        if (norm[i] > 1e-5f) {
            const float inv = 1.0f / norm[i];
            for (uint32_t c = 0; c < channels; ++c) {
                out_interleaved[i * channels + c] *= inv;
            }
        }
    }
    out_frames = target_out;
    return NLE_OK;
}

} // namespace nle::audio
