#pragma once

#include "nle_engine_c_api.h"

#include <cstddef>
#include <cstdint>
#include <vector>

namespace nle::eval {

constexpr int64_t kMidiPpq = 960;
constexpr int64_t kTimelineTicksPerSecond = 600'000;

/**
 * Evaluates a CSS/NLE cubic Bezier easing curve (0,0)-(x1,y1)-(x2,y2)-(1,1)
 * by solving X(u) = t with Newton-Raphson and bisection fallback, returning Y(u).
 */
float evaluate_cubic_bezier(float x1, float y1, float x2, float y2, float t) noexcept;

/**
 * Piecewise-linear Tempo Map for exact conversion between 960 PPQ MIDI ticks,
 * wall-clock seconds, 48kHz audio samples, and 600kHz NLE timeline ticks.
 */
class TempoMap {
public:
    TempoMap();
    TempoMap(const NleTempoChange* changes, size_t count);

    void set_changes(const NleTempoChange* changes, size_t count);
    const std::vector<NleTempoChange>& changes() const noexcept { return changes_; }

    double bpm_at_tick(int64_t midi_tick) const noexcept;
    void time_sig_at_tick(int64_t midi_tick, uint32_t& out_num, uint32_t& out_den) const noexcept;

    double midi_tick_to_seconds(int64_t midi_tick) const noexcept;
    int64_t seconds_to_midi_tick(double seconds) const noexcept;

    int64_t midi_tick_to_sample(int64_t midi_tick, uint32_t sample_rate) const noexcept;
    int64_t sample_to_midi_tick(int64_t sample_index, uint32_t sample_rate) const noexcept;

    int64_t midi_tick_to_timeline_ticks(int64_t midi_tick) const noexcept;
    int64_t timeline_ticks_to_midi_tick(int64_t timeline_ticks) const noexcept;

private:
    std::vector<NleTempoChange> changes_;
};

} // namespace nle::eval
