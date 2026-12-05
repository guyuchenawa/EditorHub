#include "eval/timeline_eval.hpp"

#include <algorithm>
#include <cmath>

namespace nle::eval {

namespace {

inline double clamp_bpm(double bpm) noexcept {
    if (!std::isfinite(bpm) || bpm <= 0.0) {
        return 120.0;
    }
    return std::clamp(bpm, 20.0, 400.0);
}

inline double bezier_axis(double p1, double p2, double u) noexcept {
    const double inv = 1.0 - u;
    return 3.0 * inv * inv * u * p1 + 3.0 * inv * u * u * p2 + u * u * u;
}

inline double bezier_axis_deriv(double p1, double p2, double u) noexcept {
    const double inv = 1.0 - u;
    return 3.0 * inv * inv * p1 + 6.0 * inv * u * (p2 - p1) + 3.0 * u * u * (1.0 - p2);
}

} // namespace

float evaluate_cubic_bezier(float x1, float y1, float x2, float y2, float t) noexcept {
    if (!std::isfinite(t) || t <= 0.0f) {
        return 0.0f;
    }
    if (t >= 1.0f) {
        return 1.0f;
    }

    const double cx1 = std::clamp(static_cast<double>(x1), 0.0, 1.0);
    const double cx2 = std::clamp(static_cast<double>(x2), 0.0, 1.0);
    const double cy1 = std::isfinite(y1) ? static_cast<double>(y1) : 0.0;
    const double cy2 = std::isfinite(y2) ? static_cast<double>(y2) : 1.0;
    const double target = static_cast<double>(t);

    double u = target;
    bool converged = false;
    for (int i = 0; i < 8; ++i) {
        const double x = bezier_axis(cx1, cx2, u) - target;
        if (std::abs(x) < 1e-6) {
            converged = true;
            break;
        }
        const double dx = bezier_axis_deriv(cx1, cx2, u);
        if (std::abs(dx) < 1e-6) {
            break;
        }
        u = std::clamp(u - x / dx, 0.0, 1.0);
    }

    if (!converged) {
        double lo = 0.0;
        double hi = 1.0;
        u = target;
        for (int i = 0; i < 24; ++i) {
            const double x = bezier_axis(cx1, cx2, u);
            if (std::abs(x - target) < 1e-6) {
                break;
            }
            if (x < target) {
                lo = u;
            } else {
                hi = u;
            }
            u = 0.5 * (lo + hi);
        }
    }

    return static_cast<float>(bezier_axis(cy1, cy2, u));
}

TempoMap::TempoMap() {
    changes_.push_back(NleTempoChange{0, 120.0, 4, 4});
}

TempoMap::TempoMap(const NleTempoChange* changes, size_t count) {
    set_changes(changes, count);
}

void TempoMap::set_changes(const NleTempoChange* changes, size_t count) {
    changes_.clear();
    if (changes && count > 0) {
        changes_.reserve(count + 1);
        for (size_t i = 0; i < count; ++i) {
            NleTempoChange c = changes[i];
            if (c.tick < 0) {
                c.tick = 0;
            }
            c.bpm = clamp_bpm(c.bpm);
            if (c.numerator == 0) {
                c.numerator = 4;
            }
            if (c.denominator == 0) {
                c.denominator = 4;
            }
            changes_.push_back(c);
        }
        std::sort(changes_.begin(), changes_.end(), [](const NleTempoChange& a, const NleTempoChange& b) {
            return a.tick < b.tick;
        });
        // Deduplicate same-tick entries keeping the last one
        std::vector<NleTempoChange> dedup;
        dedup.reserve(changes_.size());
        for (const auto& c : changes_) {
            if (!dedup.empty() && dedup.back().tick == c.tick) {
                dedup.back() = c;
            } else {
                dedup.push_back(c);
            }
        }
        changes_ = std::move(dedup);
    }
    if (changes_.empty() || changes_.front().tick > 0) {
        NleTempoChange initial{0, 120.0, 4, 4};
        if (!changes_.empty()) {
            initial.bpm = changes_.front().bpm;
            initial.numerator = changes_.front().numerator;
            initial.denominator = changes_.front().denominator;
        }
        changes_.insert(changes_.begin(), initial);
    }
}

double TempoMap::bpm_at_tick(int64_t midi_tick) const noexcept {
    double bpm = 120.0;
    for (const auto& c : changes_) {
        if (c.tick <= midi_tick) {
            bpm = c.bpm;
        } else {
            break;
        }
    }
    return bpm;
}

void TempoMap::time_sig_at_tick(int64_t midi_tick, uint32_t& out_num, uint32_t& out_den) const noexcept {
    out_num = 4;
    out_den = 4;
    for (const auto& c : changes_) {
        if (c.tick <= midi_tick) {
            out_num = c.numerator;
            out_den = c.denominator;
        } else {
            break;
        }
    }
}

double TempoMap::midi_tick_to_seconds(int64_t midi_tick) const noexcept {
    if (midi_tick <= 0) {
        const double bpm = changes_.empty() ? 120.0 : changes_.front().bpm;
        return (static_cast<double>(midi_tick) / static_cast<double>(kMidiPpq)) * (60.0 / bpm);
    }

    double seconds = 0.0;
    int64_t prev_tick = 0;
    double cur_bpm = changes_.empty() ? 120.0 : changes_.front().bpm;

    for (size_t i = 0; i < changes_.size(); ++i) {
        const auto& c = changes_[i];
        if (c.tick >= midi_tick) {
            break;
        }
        if (c.tick > prev_tick) {
            const int64_t delta = c.tick - prev_tick;
            seconds += (static_cast<double>(delta) / static_cast<double>(kMidiPpq)) * (60.0 / cur_bpm);
            prev_tick = c.tick;
        }
        cur_bpm = c.bpm;
    }

    if (midi_tick > prev_tick) {
        const int64_t delta = midi_tick - prev_tick;
        seconds += (static_cast<double>(delta) / static_cast<double>(kMidiPpq)) * (60.0 / cur_bpm);
    }
    return seconds;
}

int64_t TempoMap::seconds_to_midi_tick(double seconds) const noexcept {
    if (!std::isfinite(seconds)) {
        return 0;
    }
    if (seconds <= 0.0) {
        const double bpm = changes_.empty() ? 120.0 : changes_.front().bpm;
        return static_cast<int64_t>(std::llround(seconds * (bpm / 60.0) * static_cast<double>(kMidiPpq)));
    }

    double acc_sec = 0.0;
    for (size_t i = 0; i < changes_.size(); ++i) {
        const int64_t seg_start_tick = changes_[i].tick;
        const double cur_bpm = changes_[i].bpm;
        const double ticks_per_sec = (cur_bpm / 60.0) * static_cast<double>(kMidiPpq);

        if (i + 1 < changes_.size()) {
            const int64_t seg_end_tick = changes_[i + 1].tick;
            const double seg_sec = static_cast<double>(seg_end_tick - seg_start_tick) / ticks_per_sec;
            if (seconds <= acc_sec + seg_sec) {
                const double local_sec = seconds - acc_sec;
                return seg_start_tick + static_cast<int64_t>(std::llround(local_sec * ticks_per_sec));
            }
            acc_sec += seg_sec;
        } else {
            const double local_sec = seconds - acc_sec;
            return seg_start_tick + static_cast<int64_t>(std::llround(local_sec * ticks_per_sec));
        }
    }
    return 0;
}

int64_t TempoMap::midi_tick_to_sample(int64_t midi_tick, uint32_t sample_rate) const noexcept {
    if (sample_rate == 0) {
        return 0;
    }
    return static_cast<int64_t>(std::llround(midi_tick_to_seconds(midi_tick) * static_cast<double>(sample_rate)));
}

int64_t TempoMap::sample_to_midi_tick(int64_t sample_index, uint32_t sample_rate) const noexcept {
    if (sample_rate == 0) {
        return 0;
    }
    const double sec = static_cast<double>(sample_index) / static_cast<double>(sample_rate);
    return seconds_to_midi_tick(sec);
}

int64_t TempoMap::midi_tick_to_timeline_ticks(int64_t midi_tick) const noexcept {
    return static_cast<int64_t>(std::llround(midi_tick_to_seconds(midi_tick) * static_cast<double>(kTimelineTicksPerSecond)));
}

int64_t TempoMap::timeline_ticks_to_midi_tick(int64_t timeline_ticks) const noexcept {
    const double sec = static_cast<double>(timeline_ticks) / static_cast<double>(kTimelineTicksPerSecond);
    return seconds_to_midi_tick(sec);
}

} // namespace nle::eval
