#include "../CPP-027/core/controller_core.cpp"
#include "../CPP-027/cpp-027-portable-controller.cpp"

#include <cassert>
#include <cstdint>
#include <cstring>

namespace {

uint32_t g_clock_ms = 0UL;
uint16_t g_adc_val = 0U;
bool g_enable_pin_high = true; // INPUT_PULLUP: LOW = enabled
bool g_rev_pin_high = true;    // INPUT_PULLUP: LOW = reverse
bool g_out_cfg[40] = {};
bool g_out_level[40] = {};
bool g_pwm_inited = false;
uint8_t g_pwm_init_pin = 0xFFU;
uint32_t g_pwm_init_freq = 0UL;
uint8_t g_pwm_init_bits = 0U;
uint16_t g_pwm_duty = 0U;

uint16_t adc_for_permille(uint16_t permille) {
    return static_cast<uint16_t>(
        (static_cast<uint32_t>(permille) * CTRL_ADC_MAX + 500UL) / 1000UL
    );
}

void reset_sim(uint32_t start_ms = 0UL) {
    g_clock_ms = start_ms;
    g_adc_val = 0U;
    g_enable_pin_high = false; // enable OK
    g_rev_pin_high = true;     // forward
    for (bool& c : g_out_cfg) c = false;
    for (bool& l : g_out_level) l = false;
    g_pwm_inited = false;
    g_pwm_init_pin = 0xFFU;
    g_pwm_init_freq = 0UL;
    g_pwm_init_bits = 0U;
    g_pwm_duty = 0U;
    setup();
}

void step_after(uint32_t dt_ms) {
    g_clock_ms += dt_ms;
    loop();
}

} // namespace

namespace hal {

uint32_t uptime_ms() { return g_clock_ms; }

uint16_t adc_read(uint8_t pin) {
    assert(pin == CTRL_PIN_ADC);
    return g_adc_val;
}

bool gpio_read(uint8_t pin) {
    if (pin == CTRL_PIN_ENABLE) return g_enable_pin_high;
    if (pin == CTRL_PIN_REV) return g_rev_pin_high;
    assert(false);
    return true;
}

void gpio_set_input_pullup(uint8_t) {}

void gpio_set_output(uint8_t pin) {
    assert(pin < 40U);
    g_out_cfg[pin] = true;
}

void gpio_write(uint8_t pin, bool level) {
    assert(pin < 40U);
    assert(g_out_cfg[pin]);
    g_out_level[pin] = level;
}

void pwm_init(uint8_t pin, uint32_t freq_hz, uint8_t bits) {
    g_pwm_inited = true;
    g_pwm_init_pin = pin;
    g_pwm_init_freq = freq_hz;
    g_pwm_init_bits = bits;
}

void pwm_write(uint8_t pin, uint16_t raw_duty) {
    assert(pin == CTRL_PIN_PWM);
    assert(raw_duty <= CTRL_PWM_MAX);
    g_pwm_duty = raw_duty;
}

} // namespace hal

