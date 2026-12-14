#include "../CPP-012/cpp-012-conveyor-belt.cpp"

#include <cassert>
#include <cstdint>

// -----------------------------------------------------------------------------
// HAL mock
// -----------------------------------------------------------------------------
static uint32_t clock_ms = 0UL;

// Inputs are wired to GND with INPUT_PULLUP: LOW = asserted/active.
// Stop_PB and Emergency_Stop are normally-closed (NF): LOW = safe/OK.
static bool g_sensor_in  = false;  // HIGH = inactive (NA to GND)
static bool g_sensor_out = false;  // HIGH = inactive (NA to GND)
static bool g_start_pb   = false;  // HIGH = not pressed (NA to GND)
static bool g_stop_pb    = true;   // LOW  = safe (NF closed)
static bool g_emergency  = true;   // LOW  = OK (NF closed)
static bool g_reset_pb   = false;  // HIGH = not pressed (NA to GND)

// Output captures
static bool g_motor_1  = false;
static bool g_motor_2  = false;
static bool g_light_g  = false;
static bool g_light_r  = false;
static bool g_light_a  = false;

bool hal::gpio_read(uint8_t pin) {
    switch (pin) {
        case cfg::PIN_SENSOR_IN:  return g_sensor_in;
        case cfg::PIN_SENSOR_OUT: return g_sensor_out;
        case cfg::PIN_START_PB:   return g_start_pb;
        case cfg::PIN_STOP_PB:    return g_stop_pb;   // NF: LOW=safe
        case cfg::PIN_EMERGENCY:  return g_emergency; // NF: LOW=OK
        case cfg::PIN_RESET_PB:   return g_reset_pb;
        default: return false;
    }
}
void hal::gpio_write(uint8_t pin, bool level) {
    switch (pin) {
        case cfg::PIN_MOTOR_1:     g_motor_1  = level; break;
        case cfg::PIN_MOTOR_2:     g_motor_2  = level; break;
        case cfg::PIN_LIGHT_GREEN: g_light_g  = level; break;
        case cfg::PIN_LIGHT_RED:   g_light_r  = level; break;
        case cfg::PIN_LIGHT_ALARM: g_light_a  = level; break;
        default: break;
    }
}
void hal::gpio_set_input_pullup(uint8_t) {}
void hal::gpio_set_output(uint8_t) {}
uint32_t hal::uptime_ms() {
    return clock_ms;
}

// -----------------------------------------------------------------------------
// Helpers
// -----------------------------------------------------------------------------

// Advance clock by one scan period and run the conveyor step.
static void tick() {
    clock_ms += cfg::SCAN_PERIOD_MS;
    app::conveyor_step(clock_ms);
}

// Set inputs and run one scan.
static void set_and_tick(bool si, bool so, bool start, bool stop_nc,
                         bool emerg_nc, bool reset) {
    g_sensor_in  = si;   // LOW = active (NA to GND)
    g_sensor_out = so;   // LOW = active (NA to GND)
    g_start_pb   = start;// LOW = pressed (NA to GND)
    g_stop_pb    = stop_nc; // LOW=safe (NF closed), HIGH=pressed (NF open)
    g_emergency  = emerg_nc; // LOW=OK (NF closed), HIGH=fault (NF open)
    g_reset_pb   = reset; // LOW = pressed (NA to GND)
    tick();
}

// Pulse an input: inactive -> active -> inactive, each separated by a scan.
static void pulse_in() {
    set_and_tick(false, false, true, true, true, false); // inactive
    set_and_tick(true,  false, true, true, true, false); // active (edge)
    set_and_tick(false, false, true, true, true, false); // inactive
}

static void pulse_out() {
    set_and_tick(false, false, true, true, true, false); // inactive
    set_and_tick(false, true,  true, true, true, false); // active (edge)
    set_and_tick(false, false, true, true, true, false); // inactive
}

// -----------------------------------------------------------------------------
// Tests
// -----------------------------------------------------------------------------

int main() {
    // ============ Setup ============
    setup();
    assert(app::g_conv.state == app::State::Idle);
    assert(app::g_conv.piece_count == 0U);
    assert(g_motor_1 == false && g_motor_2 == false);
    assert(g_light_g == false && g_light_r == true && g_light_a == false);

    // ============ Idle -> Running ============
    // Start pressed (LOW), stop safe (LOW), emergency OK (LOW)
    set_and_tick(false, false, true, true, true, false);
    assert(app::g_conv.state == app::State::Running);
    assert(g_motor_1 == true);
    assert(g_light_g == true && g_light_r == false);

    // ============ One count per rising edge (prolonged pulse) ============
    pulse_in();   // first edge -> count 1
    assert(app::g_conv.piece_count == 1U);
    pulse_in();   // second edge -> count 2 (prolonged pulse doesn't double-count)
    assert(app::g_conv.piece_count == 2U);
    pulse_in();   // third edge -> count 3
    assert(app::g_conv.piece_count == 3U);

    // ============ Exit sensor decrements ============
    pulse_out();  // count 2
    assert(app::g_conv.piece_count == 2U);
    pulse_out();  // count 1
    assert(app::g_conv.piece_count == 1U);

    // ============ Batch limit reached -> BATCH_FULL ============
    // Already at 1; pulse IN 14 more times to reach STORAGE_MAX (15).
    for (uint16_t i = 0; i < 14; ++i) {
        pulse_in();
    }
    assert(app::g_conv.piece_count == 15U); // == STORAGE_MAX
    assert(app::g_conv.state == app::State::BatchFull);
    assert(g_motor_1 == false); // conveyor 1 stopped
    assert(g_light_a == true);  // alarm on

    // ============ In BATCH_FULL, only exit counting allowed ============
    pulse_out();  // count 14
    assert(app::g_conv.piece_count == 14U);
    assert(app::g_conv.state == app::State::Running); // below max -> running

    // ============ Stop button pressed -> IDLE ============
    // Stop pressed = HIGH (NF open)
    set_and_tick(false, false, true, false, true, false);
    assert(app::g_conv.state == app::State::Idle);
    assert(g_motor_1 == false && g_motor_2 == false);
    assert(g_light_r == true);

    // ============ Emergency stop -> FAULT ============
    // Emergency pressed = HIGH (NF open)
    set_and_tick(false, false, true, true, false, false);
    assert(app::g_conv.state == app::State::Fault);
    assert(g_light_a == true);
    assert(g_light_r == true);

    // ============ Reset from FAULT -> IDLE ============
    // Emergency OK (LOW) + Reset pressed (LOW)
    set_and_tick(false, false, true, true, true, true);
    assert(app::g_conv.state == app::State::Idle);
    assert(app::g_conv.piece_count == 0U); // reset cleared count
    assert(g_light_a == false);

    return 0;
}
