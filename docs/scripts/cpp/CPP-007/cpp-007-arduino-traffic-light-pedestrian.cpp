/**
 * @file cpp-007-arduino-traffic-light-pedestrian.cpp
 * @brief Arduino Uno two-road traffic light with latched pedestrian requests (CPP-007).
 *
 * Exercises bool, true/false, && / || / !, and / or / not / not_eq,
 * comparisons, and short-circuit evaluation in a deterministic LED model.
 */

#include <Arduino.h>
#include <stdint.h>

namespace cfg {

// LED order matches the bit positions in the output masks.
constexpr uint8_t LED_PINS[] = {10U, 11U, 12U, 17U, 13U, 18U, 8U, 9U, 5U, 6U};
constexpr uint8_t NUM_LED_PINS = sizeof(LED_PINS) / sizeof(LED_PINS[0]);
constexpr uint16_t M_R1_GREEN   = 0x001U;
constexpr uint16_t M_R1_YELLOW  = 0x002U;
constexpr uint16_t M_R1_RED     = 0x004U;
constexpr uint16_t M_R2_GREEN   = 0x008U;
constexpr uint16_t M_R2_YELLOW  = 0x010U;
constexpr uint16_t M_R2_RED     = 0x020U;
constexpr uint16_t M_PED1_GREEN = 0x040U;
constexpr uint16_t M_PED1_RED   = 0x080U;
constexpr uint16_t M_PED2_GREEN = 0x100U;
constexpr uint16_t M_PED2_RED   = 0x200U;
constexpr uint16_t M_ALL_RED = M_R1_RED | M_R2_RED | M_PED1_RED | M_PED2_RED;

constexpr uint8_t PIN_BTN_PED1 = 7U;
constexpr uint8_t PIN_BTN_PED2 = 4U;
constexpr uint8_t PIN_BUZZER_PED1 = 2U;
constexpr uint8_t PIN_BUZZER_PED2 = 3U;
constexpr uint16_t FREQ_BUZZER_1_HZ = 1000U;
constexpr uint16_t FREQ_BUZZER_2_HZ = 1200U;

constexpr uint8_t ADC_CH_BASE_TIME   = 0U;
constexpr uint8_t ADC_CH_YELLOW_BLNK = 1U;
constexpr uint8_t ADC_CH_BUZZER_BEEP = 2U;
constexpr uint16_t ADC_MAX = 1023U;
constexpr uint32_t MIN_GREEN_MS = 1000UL;
constexpr uint32_t MAX_GREEN_MS = 5000UL;
constexpr uint32_t ALL_RED_MS = 250UL;
constexpr uint8_t MAX_MODULATION_COUNT = 10U;

} // namespace cfg

namespace hal {

void gpio_set_output(uint8_t pin) {
    pinMode(pin, OUTPUT);
}

void gpio_set_input_pullup(uint8_t pin) {
    pinMode(pin, INPUT_PULLUP);
}

bool gpio_read(uint8_t pin) {
    return digitalRead(pin) == HIGH;
}

void gpio_write(uint8_t pin, bool level) {
    digitalWrite(pin, level ? HIGH : LOW);
}

uint16_t adc_read_10bit(uint8_t channel) {
    return static_cast<uint16_t>(analogRead(A0 + channel));
}

void buzzer_tone(uint8_t pin, uint16_t freq_hz) {
    tone(pin, freq_hz);
}

void buzzer_no_tone(uint8_t pin) {
    noTone(pin);
}

uint32_t uptime_ms() {
    return millis();
}

} // namespace hal

