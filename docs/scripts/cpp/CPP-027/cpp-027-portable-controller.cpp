/**
 * @file cpp-027-portable-controller.cpp
 * @brief Platform-agnostic portable motor controller entrypoint (CPP-027).
 *
 * Uses target-specific macros from platform_config.h, non-blocking PlatformTimer,
 * C-linkage scaling functions, and PortableController logic while emitting identical
 * logical command sequences on Uno, ESP32, and Pico builds.
 */

#include "core/platform_config.h"
#include "core/timer_api.hpp"
#include "core/controller_core.hpp"

namespace hal {

uint32_t uptime_ms();
uint16_t adc_read(uint8_t pin);
bool     gpio_read(uint8_t pin);
void     gpio_set_input_pullup(uint8_t pin);
void     gpio_set_output(uint8_t pin);
void     gpio_write(uint8_t pin, bool level);
void     pwm_init(uint8_t pin, uint32_t freq_hz, uint8_t bits);
void     pwm_write(uint8_t pin, uint16_t raw_duty);

} // namespace hal

ctrl::PortableController g_controller(ctrl::CTRL_TICK_MS);

inline void apply_controller_outputs(const ctrl::ControllerOutputs& out) {
    hal::gpio_write(CTRL_PIN_DIR, out.direction_rev);
    hal::pwm_write(CTRL_PIN_PWM, out.pwm_raw);
    hal::gpio_write(CTRL_PIN_FAULT, out.fault_active);
}

inline void setup() {
    hal::gpio_set_input_pullup(CTRL_PIN_ENABLE);
    hal::gpio_set_input_pullup(CTRL_PIN_REV);
    hal::gpio_set_output(CTRL_PIN_DIR);
    hal::gpio_set_output(CTRL_PIN_FAULT);
    hal::pwm_init(CTRL_PIN_PWM, CTRL_PWM_FREQ_HZ, CTRL_PWM_BITS);

    g_controller.reset(hal::uptime_ms());
    apply_controller_outputs(g_controller.outputs());
}

inline void loop() {
    ctrl::ControllerInputs in{};
    in.adc_raw = hal::adc_read(CTRL_PIN_ADC);
    in.enable_ok = !hal::gpio_read(CTRL_PIN_ENABLE);
    in.reverse_req = !hal::gpio_read(CTRL_PIN_REV);

    if (g_controller.step(hal::uptime_ms(), in)) {
        apply_controller_outputs(g_controller.outputs());
    }
}
