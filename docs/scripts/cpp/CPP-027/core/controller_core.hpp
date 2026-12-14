#pragma once

/**
 * @file controller_core.hpp
 * @brief Target-independent logical controller with PWM channel capacity and ramp (CPP-027).
 */

#include <stdint.h>

#include "platform_config.h"
#include "timer_api.hpp"

namespace ctrl {

struct ControllerInputs {
    uint16_t adc_raw = 0U;
    bool enable_ok = false;
    bool reverse_req = false;
};

struct ControllerOutputs {
    uint16_t logical_permille = 0U;
    uint16_t pwm_raw = 0U;
    bool direction_rev = false;
    bool fault_active = false;
    uint8_t target_id = CTRL_TARGET_ID;
};

class PortableController final {
public:
    static constexpr uint16_t DEADBAND_PERMILLE = 50U;
    static constexpr uint16_t RAMP_STEP_PERMILLE = 100U;

    explicit PortableController(uint32_t tick_ms = CTRL_TICK_MS)
        : timer_(tick_ms) {}

    void reset(uint32_t now_ms);
    bool assign_pwm_channel(uint8_t channel);
    bool step(uint32_t now_ms, const ControllerInputs& in);

    uint8_t active_pwm_channel() const { return pwm_channel_; }
    uint8_t max_pwm_channels() const { return static_cast<uint8_t>(CTRL_PWM_MAX_CHANNELS); }
    const ControllerOutputs& outputs() const { return out_; }

private:
    PlatformTimer timer_;
    ControllerOutputs out_{};
    uint8_t pwm_channel_ = 0U;
};

} // namespace ctrl