namespace app {

enum class Phase : uint8_t {
    AllRedToRoad1, Road1Green, Road1Yellow,
    AllRedToRoad2, Road2Green, Road2Yellow
};
enum class Crossing : uint8_t { None, Ped1, Ped2 };

struct TrafficState {
    Phase phase;
    Crossing walk;
    Crossing audible;
    uint16_t active_mask;
    bool ped1_requested;
    bool ped2_requested;
    bool ped1_was_pressed;
    bool ped2_was_pressed;
    bool fault;
    uint32_t started_ms;
    uint32_t duration_ms;
    uint32_t green_ms;
    uint8_t modulation;
};

static TrafficState state;

static uint32_t scale_adc(uint8_t channel, uint32_t maximum) {
    const uint16_t raw = hal::adc_read_10bit(channel);
    if (raw > cfg::ADC_MAX) {
        return maximum;
    }
    return static_cast<uint32_t>(raw) * maximum / cfg::ADC_MAX;
}

static bool modulated_on(uint8_t count, uint32_t duration_ms, uint32_t elapsed_ms) {
    // Zero disables modulation. Each half cycle needs at least one millisecond.
    return count == 0U or (2UL * count <= duration_ms and
        ((elapsed_ms * (2UL * count) / duration_ms) % 2UL) == 0UL);
}

static void set_buzzer(Crossing next) {
    if (state.audible == next) {
        return;
    }
    if (state.audible == Crossing::Ped1) {
        hal::buzzer_no_tone(cfg::PIN_BUZZER_PED1);
    } else if (state.audible == Crossing::Ped2) {
        hal::buzzer_no_tone(cfg::PIN_BUZZER_PED2);
    }
    state.audible = next;
    if (next == Crossing::Ped1) {
        hal::buzzer_tone(cfg::PIN_BUZZER_PED1, cfg::FREQ_BUZZER_1_HZ);
    } else if (next == Crossing::Ped2) {
        hal::buzzer_tone(cfg::PIN_BUZZER_PED2, cfg::FREQ_BUZZER_2_HZ);
    }
}

static bool has_conflict(uint16_t mask) {
    const bool road1_active = (mask & (cfg::M_R1_GREEN | cfg::M_R1_YELLOW)) not_eq 0U;
    const bool road2_active = (mask & (cfg::M_R2_GREEN | cfg::M_R2_YELLOW)) not_eq 0U;
    const bool ped1_walk = (mask & cfg::M_PED1_GREEN) != 0U;
    const bool ped2_walk = (mask & cfg::M_PED2_GREEN) != 0U;
    return (road1_active and road2_active) or (ped1_walk and ped2_walk) or
           (road1_active and ped1_walk) or (road2_active and ped2_walk);
}

static void apply_led_mask(uint16_t next) {
    if (state.fault || has_conflict(next)) {
        state.fault = true;
        next = cfg::M_ALL_RED;
        set_buzzer(Crossing::None);
    }

    const uint16_t falling = state.active_mask & static_cast<uint16_t>(~next);
    const uint16_t rising = next & static_cast<uint16_t>(~state.active_mask);
    // Disable outgoing indications before enabling any new indication.
    for (uint8_t i = 0U; i < cfg::NUM_LED_PINS; ++i) {
        if ((falling & (1U << i)) != 0U) {
            hal::gpio_write(cfg::LED_PINS[i], false);
        }
    }
    for (uint8_t i = 0U; i < cfg::NUM_LED_PINS; ++i) {
        if ((rising & (1U << i)) != 0U) {
            hal::gpio_write(cfg::LED_PINS[i], true);
        }
    }
    state.active_mask = next;
}

static void poll_buttons() {
    const bool ped1_pressed = not hal::gpio_read(cfg::PIN_BTN_PED1);
    const bool ped2_pressed = !hal::gpio_read(cfg::PIN_BTN_PED2);
    if (ped1_pressed and not state.ped1_was_pressed and state.walk not_eq Crossing::Ped1) {
        state.ped1_requested = true;
    }
    if (ped2_pressed && !state.ped2_was_pressed && state.walk != Crossing::Ped2) {
        state.ped2_requested = true;
    }
    state.ped1_was_pressed = ped1_pressed;
    state.ped2_was_pressed = ped2_pressed;
}

static void enter_phase(Phase next, uint32_t now_ms) {
    state.phase = next;
    state.started_ms = now_ms;
    state.walk = Crossing::None;
    state.modulation = 0U;
    state.duration_ms = cfg::ALL_RED_MS;
    set_buzzer(Crossing::None);

    if (next == Phase::Road1Green || next == Phase::Road2Green) {
        state.green_ms = cfg::MIN_GREEN_MS + scale_adc(
            cfg::ADC_CH_BASE_TIME, cfg::MAX_GREEN_MS - cfg::MIN_GREEN_MS);
        state.duration_ms = state.green_ms;
        state.modulation = static_cast<uint8_t>(scale_adc(
            cfg::ADC_CH_BUZZER_BEEP, cfg::MAX_MODULATION_COUNT));
        if (next == Phase::Road1Green and state.ped2_requested) {
            state.walk = Crossing::Ped2;
            state.ped2_requested = false;
        } else if (next == Phase::Road2Green && state.ped1_requested) {
            state.walk = Crossing::Ped1;
            state.ped1_requested = false;
        }
    } else if (next == Phase::Road1Yellow || next == Phase::Road2Yellow) {
        state.duration_ms = state.green_ms / 2UL;
        state.modulation = static_cast<uint8_t>(scale_adc(
            cfg::ADC_CH_YELLOW_BLNK, cfg::MAX_MODULATION_COUNT));
    }
}

static bool should_advance(uint32_t elapsed_ms) {
    if (elapsed_ms >= state.duration_ms) {
        return true;
    }
    if (elapsed_ms < cfg::MIN_GREEN_MS || state.walk != Crossing::None) {
        return false;
    }
    return (state.phase == Phase::Road1Green and state.ped1_requested) or
           (state.phase == Phase::Road2Green && state.ped2_requested);
}

static void render_outputs(uint32_t elapsed_ms) {
    uint16_t mask = cfg::M_ALL_RED;
    const bool on = modulated_on(state.modulation, state.duration_ms, elapsed_ms);
    switch (state.phase) {
        case Phase::AllRedToRoad1:
        case Phase::AllRedToRoad2:
            break;
        case Phase::Road1Green:
            mask = cfg::M_R1_GREEN | cfg::M_R2_RED | cfg::M_PED1_RED;
            mask |= state.walk == Crossing::Ped2 ? cfg::M_PED2_GREEN : cfg::M_PED2_RED;
            break;
        case Phase::Road2Green:
            mask = cfg::M_R1_RED | cfg::M_R2_GREEN | cfg::M_PED2_RED;
            mask |= state.walk == Crossing::Ped1 ? cfg::M_PED1_GREEN : cfg::M_PED1_RED;
            break;
        case Phase::Road1Yellow:
            mask = cfg::M_R2_RED | cfg::M_PED1_RED | cfg::M_PED2_RED;
            if (on) {
                mask |= cfg::M_R1_YELLOW;
            }
            break;
        case Phase::Road2Yellow:
            mask = cfg::M_R1_RED | cfg::M_PED1_RED | cfg::M_PED2_RED;
            if (on) {
                mask |= cfg::M_R2_YELLOW;
            }
            break;
    }
    apply_led_mask(mask);
    set_buzzer(on && !state.fault ? state.walk : Crossing::None);
}

} // namespace app

