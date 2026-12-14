/**
 * @file cpp-017-reservoir-hysteresis.cpp
 * @brief Platform-agnostic industrial reservoir level control with hysteresis (CPP-017).
 *
 * Demonstrates typed-return helper functions, default arguments for standard
 * vs. high-capacity hysteresis thresholds, function overloading for redundant
 * sensor validation (digital floats vs. floats + analog transmitter), valve
 * interlocking, overflow discard, and buzzer silencing.
 */

#include <cstdint>

// -----------------------------------------------------------------------------
// Configuration Constants & Pin Map
// -----------------------------------------------------------------------------
namespace cfg {

// Default hysteresis thresholds (%)
constexpr uint8_t DEFAULT_LOW_TH      = 25U;
constexpr uint8_t DEFAULT_HIGH_TH     = 75U;
constexpr uint8_t DEFAULT_MAX_TH      = 90U;

// High-capacity profile thresholds (%)
constexpr uint8_t HIGH_CAP_LOW_TH     = 35U;
constexpr uint8_t HIGH_CAP_HIGH_TH    = 85U;
constexpr uint8_t HIGH_CAP_MAX_TH     = 92U;

constexpr uint8_t LEVEL_MAX_PCT       = 100U;

// Logical HAL pins (inputs use pull-ups: closed to GND reads LOW)
constexpr uint8_t PIN_START_PB        = 0U;  // NA
constexpr uint8_t PIN_STOP_PB         = 1U;  // NC (LOW = OK)
constexpr uint8_t PIN_EMERGENCY       = 2U;  // NC (LOW = OK)
constexpr uint8_t PIN_RESET_PB        = 3U;  // NA
constexpr uint8_t PIN_SILENCE_PB      = 4U;  // NA
constexpr uint8_t PIN_MODE_HIGH_CAP   = 5U;  // Selector (LOW = high capacity)
constexpr uint8_t PIN_SENSOR_LOW      = 6U;  // Float >= 20%
constexpr uint8_t PIN_SENSOR_HIGH     = 7U;  // Float >= 75%
constexpr uint8_t PIN_SENSOR_OVERFLOW = 8U;  // Float >= 90%

// Logical HAL outputs (active HIGH)
constexpr uint8_t PIN_INLET_VALVE     = 9U;
constexpr uint8_t PIN_DISCARD_VALVE   = 10U;
constexpr uint8_t PIN_FILL_LIGHT      = 11U;
constexpr uint8_t PIN_LEVEL_OK_LIGHT  = 12U;
constexpr uint8_t PIN_ALARM_LIGHT     = 13U;
constexpr uint8_t PIN_BUZZER          = 14U;

} // namespace cfg

// -----------------------------------------------------------------------------
// Platform-Agnostic Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

bool    gpio_read(uint8_t pin);
void    gpio_write(uint8_t pin, bool level);
void    gpio_set_input_pullup(uint8_t pin);
void    gpio_set_output(uint8_t pin);
uint8_t read_level_percent();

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

// Overload 1: digital float switch physical consistency.
static bool check_sensors(bool s_low, bool s_high, bool s_overflow) {
    if (s_high && !s_low) {
        return false;
    }
    if (s_overflow && (!s_high || !s_low)) {
        return false;
    }
    return true;
}

// Overload 2: digital floats + analog level transmitter range check.
static bool check_sensors(uint8_t level_pct, bool s_low, bool s_high, bool s_overflow) {
    if (level_pct > cfg::LEVEL_MAX_PCT) {
        return false;
    }
    return check_sensors(s_low, s_high, s_overflow);
}

// Evaluate next automatic state with default thresholds for standard mode.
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
    // Break-before-make interlocking prevents both valves being open together.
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
