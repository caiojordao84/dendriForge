/**
 * @file cpp-012-arduino-conveyor-belt.cpp
 * @brief Arduino-targeted conveyor belt with piece counting (CPP-012).
 *
 * Mirrors the deterministic if, switch, case, default, break, grouped cases,
 * rising-edge detection, and batch-limit lockout behavior of
 * cpp-012-conveyor-belt.cpp using the Arduino core API.
 *
 * Inputs are wired to GND and read with INPUT_PULLUP: an asserted input
 * reads LOW. Stop_PB and Emergency_Stop are normally-closed (NF), so they
 * read LOW in their safe (non-activated) state.
 */

#include <Arduino.h>
#include <stdint.h>
#include <stddef.h>

// -----------------------------------------------------------------------------
// Hardware Pins & Configuration
// -----------------------------------------------------------------------------
constexpr uint8_t  PIN_SENSOR_IN    = 2U;   // Entry photoelectric sensor (NA, to GND)
constexpr uint8_t  PIN_SENSOR_OUT   = 3U;   // Exit photoelectric sensor (NA, to GND)
constexpr uint8_t  PIN_START_PB     = 4U;   // Start push button (NA, to GND)
constexpr uint8_t  PIN_STOP_PB      = 5U;   // Stop push button (NF, to GND)
constexpr uint8_t  PIN_EMERGENCY    = 6U;   // Emergency stop (NF, to GND)
constexpr uint8_t  PIN_RESET_PB     = 7U;   // Reset push button (NA, to GND)

constexpr uint8_t  PIN_MOTOR_1      = 8U;   // Entry conveyor motor
constexpr uint8_t  PIN_MOTOR_2      = 9U;   // Exit conveyor motor
constexpr uint8_t  PIN_LIGHT_GREEN  = 10U;  // System running indicator
constexpr uint8_t  PIN_LIGHT_RED    = 11U;  // System stopped indicator
constexpr uint8_t  PIN_LIGHT_ALARM  = 12U;  // Fault or batch full indicator

constexpr uint16_t STORAGE_MAX      = 15U;  // Batch limit
constexpr uint32_t SCAN_PERIOD_MS   = 20UL; // Minimum scan period (debounce)

// -----------------------------------------------------------------------------
// Conveyor State Machine
// -----------------------------------------------------------------------------
enum class State : uint8_t {
    Idle       = 0U,
    Running    = 1U,
    BatchFull  = 2U,
    Fault      = 3U
};

struct ConveyorState {
    State      state;
    uint16_t   piece_count;
    bool       sensor_in_prev;
    bool       sensor_out_prev;
    bool       start_pressed;
    bool       stop_active;
    bool       emergency_ok;
    bool       reset_pressed;
    uint32_t   last_scan_ms;
};

static ConveyorState g_conv = {
    State::Idle,
    0U,
    false,
    false,
    false,
    false,
    true,
    false,
    0UL
};

// -----------------------------------------------------------------------------
// Input reading (LOW = asserted due to INPUT_PULLUP + wiring to GND)
// -----------------------------------------------------------------------------
static bool read_sensor_in()  { return digitalRead(PIN_SENSOR_IN)  == LOW; }
static bool read_sensor_out() { return digitalRead(PIN_SENSOR_OUT) == LOW; }
static bool read_start_pb()   { return digitalRead(PIN_START_PB)   == LOW; }
static bool read_stop_pb()    { return digitalRead(PIN_STOP_PB)    == LOW; }  // NF: LOW=safe
static bool read_emergency()  { return digitalRead(PIN_EMERGENCY)  == LOW; }  // NF: LOW=OK
static bool read_reset_pb()   { return digitalRead(PIN_RESET_PB)   == LOW; }

// -----------------------------------------------------------------------------
// Rising-edge detection (one count per edge, even with prolonged pulses)
// -----------------------------------------------------------------------------

static bool rising_edge(bool current, bool& prev) {
    const bool edge = current && !prev;
    prev = current;
    return edge;
}

// -----------------------------------------------------------------------------
// State transitions and counting (switch / case / default / break)
// -----------------------------------------------------------------------------

