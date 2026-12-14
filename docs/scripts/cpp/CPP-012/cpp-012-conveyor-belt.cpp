/**
 * @file cpp-012-conveyor-belt.cpp
 * @brief Platform-agnostic conveyor belt with piece counting (CPP-012).
 *
 * Demonstrates lexical coverage of if, switch, case, default, break,
 * grouped cases, rising-edge detection, and batch-limit lockout. Exactly
 * one count per sensor edge (even with prolonged pulses), and the belt
 * stops when the batch limit is reached.
 *
 * Inputs are wired to GND and read with INPUT_PULLUP: an asserted input
 * reads LOW. Stop_PB and Emergency_Stop are normally-closed (NF), so they
 * read LOW in their safe (non-activated) state.
 */

#include <cstdint>
#include <cstddef>

// -----------------------------------------------------------------------------
// Configuration
// -----------------------------------------------------------------------------
namespace cfg {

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

} // namespace cfg

// -----------------------------------------------------------------------------
// Platform-Agnostic Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

bool     gpio_read(uint8_t pin);
void     gpio_write(uint8_t pin, bool level);
void     gpio_set_input_pullup(uint8_t pin);
void     gpio_set_output(uint8_t pin);
uint32_t uptime_ms();

} // namespace hal

// -----------------------------------------------------------------------------
// Conveyor State Machine
// -----------------------------------------------------------------------------
namespace app {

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
    // Read inputs (LOW = asserted, because of INPUT_PULLUP + wiring to GND).
    const bool sensor_in  = hal::gpio_read(cfg::PIN_SENSOR_IN);
    const bool sensor_out = hal::gpio_read(cfg::PIN_SENSOR_OUT);

    const bool edge_in  = rising_edge(sensor_in,  conv.sensor_in_prev);
    const bool edge_out = rising_edge(sensor_out, conv.sensor_out_prev);

    conv.start_pressed  = hal::gpio_read(cfg::PIN_START_PB);
    conv.stop_active    = !hal::gpio_read(cfg::PIN_STOP_PB);  // NF: LOW=safe, HIGH=pressed
    conv.emergency_ok   = hal::gpio_read(cfg::PIN_EMERGENCY); // NF: LOW=safe (OK), HIGH=fault
    conv.reset_pressed  = hal::gpio_read(cfg::PIN_RESET_PB);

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
                if (conv.piece_count >= cfg::STORAGE_MAX) {
                    conv.state = State::BatchFull;
                } else {
                    conv.state = State::Running;
                }
            }
            break;

        case State::Running:
            if (edge_in && conv.piece_count < cfg::STORAGE_MAX) {
                conv.piece_count += 1U;
            }
            if (edge_out && conv.piece_count > 0U) {
                conv.piece_count -= 1U;
            }
            if (conv.stop_active) {
                conv.state = State::Idle;
            } else if (conv.piece_count >= cfg::STORAGE_MAX) {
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
            } else if (conv.piece_count < cfg::STORAGE_MAX) {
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
            hal::gpio_write(cfg::PIN_MOTOR_1, false);
            hal::gpio_write(cfg::PIN_MOTOR_2, false);
            hal::gpio_write(cfg::PIN_LIGHT_GREEN, false);
            hal::gpio_write(cfg::PIN_LIGHT_RED, true);
            hal::gpio_write(cfg::PIN_LIGHT_ALARM,
                            conv.state == State::Fault);
            break;

        case State::Running:
            hal::gpio_write(cfg::PIN_MOTOR_1, true);
            hal::gpio_write(cfg::PIN_MOTOR_2, !storage_empty);
            hal::gpio_write(cfg::PIN_LIGHT_GREEN, true);
            hal::gpio_write(cfg::PIN_LIGHT_RED, false);
            hal::gpio_write(cfg::PIN_LIGHT_ALARM, false);
            break;

        case State::BatchFull:
            hal::gpio_write(cfg::PIN_MOTOR_1, false);
            hal::gpio_write(cfg::PIN_MOTOR_2, !storage_empty);
            hal::gpio_write(cfg::PIN_LIGHT_GREEN, true);
            hal::gpio_write(cfg::PIN_LIGHT_RED, false);
            hal::gpio_write(cfg::PIN_LIGHT_ALARM, true);
            break;

        default:
            hal::gpio_write(cfg::PIN_MOTOR_1, false);
            hal::gpio_write(cfg::PIN_MOTOR_2, false);
            hal::gpio_write(cfg::PIN_LIGHT_GREEN, false);
            hal::gpio_write(cfg::PIN_LIGHT_RED, true);
            hal::gpio_write(cfg::PIN_LIGHT_ALARM, true);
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

    hal::gpio_set_input_pullup(cfg::PIN_SENSOR_IN);
    hal::gpio_set_input_pullup(cfg::PIN_SENSOR_OUT);
    hal::gpio_set_input_pullup(cfg::PIN_START_PB);
    hal::gpio_set_input_pullup(cfg::PIN_STOP_PB);
    hal::gpio_set_input_pullup(cfg::PIN_EMERGENCY);
    hal::gpio_set_input_pullup(cfg::PIN_RESET_PB);

    hal::gpio_set_output(cfg::PIN_MOTOR_1);
    hal::gpio_set_output(cfg::PIN_MOTOR_2);
    hal::gpio_set_output(cfg::PIN_LIGHT_GREEN);
    hal::gpio_set_output(cfg::PIN_LIGHT_RED);
    hal::gpio_set_output(cfg::PIN_LIGHT_ALARM);

    hal::gpio_write(cfg::PIN_MOTOR_1, false);
    hal::gpio_write(cfg::PIN_MOTOR_2, false);
    hal::gpio_write(cfg::PIN_LIGHT_GREEN, false);
    hal::gpio_write(cfg::PIN_LIGHT_RED, true);
    hal::gpio_write(cfg::PIN_LIGHT_ALARM, false);
}

static void conveyor_step(uint32_t now_ms) {
    if ((now_ms - g_conv.last_scan_ms) < cfg::SCAN_PERIOD_MS) {
        return;
    }
    update_state(g_conv, now_ms);
}

} // namespace app

// -----------------------------------------------------------------------------
// Entry Points
// -----------------------------------------------------------------------------

void setup() {
    app::conveyor_init();
}

void loop() {
    app::conveyor_step(hal::uptime_ms());
}
