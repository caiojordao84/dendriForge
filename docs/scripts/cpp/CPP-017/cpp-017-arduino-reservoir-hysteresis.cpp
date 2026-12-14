/**
 * @file cpp-017-arduino-reservoir-hysteresis.cpp
 * @brief Arduino Uno variant of the CPP-017 industrial reservoir level control.
 *
 * Inputs use INPUT_PULLUP wired to GND (LOW = asserted; Stop_PB and
 * Emergency_Stop are NC so LOW = normal operation). Analog level is read from
 * A0 (0..1000 counts -> 0..100%; counts > 1000 report out-of-range 101%).
 */

#include <Arduino.h>
#include <stdint.h>

// -----------------------------------------------------------------------------
// Configuration Constants & Arduino Uno Pin Map
// -----------------------------------------------------------------------------
namespace cfg {

constexpr uint8_t DEFAULT_LOW_TH      = 25U;
constexpr uint8_t DEFAULT_HIGH_TH     = 75U;
constexpr uint8_t DEFAULT_MAX_TH      = 90U;

constexpr uint8_t HIGH_CAP_LOW_TH     = 35U;
constexpr uint8_t HIGH_CAP_HIGH_TH    = 85U;
constexpr uint8_t HIGH_CAP_MAX_TH     = 92U;

constexpr uint8_t LEVEL_MAX_PCT       = 100U;
constexpr uint16_t ADC_SCALE_MAX      = 1000U;

// Arduino Uno digital inputs (INPUT_PULLUP)
constexpr uint8_t PIN_START_PB        = 2U;  // D2 (PD2), NA
constexpr uint8_t PIN_STOP_PB         = 3U;  // D3 (PD3), NC
constexpr uint8_t PIN_EMERGENCY       = 4U;  // D4 (PD4), NC
constexpr uint8_t PIN_RESET_PB        = 5U;  // D5 (PD5), NA
constexpr uint8_t PIN_SILENCE_PB      = 6U;  // D6 (PD6), NA
constexpr uint8_t PIN_MODE_HIGH_CAP   = 7U;  // D7 (PD7), selector
constexpr uint8_t PIN_SENSOR_LOW      = 8U;  // D8 (PB0), float >= 20%
constexpr uint8_t PIN_SENSOR_HIGH     = 9U;  // D9 (PB1), float >= 75%
constexpr uint8_t PIN_SENSOR_OVERFLOW = 10U; // D10 (PB2), float >= 90%

// Analog level transmitter input
constexpr uint8_t PIN_LEVEL_ADC       = A0;

// Arduino Uno outputs (active HIGH)
constexpr uint8_t PIN_INLET_VALVE     = 11U; // D11 (PB3)
constexpr uint8_t PIN_DISCARD_VALVE   = 12U; // D12 (PB4)
constexpr uint8_t PIN_FILL_LIGHT      = A1;  // PC1
constexpr uint8_t PIN_LEVEL_OK_LIGHT  = A2;  // PC2
constexpr uint8_t PIN_ALARM_LIGHT     = A3;  // PC3
constexpr uint8_t PIN_BUZZER          = A4;  // PC4

} // namespace cfg

// -----------------------------------------------------------------------------
// Arduino Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

bool gpio_read(uint8_t pin) { return digitalRead(pin) == HIGH; }
void gpio_write(uint8_t pin, bool level) { digitalWrite(pin, level ? HIGH : LOW); }
void gpio_set_input_pullup(uint8_t pin) { pinMode(pin, INPUT_PULLUP); }
void gpio_set_output(uint8_t pin) { pinMode(pin, OUTPUT); }

static uint8_t adc_to_level_pct(uint16_t raw) {
    if (raw > cfg::ADC_SCALE_MAX) {
        return static_cast<uint8_t>(cfg::LEVEL_MAX_PCT + 1U);
    }
    return static_cast<uint8_t>((raw + 5U) / 10U);
}

uint8_t read_level_percent() {
    const int raw = analogRead(cfg::PIN_LEVEL_ADC);
    if (raw < 0) {
        return static_cast<uint8_t>(cfg::LEVEL_MAX_PCT + 1U);
    }
    return adc_to_level_pct(static_cast<uint16_t>(raw));
}

} // namespace hal