static void update_state(ConveyorState& conv, uint32_t now_ms) {
    const bool sensor_in  = read_sensor_in();
    const bool sensor_out = read_sensor_out();

    const bool edge_in  = rising_edge(sensor_in,  conv.sensor_in_prev);
    const bool edge_out = rising_edge(sensor_out, conv.sensor_out_prev);

    conv.start_pressed  = read_start_pb();
    conv.stop_active    = !read_stop_pb();   // NF: LOW=safe (not pressed), HIGH=pressed
    conv.emergency_ok   = read_emergency();  // NF: LOW=OK (not activated), HIGH=fault
    conv.reset_pressed  = read_reset_pb();

    // Global safety override: Emergency_Stop (NF) -> FAULT when not OK.
    if (!conv.emergency_ok) {
        conv.state = State::Fault;
    }

    // Counter reset
    if (conv.reset_pressed) {
        conv.piece_count = 0U;
    }

    // State machine transitions and counting
    switch (conv.state) {
        case State::Idle:
            if (conv.start_pressed && !conv.stop_active && conv.emergency_ok) {
                if (conv.piece_count >= STORAGE_MAX) {
                    conv.state = State::BatchFull;
                } else {
                    conv.state = State::Running;
                }
            }
            break;

        case State::Running:
            if (edge_in && conv.piece_count < STORAGE_MAX) {
                conv.piece_count += 1U;
            }
            if (edge_out && conv.piece_count > 0U) {
                conv.piece_count -= 1U;
            }
            if (conv.stop_active) {
                conv.state = State::Idle;
            } else if (conv.piece_count >= STORAGE_MAX) {
                conv.state = State::BatchFull;
            }
            break;

        case State::BatchFull:
            // Conveyor 1 stopped; only exit counting is allowed
            if (edge_out && conv.piece_count > 0U) {
                conv.piece_count -= 1U;
            }
            if (conv.stop_active) {
                conv.state = State::Idle;
            } else if (conv.piece_count < STORAGE_MAX) {
                conv.state = State::Running;
            }
            break;

        case State::Fault:
            // Requires Emergency_Stop released (OK) and Reset_PB pressed
            if (conv.emergency_ok && conv.reset_pressed) {
                conv.state = State::Idle;
            }
            break;

        default:
            // Safe fallback for any unexpected state
            conv.state = State::Fault;
            break;
    }

    // Storage level flags
    const bool storage_empty = (conv.piece_count <= 0U);

    // Output control with grouped cases (switch on state)
    switch (conv.state) {
        case State::Idle:
        case State::Fault:
            digitalWrite(PIN_MOTOR_1, LOW);
            digitalWrite(PIN_MOTOR_2, LOW);
            digitalWrite(PIN_LIGHT_GREEN, LOW);
            digitalWrite(PIN_LIGHT_RED, HIGH);
            digitalWrite(PIN_LIGHT_ALARM,
                         conv.state == State::Fault ? HIGH : LOW);
            break;

        case State::Running:
            digitalWrite(PIN_MOTOR_1, HIGH);
            digitalWrite(PIN_MOTOR_2, storage_empty ? LOW : HIGH);
            digitalWrite(PIN_LIGHT_GREEN, HIGH);
            digitalWrite(PIN_LIGHT_RED, LOW);
            digitalWrite(PIN_LIGHT_ALARM, LOW);
            break;

        case State::BatchFull:
            digitalWrite(PIN_MOTOR_1, LOW);
            digitalWrite(PIN_MOTOR_2, storage_empty ? LOW : HIGH);
            digitalWrite(PIN_LIGHT_GREEN, HIGH);
            digitalWrite(PIN_LIGHT_RED, LOW);
            digitalWrite(PIN_LIGHT_ALARM, HIGH);
            break;

        default:
            digitalWrite(PIN_MOTOR_1, LOW);
            digitalWrite(PIN_MOTOR_2, LOW);
            digitalWrite(PIN_LIGHT_GREEN, LOW);
            digitalWrite(PIN_LIGHT_RED, HIGH);
            digitalWrite(PIN_LIGHT_ALARM, HIGH);
            break;
    }

    conv.last_scan_ms = now_ms;
}

// -----------------------------------------------------------------------------
// Public API
// -----------------------------------------------------------------------------

static void conveyor_init() {
    g_conv = ConveyorState{};
    g_conv.state = State::Idle;
    g_conv.emergency_ok = true;

    pinMode(PIN_SENSOR_IN,  INPUT_PULLUP);
    pinMode(PIN_SENSOR_OUT, INPUT_PULLUP);
    pinMode(PIN_START_PB,   INPUT_PULLUP);
    pinMode(PIN_STOP_PB,    INPUT_PULLUP);
    pinMode(PIN_EMERGENCY,  INPUT_PULLUP);
    pinMode(PIN_RESET_PB,   INPUT_PULLUP);

    pinMode(PIN_MOTOR_1,    OUTPUT);
    pinMode(PIN_MOTOR_2,    OUTPUT);
    pinMode(PIN_LIGHT_GREEN,OUTPUT);
    pinMode(PIN_LIGHT_RED,  OUTPUT);
    pinMode(PIN_LIGHT_ALARM,OUTPUT);

    digitalWrite(PIN_MOTOR_1,    LOW);
    digitalWrite(PIN_MOTOR_2,    LOW);
    digitalWrite(PIN_LIGHT_GREEN,LOW);
    digitalWrite(PIN_LIGHT_RED,  HIGH);
    digitalWrite(PIN_LIGHT_ALARM,LOW);
}

static void conveyor_step(uint32_t now_ms) {
    if ((now_ms - g_conv.last_scan_ms) < SCAN_PERIOD_MS) {
        return;
    }
    update_state(g_conv, now_ms);
}

// -----------------------------------------------------------------------------
// Entry Points
// -----------------------------------------------------------------------------

void setup() {
    conveyor_init();
}

void loop() {
    conveyor_step(millis());
}
