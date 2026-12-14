/**
 * @file cpp-015-arduino-pneumatic-station.cpp
 * @brief Arduino Uno variant of the CPP-015 pneumatic sequence.
 *
 * Inputs use INPUT_PULLUP with contacts wired to GND. Coil and indicator
 * commands are active high. The pin map is documented in README.md.
 */

#include <Arduino.h>

namespace hal {
bool gpio_read(uint8_t pin) { return digitalRead(pin) == HIGH; }
void gpio_write(uint8_t pin, bool level) { digitalWrite(pin, level ? HIGH : LOW); }
void gpio_set_input_pullup(uint8_t pin) { pinMode(pin, INPUT_PULLUP); }
void gpio_set_output(uint8_t pin) { pinMode(pin, OUTPUT); }
uint32_t uptime_ms() { return millis(); }
} // namespace hal

namespace app {

constexpr uint8_t PIN_SENSOR_A0 = 2U;
constexpr uint8_t PIN_SENSOR_A1 = 3U;
constexpr uint8_t PIN_SENSOR_B0 = 4U;
constexpr uint8_t PIN_SENSOR_B1 = 5U;
constexpr uint8_t PIN_MODE_BIT0 = 6U;
constexpr uint8_t PIN_MODE_BIT1 = 7U;
constexpr uint8_t PIN_MODE_BIT2 = 8U;
constexpr uint8_t PIN_MODE_BIT3 = 9U;
constexpr uint8_t PIN_EMERGENCY = 12U;
constexpr uint8_t PIN_START_PB  = 10U;
constexpr uint8_t PIN_STOP_PB   = 11U;
constexpr uint8_t PIN_RESET_PB  = A0;

constexpr uint8_t PIN_VALVE_A_EXT = A1;
constexpr uint8_t PIN_VALVE_A_RET = A2;
constexpr uint8_t PIN_VALVE_B_EXT = A3;
constexpr uint8_t PIN_VALVE_B_RET = A4;
constexpr uint8_t PIN_RUN_LIGHT   = A5;
constexpr uint8_t PIN_FAULT_LIGHT = LED_BUILTIN;

constexpr uint32_t DWELL_TIME_MS = 500UL;
constexpr uint32_t MOVE_TIMEOUT_MS = 3000UL;

enum SequenceMode : uint8_t {
    Mode_A_B_A_B = 0U, // A+ B+ A- B-
    Mode_Sim_Ext = 1U, // (A+ B+) A- B-
    Mode_Sim_Ret = 2U, // A+ B+ (A- B-)
    Mode_A_A_B_B = 3U, // A+ A- B+ B-
};

enum class MachineState : uint8_t { Idle, Step1, Step2, Step3, Step4, Fault };
enum class FaultCode : uint8_t { None, Emergency, SensorConflict, Timeout, InvalidMode };
enum class Motion : uint8_t { Off, AExt, ARet, BExt, BRet, BothExt, BothRet };

struct Step {
    Motion motion;
    MachineState next;
};

struct Inputs {
    bool a0;
    bool a1;
    bool b0;
    bool b1;
    bool start;
    bool stop_ok;
    bool emergency_ok;
    bool reset;
};

struct StationState {
    MachineState state;
    SequenceMode active_mode;
    FaultCode fault_reason;
    uint32_t step_start_ms;
    uint32_t dwell_start_ms;
    bool dwelling;
    bool start_was_pressed;
    bool reset_was_pressed;
};

static StationState g_station;

static Inputs read_inputs() {
    return {
        !hal::gpio_read(PIN_SENSOR_A0), !hal::gpio_read(PIN_SENSOR_A1),
        !hal::gpio_read(PIN_SENSOR_B0), !hal::gpio_read(PIN_SENSOR_B1),
        !hal::gpio_read(PIN_START_PB), !hal::gpio_read(PIN_STOP_PB),
        !hal::gpio_read(PIN_EMERGENCY), !hal::gpio_read(PIN_RESET_PB)
    };
}

static uint8_t read_mode_selector() {
    uint8_t mode = 0U;
    if (!hal::gpio_read(PIN_MODE_BIT0)) mode |= 1U;
    if (!hal::gpio_read(PIN_MODE_BIT1)) mode |= 2U;
    if (!hal::gpio_read(PIN_MODE_BIT2)) mode |= 4U;
    if (!hal::gpio_read(PIN_MODE_BIT3)) mode |= 8U;
    return mode;
}

// Keep the movement and its successor together so the outputs always
// describe the state after the current scan's transition.
static Step select_step(MachineState state, SequenceMode mode) {
    switch (state) {
        case MachineState::Step1:
            return {mode == Mode_Sim_Ext ? Motion::BothExt : Motion::AExt, MachineState::Step2};
        case MachineState::Step2:
            return {mode == Mode_Sim_Ext || mode == Mode_A_A_B_B ? Motion::ARet : Motion::BExt,
                    MachineState::Step3};
        case MachineState::Step3:
            switch (mode) {
                case Mode_A_B_A_B: return {Motion::ARet, MachineState::Step4};
                case Mode_Sim_Ext: return {Motion::BRet, MachineState::Idle};
                case Mode_Sim_Ret: return {Motion::BothRet, MachineState::Idle};
                case Mode_A_A_B_B: return {Motion::BExt, MachineState::Step4};
                default: return {Motion::Off, MachineState::Fault};
            }
        case MachineState::Step4:
            if (mode == Mode_A_B_A_B || mode == Mode_A_A_B_B) {
                return {Motion::BRet, MachineState::Idle};
            }
            return {Motion::Off, MachineState::Fault};
        case MachineState::Idle:
        case MachineState::Fault:
            return {Motion::Off, state};
        default:
            return {Motion::Off, MachineState::Fault};
    }
}

static bool target_reached(Motion motion, const Inputs& in) {
    switch (motion) {
        case Motion::AExt: return in.a1;
        case Motion::ARet: return in.a0;
        case Motion::BExt: return in.b1;
        case Motion::BRet: return in.b0;
        case Motion::BothExt: return in.a1 && in.b1;
        case Motion::BothRet: return in.a0 && in.b0;
        default: return false;
    }
}

static void enter_state(StationState& st, MachineState state, uint32_t now_ms) {
    st.state = state;
    st.step_start_ms = now_ms;
    st.dwelling = false;
}

static void enter_fault(StationState& st, FaultCode fault) {
    st.state = MachineState::Fault;
    st.fault_reason = fault;
    st.dwelling = false;
}

static void update_state(StationState& st, const Inputs& in, uint32_t now_ms) {
    const bool start_pressed = in.start && !st.start_was_pressed;
    const bool reset_pressed = in.reset && !st.reset_was_pressed;
    st.start_was_pressed = in.start;
    st.reset_was_pressed = in.reset;

    if (!in.emergency_ok) {
        enter_fault(st, FaultCode::Emergency);
        return;
    }
    if ((in.a0 && in.a1) || (in.b0 && in.b1)) {
        // Preserve the higher-priority emergency until a successful Reset.
        if (st.fault_reason != FaultCode::Emergency) {
            enter_fault(st, FaultCode::SensorConflict);
        }
        return;
    }

    if (st.state == MachineState::Fault) {
        if (reset_pressed) {
            st.fault_reason = FaultCode::None;
            enter_state(st, MachineState::Idle, now_ms);
        }
        return;
    }
    if (!in.stop_ok) {
        enter_state(st, MachineState::Idle, now_ms);
        return;
    }
    if (st.state == MachineState::Idle) {
        if (start_pressed && in.a0 && in.b0 && !in.a1 && !in.b1) {
            const uint8_t mode = read_mode_selector();
            if (mode > Mode_A_A_B_B) {
                enter_fault(st, FaultCode::InvalidMode);
            } else {
                st.active_mode = static_cast<SequenceMode>(mode);
                enter_state(st, MachineState::Step1, now_ms);
            }
        }
        return;
    }

    const Step step = select_step(st.state, st.active_mode);
    if (step.motion == Motion::Off) {
        enter_fault(st, FaultCode::InvalidMode);
        return;
    }

    const uint32_t elapsed_ms = now_ms - st.step_start_ms;
    if (!target_reached(step.motion, in)) {
        st.dwelling = false;
        if (elapsed_ms >= MOVE_TIMEOUT_MS) {
            enter_fault(st, FaultCode::Timeout);
        }
    } else if (!st.dwelling) {
        if (elapsed_ms > MOVE_TIMEOUT_MS) {
            enter_fault(st, FaultCode::Timeout);
        } else {
            st.dwelling = true;
            st.dwell_start_ms = now_ms;
        }
    } else if (now_ms - st.dwell_start_ms >= DWELL_TIME_MS) {
        enter_state(st, step.next, now_ms);
    }
}

constexpr uint8_t coil_pins[] = {
    PIN_VALVE_A_EXT, PIN_VALVE_A_RET, PIN_VALVE_B_EXT, PIN_VALVE_B_RET,
};

static void apply_coils(Motion motion) {
    const bool req_a_ext = motion == Motion::AExt || motion == Motion::BothExt;
    const bool req_a_ret = motion == Motion::ARet || motion == Motion::BothRet;
    const bool req_b_ext = motion == Motion::BExt || motion == Motion::BothExt;
    const bool req_b_ret = motion == Motion::BRet || motion == Motion::BothRet;
    const bool enabled[] = {
        req_a_ext && !req_a_ret, req_a_ret && !req_a_ext,
        req_b_ext && !req_b_ret, req_b_ret && !req_b_ext,
    };
    constexpr uint8_t coil_count = sizeof(coil_pins) / sizeof(coil_pins[0]);
    // Clear old commands before asserting new ones, even on a direction reversal.
    for (uint8_t i = 0U; i < coil_count; ++i) {
        if (!enabled[i]) hal::gpio_write(coil_pins[i], false);
    }
    for (uint8_t i = 0U; i < coil_count; ++i) {
        if (enabled[i]) hal::gpio_write(coil_pins[i], true);
    }
}

static void station_init() {
    constexpr uint8_t input_pins[] = {
        PIN_SENSOR_A0, PIN_SENSOR_A1, PIN_SENSOR_B0, PIN_SENSOR_B1,
        PIN_MODE_BIT0, PIN_MODE_BIT1, PIN_MODE_BIT2, PIN_MODE_BIT3,
        PIN_START_PB, PIN_STOP_PB, PIN_EMERGENCY, PIN_RESET_PB,
    };
    constexpr uint8_t indicator_pins[] = {PIN_RUN_LIGHT, PIN_FAULT_LIGHT};
    for (const uint8_t pin : coil_pins) {
        hal::gpio_write(pin, false);
        hal::gpio_set_output(pin);
    }
    for (const uint8_t pin : indicator_pins) {
        hal::gpio_write(pin, false);
        hal::gpio_set_output(pin);
    }
    for (const uint8_t pin : input_pins) {
        hal::gpio_set_input_pullup(pin);
    }
    g_station = StationState{};
    // A held button at startup must be released before it can issue a command.
    g_station.start_was_pressed = !hal::gpio_read(PIN_START_PB);
    g_station.reset_was_pressed = !hal::gpio_read(PIN_RESET_PB);
}

static void station_step() {
    const uint32_t now_ms = hal::uptime_ms();
    const Inputs in = read_inputs();
    update_state(g_station, in, now_ms);
    const Motion motion = select_step(g_station.state, g_station.active_mode).motion;
    apply_coils(motion);

    hal::gpio_write(PIN_RUN_LIGHT, motion != Motion::Off);
    // The Uno shares the built-in LED between general faults and timeouts.
    hal::gpio_write(PIN_FAULT_LIGHT, g_station.state == MachineState::Fault);
}

} // namespace app

void setup() {
    app::station_init();
}

void loop() {
    app::station_step();
}