// -----------------------------------------------------------------------------
// Reservoir Control Logic
// -----------------------------------------------------------------------------
namespace app {

enum class TankState : uint8_t {
    Idle = 0U,
    Filling,
    Holding,
    Discarding,
    FaultSensor,
    FaultEmergency
};

struct Inputs {
    bool    start;
    bool    stop_ok;
    bool    emergency_ok;
    bool    reset;
    bool    silence;
    bool    mode_high_capacity;
    uint8_t level_pct;
    bool    s_low;
    bool    s_high;
    bool    s_overflow;
};

struct Outputs {
    bool inlet_valve;
    bool discard_valve;
    bool fill_light;
    bool level_ok_light;
    bool alarm_light;
    bool buzzer;
};

struct TankController {
    TankState state;
    bool      alarm_silenced;
    bool      start_prev;
    bool      reset_prev;
    bool      silence_prev;
};

static TankController g_tank;

static Inputs read_inputs() {
    Inputs in = {};
    in.start              = !hal::gpio_read(cfg::PIN_START_PB);
    in.stop_ok            = !hal::gpio_read(cfg::PIN_STOP_PB);
    in.emergency_ok       = !hal::gpio_read(cfg::PIN_EMERGENCY);
    in.reset              = !hal::gpio_read(cfg::PIN_RESET_PB);
    in.silence            = !hal::gpio_read(cfg::PIN_SILENCE_PB);
    in.mode_high_capacity = !hal::gpio_read(cfg::PIN_MODE_HIGH_CAP);
    in.level_pct          = hal::read_level_percent();
    in.s_low              = !hal::gpio_read(cfg::PIN_SENSOR_LOW);
    in.s_high             = !hal::gpio_read(cfg::PIN_SENSOR_HIGH);
    in.s_overflow         = !hal::gpio_read(cfg::PIN_SENSOR_OVERFLOW);
    return in;
}

static bool check_sensors(bool s_low, bool s_high, bool s_overflow) {
    if (s_high && !s_low) {
        return false;
    }
    if (s_overflow && (!s_high || !s_low)) {
        return false;
    }
    return true;
}

static bool check_sensors(uint8_t level_pct, bool s_low, bool s_high, bool s_overflow) {
    if (level_pct > cfg::LEVEL_MAX_PCT) {
        return false;
    }
    return check_sensors(s_low, s_high, s_overflow);
}

static TankState evaluate_hysteresis(TankState current,
                                     uint8_t level_pct,
                                     bool s_overflow,
                                     uint8_t low_th  = cfg::DEFAULT_LOW_TH,
                                     uint8_t high_th = cfg::DEFAULT_HIGH_TH,
                                     uint8_t max_th  = cfg::DEFAULT_MAX_TH) {
    if (level_pct >= max_th || s_overflow) {
        return TankState::Discarding;
    }
    if (current == TankState::Discarding) {
        if (level_pct > high_th) {
            return TankState::Discarding;
        }
        return (level_pct < low_th) ? TankState::Filling : TankState::Holding;
    }
    if (level_pct < low_th) {
        return TankState::Filling;
    }
    if (level_pct >= high_th) {
        return TankState::Holding;
    }
    return (current == TankState::Filling) ? TankState::Filling : TankState::Holding;
}

static void update_controller(TankController& st, const Inputs& in) {
    const bool start_edge = in.start && !st.start_prev;
    const bool reset_edge = in.reset && !st.reset_prev;
    const bool silence_edge = in.silence && !st.silence_prev;
    st.start_prev = in.start;
    st.reset_prev = in.reset;
    st.silence_prev = in.silence;

    const bool sensors_ok = check_sensors(in.level_pct, in.s_low, in.s_high, in.s_overflow);

    if (!in.emergency_ok) {
        if (st.state != TankState::FaultEmergency) {
            st.alarm_silenced = false;
        }
        st.state = TankState::FaultEmergency;
        return;
    }

    if (st.state == TankState::FaultEmergency) {
        if (reset_edge) {
            st.alarm_silenced = false;
            st.state = sensors_ok ? TankState::Idle : TankState::FaultSensor;
        } else if (silence_edge) {
            st.alarm_silenced = true;
        }
        return;
    }

    if (!sensors_ok) {
        if (st.state != TankState::FaultSensor) {
            st.alarm_silenced = false;
            st.state = TankState::FaultSensor;
        } else if (silence_edge) {
            st.alarm_silenced = true;
        }
        return;
    }

    if (st.state == TankState::FaultSensor) {
        if (reset_edge) {
            st.alarm_silenced = false;
            st.state = TankState::Idle;
        } else if (silence_edge) {
            st.alarm_silenced = true;
        }
        return;
    }

    if (!in.stop_ok) {
        st.state = TankState::Idle;
        st.alarm_silenced = false;
        return;
    }

    if (st.state == TankState::Idle) {
        if (start_edge) {
            const TankState next = in.mode_high_capacity
                ? evaluate_hysteresis(TankState::Idle, in.level_pct, in.s_overflow,
                                      cfg::HIGH_CAP_LOW_TH, cfg::HIGH_CAP_HIGH_TH, cfg::HIGH_CAP_MAX_TH)
                : evaluate_hysteresis(TankState::Idle, in.level_pct, in.s_overflow);
            st.alarm_silenced = false;
            st.state = next;
        }
        return;
    }

    const TankState next = in.mode_high_capacity
        ? evaluate_hysteresis(st.state, in.level_pct, in.s_overflow,
                              cfg::HIGH_CAP_LOW_TH, cfg::HIGH_CAP_HIGH_TH, cfg::HIGH_CAP_MAX_TH)
        : evaluate_hysteresis(st.state, in.level_pct, in.s_overflow);

    if (next == TankState::Discarding && st.state != TankState::Discarding) {
        st.alarm_silenced = false;
    } else if (next != TankState::Discarding && st.state == TankState::Discarding) {
        st.alarm_silenced = false;
    } else if (next == TankState::Discarding && silence_edge) {
        st.alarm_silenced = true;
    }
    st.state = next;
}

static Outputs compute_outputs(const TankController& st) {
    Outputs out = {};
    switch (st.state) {
        case TankState::Filling:
            out.inlet_valve = true;
            out.fill_light = true;
            break;
        case TankState::Holding:
            out.level_ok_light = true;
            break;
        case TankState::Discarding:
            out.discard_valve = true;
            out.alarm_light = true;
            out.buzzer = !st.alarm_silenced;
            break;
        case TankState::FaultSensor:
        case TankState::FaultEmergency:
            out.alarm_light = true;
            out.buzzer = !st.alarm_silenced;
            break;
        case TankState::Idle:
        default:
            break;
    }
    return out;
}

static void apply_outputs(const Outputs& out) {
    if (!out.inlet_valve) {
        hal::gpio_write(cfg::PIN_INLET_VALVE, false);
    }
    if (!out.discard_valve) {
        hal::gpio_write(cfg::PIN_DISCARD_VALVE, false);
    }
    if (out.inlet_valve && !out.discard_valve) {
        hal::gpio_write(cfg::PIN_INLET_VALVE, true);
    }
    if (out.discard_valve && !out.inlet_valve) {
        hal::gpio_write(cfg::PIN_DISCARD_VALVE, true);
    }

    hal::gpio_write(cfg::PIN_FILL_LIGHT, out.fill_light);
    hal::gpio_write(cfg::PIN_LEVEL_OK_LIGHT, out.level_ok_light);
    hal::gpio_write(cfg::PIN_ALARM_LIGHT, out.alarm_light);
    hal::gpio_write(cfg::PIN_BUZZER, out.buzzer);
}

static void tank_init() {
    constexpr uint8_t input_pins[] = {
        cfg::PIN_START_PB, cfg::PIN_STOP_PB, cfg::PIN_EMERGENCY,
        cfg::PIN_RESET_PB, cfg::PIN_SILENCE_PB, cfg::PIN_MODE_HIGH_CAP,
        cfg::PIN_SENSOR_LOW, cfg::PIN_SENSOR_HIGH, cfg::PIN_SENSOR_OVERFLOW,
    };
    constexpr uint8_t output_pins[] = {
        cfg::PIN_INLET_VALVE, cfg::PIN_DISCARD_VALVE,
        cfg::PIN_FILL_LIGHT, cfg::PIN_LEVEL_OK_LIGHT,
        cfg::PIN_ALARM_LIGHT, cfg::PIN_BUZZER,
    };

    for (const uint8_t pin : output_pins) {
        hal::gpio_write(pin, false);
        hal::gpio_set_output(pin);
    }
    for (const uint8_t pin : input_pins) {
        hal::gpio_set_input_pullup(pin);
    }

    g_tank = TankController{};
    g_tank.start_prev   = !hal::gpio_read(cfg::PIN_START_PB);
    g_tank.reset_prev   = !hal::gpio_read(cfg::PIN_RESET_PB);
    g_tank.silence_prev = !hal::gpio_read(cfg::PIN_SILENCE_PB);
}

static void tank_step() {
    const Inputs in = read_inputs();
    update_controller(g_tank, in);
    const Outputs out = compute_outputs(g_tank);
    apply_outputs(out);
}

} // namespace app

void setup() {
    app::tank_init();
}

void loop() {
    app::tank_step();
}
