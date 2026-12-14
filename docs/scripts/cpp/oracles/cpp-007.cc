#include "../CPP-007/cpp-007-traffic-light-pedestrian.cpp"

#include <cassert>

namespace {

bool levels[20];
bool pressed[2];
uint16_t analog[3];
uint32_t clock_ms;
uint32_t start_ms;
uint16_t buzzer_hz[2];

// Check the physical writes independently of the controller's bitmask interlock.
void check_pins() {
    const bool road1_active = levels[10] || levels[11];
    const bool road2_active = levels[17] || levels[13];
    assert(!(road1_active && road2_active));
    assert(!(road1_active && levels[8]) && !(road2_active && levels[5]));
    assert(!(levels[8] && levels[5]));
    assert(!(road1_active && levels[12]) && !(road2_active && levels[18]));
    assert(!(levels[8] && levels[9]) && !(levels[5] && levels[6]));
}

void reset(uint16_t timing, uint16_t modulation = 0, uint32_t start = 0) {
    pressed[0] = pressed[1] = false;
    analog[0] = timing;
    analog[1] = analog[2] = modulation;
    clock_ms = start_ms = start;
    setup();
}

void tick(uint32_t elapsed, bool ped1 = false, bool ped2 = false) {
    clock_ms = start_ms + elapsed;
    pressed[0] = ped1;
    pressed[1] = ped2;
    loop();
}

using namespace cfg;
constexpr uint16_t road1 = M_R1_GREEN | M_R2_RED | M_PED1_RED | M_PED2_RED;
constexpr uint16_t road2 = M_R1_RED | M_R2_GREEN | M_PED1_RED | M_PED2_RED;
constexpr uint16_t yellow1 = M_R1_YELLOW | M_R2_RED | M_PED1_RED | M_PED2_RED;
constexpr uint16_t yellow2 = M_R1_RED | M_R2_YELLOW | M_PED1_RED | M_PED2_RED;
constexpr uint16_t walk1 = M_R1_RED | M_R2_GREEN | M_PED1_GREEN | M_PED2_RED;
constexpr uint16_t walk2 = M_R1_GREEN | M_R2_RED | M_PED1_RED | M_PED2_GREEN;

void expect(uint16_t mask, uint16_t ped1_hz = 0, uint16_t ped2_hz = 0) {
    for (uint8_t i = 0; i < NUM_LED_PINS; ++i) {
        assert(levels[LED_PINS[i]] == ((mask & (1U << i)) != 0));
    }
    assert(buzzer_hz[0] == ped1_hz && buzzer_hz[1] == ped2_hz);
}

void normal_cycle(uint32_t start) {
    reset(0, 0, start);
    expect(M_ALL_RED);
    tick(249);
    expect(M_ALL_RED);
    tick(250);
    expect(road1);
    tick(1249);
    expect(road1);
    tick(1250);
    expect(yellow1);
    tick(1749);
    expect(yellow1);
    tick(1750);
    expect(M_ALL_RED);
    tick(1999);
    expect(M_ALL_RED);
    tick(2000);
    expect(road2);
    tick(2999);
    expect(road2);
    tick(3000);
    expect(yellow2);
    tick(3500);
    expect(M_ALL_RED);
    tick(3750);
    expect(road1);
}

void requests_and_minimum_green() {
    reset(1023);
    tick(250);
    tick(300, true, true);
    tick(400);
    tick(1249);
    expect(road1);
    tick(1250);
    expect(yellow1);
    tick(3749);
    expect(yellow1);
    tick(3750);
    expect(M_ALL_RED);
    tick(3999);
    expect(M_ALL_RED);
    tick(4000);
    expect(walk1, 1000);

    analog[0] = 0;
    tick(8999);
    expect(walk1, 1000);  // The opposite pending request cannot cut a crossing short.
    tick(9000);
    expect(yellow2);
    tick(11500);
    expect(M_ALL_RED);
    tick(11750);
    expect(walk2, 0, 1200);
    tick(12750);
    expect(yellow1);
    tick(13250);
    tick(13500);
    expect(road2);  // Both requests have been consumed exactly once.
}

void delayed_scan_does_not_skip_clearance() {
    reset(0);
    tick(600);
    expect(road1);
    tick(2000);
    expect(yellow1);
    tick(8000);
    expect(M_ALL_RED);
    tick(8249);
    expect(M_ALL_RED);
    tick(8250);
    expect(road2);
}

void late_request_and_held_button() {
    reset(0);
    tick(250);
    tick(1250);
    tick(1750);
    tick(2000);
    tick(2050, true);
    expect(road2);  // Wait for the next eligible entry, even during a compatible phase.
    tick(3000, true);
    tick(3500, true);
    tick(3750, true);
    tick(4750, true);
    tick(5250, true);
    tick(5500, true);
    expect(walk1, 1000);
    tick(6500, true);
    tick(7000, true);
    tick(7250, true);
    tick(8250, true);
    tick(8750, true);
    tick(9000, true);
    expect(road2);  // A held input has no second rising edge.
}

void modulation_and_fault() {
    assert(app::modulated_on(0, 0, 0));
    assert(!app::modulated_on(1, 0, 0));
    reset(0, 205);  // Two modulation cycles.
    tick(250);
    tick(400, true);
    tick(500);
    tick(1250);
    expect(yellow1);
    tick(1374);
    expect(yellow1);
    tick(1375);
    expect(yellow1 & static_cast<uint16_t>(~M_R1_YELLOW));
    tick(1500);
    expect(yellow1);
    tick(1750);
    expect(M_ALL_RED);
    tick(2000);
    expect(walk1, 1000);
    tick(2250);
    expect(walk1);
    tick(2500);
    expect(walk1, 1000);

    app::apply_led_mask(M_R1_GREEN | M_R2_GREEN);
    expect(M_ALL_RED);
    tick(10000);
    expect(M_ALL_RED);
    assert(app::state.fault);
}

} // namespace

void hal::gpio_set_output(uint8_t pin) {
    assert(pin < 20 && pin != PIN_BTN_PED1 && pin != PIN_BTN_PED2);
}
void hal::gpio_set_input_pullup(uint8_t pin) {
    assert(pin == PIN_BTN_PED1 || pin == PIN_BTN_PED2);
}
bool hal::gpio_read(uint8_t pin) {
    assert(pin == PIN_BTN_PED1 || pin == PIN_BTN_PED2);
    return !pressed[pin == PIN_BTN_PED1 ? 0 : 1];
}
void hal::gpio_write(uint8_t pin, bool level) {
    levels[pin] = level;
    check_pins();
}
uint16_t hal::adc_read_10bit(uint8_t channel) {
    assert(channel < 3);
    return analog[channel];
}
void hal::buzzer_tone(uint8_t pin, uint16_t frequency) {
    assert(pin == PIN_BUZZER_PED1 || pin == PIN_BUZZER_PED2);
    buzzer_hz[pin == PIN_BUZZER_PED1 ? 0 : 1] = frequency;
    assert(!(buzzer_hz[0] && buzzer_hz[1]));
}
void hal::buzzer_no_tone(uint8_t pin) {
    assert(pin == PIN_BUZZER_PED1 || pin == PIN_BUZZER_PED2);
    buzzer_hz[pin == PIN_BUZZER_PED1 ? 0 : 1] = 0;
}
uint32_t hal::uptime_ms() {
    return clock_ms;
}

int main() {
    normal_cycle(0);
    normal_cycle(UINT32_MAX - 100U);
    requests_and_minimum_green();
    delayed_scan_does_not_skip_clearance();
    late_request_and_held_button();
    modulation_and_fault();
}