void setup() {
    app::set_buzzer(app::Crossing::None);
    app::state = {};
    for (uint8_t i = 0U; i < cfg::NUM_LED_PINS; ++i) {
        const uint8_t pin = cfg::LED_PINS[i];
        hal::gpio_set_output(pin);
        hal::gpio_write(pin, false);
    }
    hal::gpio_set_input_pullup(cfg::PIN_BTN_PED1);
    hal::gpio_set_input_pullup(cfg::PIN_BTN_PED2);
    hal::gpio_set_output(cfg::PIN_BUZZER_PED1);
    hal::gpio_set_output(cfg::PIN_BUZZER_PED2);
    hal::buzzer_no_tone(cfg::PIN_BUZZER_PED1);
    hal::buzzer_no_tone(cfg::PIN_BUZZER_PED2);

    app::enter_phase(app::Phase::AllRedToRoad1, hal::uptime_ms());
    app::render_outputs(0UL);
}

void loop() {
    if (app::state.fault) {
        return;
    }
    app::poll_buttons();
    const uint32_t now_ms = hal::uptime_ms();
    uint32_t elapsed_ms = now_ms - app::state.started_ms;
    if (app::should_advance(elapsed_ms)) {
        const uint8_t current = static_cast<uint8_t>(app::state.phase);
        const auto next = static_cast<app::Phase>((current + 1U) % 6U);
        app::enter_phase(next, now_ms);
        elapsed_ms = 0UL;
    }
    app::render_outputs(elapsed_ms);
}
