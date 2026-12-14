/**
 * @file controller_core.cpp
 * @brief Cross-target controller logic and C-linkage scaling functions (CPP-027).
 */

#include "controller_core.hpp"

uint32_t g_ctrl_tick_count = 0UL;

static uint16_t apply_deadband_permille(uint16_t permille) {
    return (permille < ctrl::PortableController::DEADBAND_PERMILLE) ? 0U : permille;
}

extern "C" uint16_t ctrl_adc_to_permille(uint16_t raw_adc, uint16_t adc_max) {
    if (adc_max == 0U) {
        return 0U;
    }
    const uint32_t clamped = CTRL_CLAMP(static_cast<uint32_t>(raw_adc), 0UL, static_cast<uint32_t>(adc_max));
    const uint32_t scaled = (clamped * 1000UL + (static_cast<uint32_t>(adc_max) / 2UL)) /
                            static_cast<uint32_t>(adc_max);
    return static_cast<uint16_t>(CTRL_CLAMP(scaled, 0UL, 1000UL));
}

extern "C" uint16_t ctrl_scale_duty_raw(uint16_t logical_permille, uint16_t pwm_max) {
    const uint32_t p = CTRL_CLAMP(static_cast<uint32_t>(logical_permille), 0UL, 1000UL);
    const uint32_t scaled = (p * static_cast<uint32_t>(pwm_max) + 500UL) / 1000UL;
    return static_cast<uint16_t>(CTRL_CLAMP(scaled, 0UL, static_cast<uint32_t>(pwm_max)));
}

namespace ctrl {

void PortableController::reset(uint32_t now_ms) {
    timer_.reset(now_ms);
    out_ = ControllerOutputs{0U, 0U, false, false, static_cast<uint8_t>(CTRL_TARGET_ID)};
    pwm_channel_ = 0U;
    g_ctrl_tick_count = 0UL;
}

bool PortableController::assign_pwm_channel(uint8_t channel) {
    if (channel >= max_pwm_channels()) {
        return false;
    }
    pwm_channel_ = channel;
    return true;
}

bool PortableController::step(uint32_t now_ms, const ControllerInputs& in) {
    // Immediate hardware/range fault protection without waiting for the next 10 ms tick.
    if (!in.enable_ok || in.adc_raw > CTRL_ADC_MAX) {
        out_.fault_active = true;
        out_.logical_permille = 0U;
        out_.pwm_raw = 0U;
        timer_.poll(now_ms);
        return true;
    }

    if (!timer_.poll(now_ms)) {
        return false;
    }

    ++g_ctrl_tick_count;
    const uint16_t raw_permille = ctrl_adc_to_permille(in.adc_raw, CTRL_ADC_MAX);
    const uint16_t target_permille = apply_deadband_permille(raw_permille);

    if (out_.fault_active) {
        if (target_permille == 0U) {
            out_.fault_active = false;
        }
        out_.logical_permille = 0U;
        out_.pwm_raw = 0U;
        return true;
    }

    if (in.reverse_req != out_.direction_rev) {
        if (out_.logical_permille > RAMP_STEP_PERMILLE) {
            out_.logical_permille = static_cast<uint16_t>(out_.logical_permille - RAMP_STEP_PERMILLE);
        } else {
            out_.logical_permille = 0U;
            out_.direction_rev = in.reverse_req;
        }
    } else if (out_.logical_permille < target_permille) {
        const uint16_t diff = static_cast<uint16_t>(target_permille - out_.logical_permille);
        out_.logical_permille = static_cast<uint16_t>(
            out_.logical_permille + ((diff > RAMP_STEP_PERMILLE) ? RAMP_STEP_PERMILLE : diff)
        );
    } else if (out_.logical_permille > target_permille) {
        const uint16_t diff = static_cast<uint16_t>(out_.logical_permille - target_permille);
        out_.logical_permille = static_cast<uint16_t>(
            out_.logical_permille - ((diff > RAMP_STEP_PERMILLE) ? RAMP_STEP_PERMILLE : diff)
        );
    }

    out_.pwm_raw = ctrl_scale_duty_raw(out_.logical_permille, CTRL_PWM_MAX);
    return true;
}

} // namespace ctrl
