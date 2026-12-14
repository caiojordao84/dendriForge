/**
 * @file CPP_027.ino
 * @brief Main tab of the multi-tab Arduino sketch for CPP-027.
 */

#include <stdint.h>

#include "platform_config.h"
#include "timer_api.hpp"
#include "controller_core.hpp"

ctrl::PortableController g_tab_controller(ctrl::CTRL_TICK_MS);

void setup() {
    platform_hal_init();
    diag_init();

    g_tab_controller.reset(static_cast<uint32_t>(millis()));
    const ctrl::ControllerOutputs& out = g_tab_controller.outputs();
    platform_apply_outputs(out.pwm_raw, out.direction_rev, out.fault_active);
}

void loop() {
    ctrl::ControllerInputs in{};
    in.adc_raw = platform_read_adc();
    in.enable_ok = platform_read_enable();
    in.reverse_req = platform_read_reverse();

    if (g_tab_controller.step(static_cast<uint32_t>(millis()), in)) {
        const ctrl::ControllerOutputs& out = g_tab_controller.outputs();
        platform_apply_outputs(out.pwm_raw, out.direction_rev, out.fault_active);
        diag_emit_if_changed(out.logical_permille, out.pwm_raw, out.direction_rev, out.fault_active);
    }
}