int main() {
    // 1. Preprocessor stringification, token pasting, variadic macro & extern "C" checks.
    assert(std::strcmp(CTRL_STR(CTRL_JOIN(TARGET_, CTRL_TARGET_TOKEN)),
                       CTRL_TARGET_ID == 1U ? "TARGET_UNO" :
                       (CTRL_TARGET_ID == 2U ? "TARGET_ESP32" : "TARGET_PICO")) == 0);
    assert(CTRL_FIRST_OR_SUM(CTRL_ADC_BITS, CTRL_PWM_BITS) == (CTRL_ADC_BITS + CTRL_PWM_BITS));

    // Target-specific constants & PWM capacity verification.
#if CTRL_SEL_UNO
    static_assert(CTRL_TARGET_ID == 1U && CTRL_ADC_MAX == 1023U && CTRL_PWM_MAX == 255U, "");
    static_assert(CTRL_PWM_FREQ_HZ == 490UL && CTRL_PWM_MAX_CHANNELS == 6U, "");
    constexpr uint16_t expected_half_pwm = 128U;
#elif CTRL_SEL_ESP32
    static_assert(CTRL_TARGET_ID == 2U && CTRL_ADC_MAX == 4095U && CTRL_PWM_MAX == 1023U, "");
    static_assert(CTRL_PWM_FREQ_HZ == 5000UL && CTRL_PWM_MAX_CHANNELS == 16U, "");
    constexpr uint16_t expected_half_pwm = 512U;
#elif CTRL_SEL_PICO
    static_assert(CTRL_TARGET_ID == 3U && CTRL_ADC_MAX == 4095U && CTRL_PWM_MAX == 4095U, "");
    static_assert(CTRL_PWM_FREQ_HZ == 20000UL && CTRL_PWM_MAX_CHANNELS == 16U, "");
    constexpr uint16_t expected_half_pwm = 2048U;
#endif

    assert(ctrl_scale_duty_raw(500U, CTRL_PWM_MAX) == expected_half_pwm);
    assert(ctrl_scale_duty_raw(1000U, CTRL_PWM_MAX) == CTRL_PWM_MAX);

    reset_sim(0UL);
    assert(g_pwm_inited);
    assert(g_pwm_init_pin == CTRL_PIN_PWM);
    assert(g_pwm_init_freq == CTRL_PWM_FREQ_HZ);
    assert(g_pwm_init_bits == CTRL_PWM_BITS);
    assert(!g_out_level[CTRL_PIN_DIR] && !g_out_level[CTRL_PIN_FAULT]);
    assert(g_pwm_duty == 0U);

    // 2. Verify PWM channel capacity per platform (6 on Uno, 16 on ESP32 & Pico).
    assert(g_controller.assign_pwm_channel(0U));
    assert(g_controller.assign_pwm_channel(5U));
#if CTRL_SEL_UNO
    assert(!g_controller.assign_pwm_channel(6U));
#else
    assert(g_controller.assign_pwm_channel(6U));
    assert(g_controller.assign_pwm_channel(15U));
#endif
    assert(!g_controller.assign_pwm_channel(16U));

    // 3. Deadband check (< 50 permille stays at 0).
    g_adc_val = adc_for_permille(30U);
    step_after(10UL);
    assert(g_controller.outputs().logical_permille == 0U);
    assert(g_pwm_duty == 0U);

    // 4. Ramp to 500 permille over 5 x 10 ms ticks -> identical logical command, target-scaled PWM.
    g_adc_val = adc_for_permille(500U);
    for (uint16_t expected = 100U; expected <= 500U; expected += 100U) {
        step_after(10UL);
        assert(g_controller.outputs().logical_permille == expected);
    }
    assert(g_pwm_duty == expected_half_pwm);

    // 5. Ramp to 1000 permille (100%).
    g_adc_val = CTRL_ADC_MAX;
    for (int i = 0; i < 5; ++i) {
        step_after(10UL);
    }
    assert(g_controller.outputs().logical_permille == 1000U);
    assert(g_pwm_duty == CTRL_PWM_MAX);

    // 6. Safe reversal while running at 100%: must ramp down to 0 before flipping DIR.
    g_rev_pin_high = false;
    g_adc_val = adc_for_permille(500U);
    for (uint16_t expected = 900U; expected >= 100U; expected -= 100U) {
        step_after(10UL);
        assert(g_controller.outputs().logical_permille == expected);
        assert(!g_out_level[CTRL_PIN_DIR]);
    }
    step_after(10UL); // Reaches 0 and flips direction
    assert(g_controller.outputs().logical_permille == 0U);
    assert(g_out_level[CTRL_PIN_DIR]);

    for (int i = 0; i < 5; ++i) {
        step_after(10UL);
    }
    assert(g_controller.outputs().logical_permille == 500U);
    assert(g_pwm_duty == expected_half_pwm);

    // 7. Immediate safety cutoff on enable drop + zero-setpoint rearm interlock.
    g_enable_pin_high = true;
    step_after(1UL);
    assert(g_controller.outputs().fault_active && g_out_level[CTRL_PIN_FAULT]);
    assert(g_pwm_duty == 0U);

    g_enable_pin_high = false; // Enable returns while throttle is still non-zero
    step_after(10UL);
    assert(g_controller.outputs().fault_active && g_pwm_duty == 0U);

    g_adc_val = 0U; // Throttle returns to zero -> rearm succeeds
    step_after(10UL);
    assert(!g_controller.outputs().fault_active && !g_out_level[CTRL_PIN_FAULT]);

    // 8. Out-of-range ADC triggers immediate fault.
    g_adc_val = static_cast<uint16_t>(CTRL_ADC_MAX + 1U);
    step_after(1UL);
    assert(g_controller.outputs().fault_active && g_out_level[CTRL_PIN_FAULT]);
    assert(g_pwm_duty == 0U);

    // 9. Non-blocking timer across 32-bit millis rollover + extern g_ctrl_tick_count check.
    reset_sim(0xFFFFFFF0UL);
    const uint32_t ticks_before = g_ctrl_tick_count;
    g_adc_val = adc_for_permille(200U);
    step_after(5UL); // 0xFFFFFFF5 (elapsed = 5 ms < 10 ms)
    assert(g_ctrl_tick_count == ticks_before);
    step_after(5UL); // 0xFFFFFFFA (elapsed = 10 ms)
    assert(g_ctrl_tick_count == ticks_before + 1UL);
    assert(g_controller.outputs().logical_permille == 100U);
    step_after(10UL); // 0x00000004 (crossed 32-bit rollover!)
    assert(g_ctrl_tick_count == ticks_before + 2UL);
    assert(g_controller.outputs().logical_permille == 200U);

    return 0;
}
