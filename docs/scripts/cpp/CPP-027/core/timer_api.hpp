#pragma once

/**
 * @file timer_api.hpp
 * @brief Portable non-blocking periodic timer API safe against 32-bit rollover (CPP-027).
 */

#include <stdint.h>

namespace ctrl {

constexpr uint32_t CTRL_TICK_MS = 10UL;

class PlatformTimer final {
public:
    explicit PlatformTimer(uint32_t period_ms = CTRL_TICK_MS)
        : period_ms_(period_ms), last_tick_ms_(0UL), tick_count_(0UL) {}

    void reset(uint32_t now_ms) {
        last_tick_ms_ = now_ms;
        tick_count_ = 0UL;
    }

    bool poll(uint32_t now_ms) {
        if ((now_ms - last_tick_ms_) >= period_ms_) {
            last_tick_ms_ += period_ms_;
            ++tick_count_;
            return true;
        }
        return false;
    }

    uint32_t period_ms() const { return period_ms_; }
    uint32_t ticks() const { return tick_count_; }

private:
    uint32_t period_ms_;
    uint32_t last_tick_ms_;
    uint32_t tick_count_;
};

} // namespace ctrl
