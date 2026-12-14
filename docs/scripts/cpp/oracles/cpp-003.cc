#include "../CPP-003/cpp-003-adc-pwm-calibration.cpp"

#include <algorithm>
#include <cassert>
static uint16_t raw;
static uint16_t duty;
void hal::adc_init(uint8_t channel, uint8_t bits) {
    assert(channel == cfg::ADC_CHANNEL && bits == 12);
}
uint16_t hal::adc_read_raw(uint8_t channel) {
    assert(channel == cfg::ADC_CHANNEL);
    return raw;
}
void hal::pwm_init(uint8_t channel, uint8_t bits) {
    assert(channel == cfg::PWM_CHANNEL && bits == 10);
}
void hal::pwm_write_duty(uint8_t channel, uint16_t counts) {
    assert(channel == cfg::PWM_CHANNEL);
    duty = counts;
}
int main() {
    setup();
    assert(duty == 0);
    raw = 100;
    loop();
    assert(duty == 0 && app::g_telem.under_range);
    raw = 1229;
    loop();
    assert(duty == 512 && !app::g_telem.under_range &&
           !app::g_telem.over_range);
    raw = 4095;
    loop();
    assert(duty == 1023 && app::g_telem.over_range);

    // Independent integer reference for the configured two-point calibration.
    for (int sample = 0; sample <= 4095; ++sample) {
        const int input_mv = (sample * 5000 + 2047) / 4095;
        const int offset = std::clamp(input_mv - 250, 0, 2500);
        const int expected = (offset * 1023 + 1250) / 2500;
        raw = static_cast<uint16_t>(sample);
        loop();
        assert(duty == expected);
    }
}
