#include "../CPP-017/cpp-017-reservoir-hysteresis.cpp"

#include <cassert>
#include <cstdint>

static bool input_high[9] = {};
static bool pullup_configured[9] = {};
static bool output_high[6] = {};
static bool output_configured[6] = {};
static uint8_t fake_level_pct = 0U;

bool hal::gpio_read(uint8_t pin) {
    assert(pin < 9U && pullup_configured[pin]);
    return input_high[pin];
}

void hal::gpio_write(uint8_t pin, bool level) {
    assert(pin >= cfg::PIN_INLET_VALVE && pin <= cfg::PIN_BUZZER);
    const uint8_t idx = static_cast<uint8_t>(pin - cfg::PIN_INLET_VALVE);
    assert(output_configured[idx] || !level);
    output_high[idx] = level;
    // Both valves must never be open at the same instant.
    assert(!(output_high[0] && output_high[1]));
}

void hal::gpio_set_input_pullup(uint8_t pin) {
    assert(pin < 9U);
    pullup_configured[pin] = true;
}

void hal::gpio_set_output(uint8_t pin) {
    assert(pin >= cfg::PIN_INLET_VALVE && pin <= cfg::PIN_BUZZER);
    const uint8_t idx = static_cast<uint8_t>(pin - cfg::PIN_INLET_VALVE);
    assert(!output_high[idx]);
    output_configured[idx] = true;
}

uint8_t hal::read_level_percent() {
    return fake_level_pct;
}

static void set_active_low_input(uint8_t pin, bool asserted) {
    input_high[pin] = !asserted;
}

static void set_level_and_floats(uint8_t level_pct, bool s_low, bool s_high, bool s_overflow) {
    fake_level_pct = level_pct;
    set_active_low_input(cfg::PIN_SENSOR_LOW, s_low);
    set_active_low_input(cfg::PIN_SENSOR_HIGH, s_high);
    set_active_low_input(cfg::PIN_SENSOR_OVERFLOW, s_overflow);
}

static void set_consistent_level(uint8_t level_pct) {
    set_level_and_floats(
        level_pct,
        level_pct >= 20U,
        level_pct >= 75U,
        level_pct >= 90U
    );
}

static void prepare(uint8_t level_pct = 50U, bool start_held = false) {
    for (bool& flag : pullup_configured) flag = false;
    for (bool& flag : output_configured) flag = false;
    for (bool& lvl : output_high) lvl = false;
    set_active_low_input(cfg::PIN_START_PB, start_held);
    set_active_low_input(cfg::PIN_STOP_PB, true);      // NC closed = OK
    set_active_low_input(cfg::PIN_EMERGENCY, true);    // NC closed = OK
    set_active_low_input(cfg::PIN_RESET_PB, false);
    set_active_low_input(cfg::PIN_SILENCE_PB, false);
    set_active_low_input(cfg::PIN_MODE_HIGH_CAP, false);
    set_consistent_level(level_pct);
    setup();
    loop();
}

static void expect_outputs(app::TankState state,
                           bool inlet,
                           bool discard,
                           bool fill_light,
                           bool ok_light,
                           bool alarm_light,
                           bool buzzer) {
    assert(app::g_tank.state == state);
    assert(output_high[0] == inlet);
    assert(output_high[1] == discard);
    assert(output_high[2] == fill_light);
    assert(output_high[3] == ok_light);
    assert(output_high[4] == alarm_light);
    assert(output_high[5] == buzzer);
}

static void pulse_button(uint8_t pin) {
    set_active_low_input(pin, true);
    loop();
    set_active_low_input(pin, false);
    loop();
}

static void check_overloaded_sensor_checks() {
    // Exhaust all 8 combinations of (s_low, s_high, s_overflow) on Overload 1.
    assert(app::check_sensors(false, false, false) == true);
    assert(app::check_sensors(true,  false, false) == true);
    assert(app::check_sensors(false, true,  false) == false); // High without Low
    assert(app::check_sensors(true,  true,  false) == true);
    assert(app::check_sensors(false, false, true)  == false); // Overflow without Low/High
    assert(app::check_sensors(true,  false, true)  == false); // Overflow without High
    assert(app::check_sensors(false, true,  true)  == false); // Overflow without Low
    assert(app::check_sensors(true,  true,  true)  == true);

    // Overload 2 checks analog range boundaries alongside float consistency.
    assert(app::check_sensors(uint8_t{0U},   false, false, false) == true);
    assert(app::check_sensors(uint8_t{100U}, true,  true,  true)  == true);
    assert(app::check_sensors(uint8_t{101U}, true,  true,  true)  == false);
    assert(app::check_sensors(uint8_t{255U}, false, false, false) == false);
    assert(app::check_sensors(uint8_t{50U},  false, true,  false) == false);
}

static void check_hysteresis_direct_calls() {
    using app::TankState;
    // Default arguments: 25 / 75 / 90.
    assert(app::evaluate_hysteresis(TankState::Idle, 24U, false) == TankState::Filling);
    assert(app::evaluate_hysteresis(TankState::Idle, 25U, false) == TankState::Holding);
    assert(app::evaluate_hysteresis(TankState::Filling, 25U, false) == TankState::Filling);
    assert(app::evaluate_hysteresis(TankState::Filling, 74U, false) == TankState::Filling);
    assert(app::evaluate_hysteresis(TankState::Filling, 75U, false) == TankState::Holding);
    assert(app::evaluate_hysteresis(TankState::Holding, 74U, false) == TankState::Holding);
    assert(app::evaluate_hysteresis(TankState::Holding, 25U, false) == TankState::Holding);
    assert(app::evaluate_hysteresis(TankState::Holding, 24U, false) == TankState::Filling);
    assert(app::evaluate_hysteresis(TankState::Holding, 90U, false) == TankState::Discarding);
    assert(app::evaluate_hysteresis(TankState::Holding, 80U, true)  == TankState::Discarding);
    assert(app::evaluate_hysteresis(TankState::Discarding, 76U, false) == TankState::Discarding);
    assert(app::evaluate_hysteresis(TankState::Discarding, 75U, false) == TankState::Holding);

    // Explicit high-capacity arguments: 35 / 85 / 92.
    assert(app::evaluate_hysteresis(TankState::Idle, 34U, false, 35U, 85U, 92U) == TankState::Filling);
    assert(app::evaluate_hysteresis(TankState::Filling, 84U, false, 35U, 85U, 92U) == TankState::Filling);
    assert(app::evaluate_hysteresis(TankState::Filling, 85U, false, 35U, 85U, 92U) == TankState::Holding);
    assert(app::evaluate_hysteresis(TankState::Holding, 91U, false, 35U, 85U, 92U) == TankState::Holding);
    assert(app::evaluate_hysteresis(TankState::Holding, 92U, false, 35U, 85U, 92U) == TankState::Discarding);
    assert(app::evaluate_hysteresis(TankState::Discarding, 86U, false, 35U, 85U, 92U) == TankState::Discarding);
    assert(app::evaluate_hysteresis(TankState::Discarding, 85U, false, 35U, 85U, 92U) == TankState::Holding);
}

static void check_standard_hysteresis_cycle() {
    // Held Start_PB during setup must not enter automatic mode.
    prepare(15U, true);
    expect_outputs(app::TankState::Idle, false, false, false, false, false, false);
    set_active_low_input(cfg::PIN_START_PB, false);
    loop();
    expect_outputs(app::TankState::Idle, false, false, false, false, false, false);

    // Press Start_PB at 20% -> Filling.
    set_consistent_level(20U);
    pulse_button(cfg::PIN_START_PB);
    expect_outputs(app::TankState::Filling, true, false, true, false, false, false);

    // Inside hysteresis band [25..74%] keeps Filling.
    set_consistent_level(25U);
    loop();
    expect_outputs(app::TankState::Filling, true, false, true, false, false, false);
    set_consistent_level(74U);
    loop();
    expect_outputs(app::TankState::Filling, true, false, true, false, false, false);

    // Reaching 75% closes Inlet_Valve -> Holding.
    set_consistent_level(75U);
    loop();
    expect_outputs(app::TankState::Holding, false, false, false, true, false, false);

    // Dropping back into band [25..74%] keeps Inlet_Valve closed.
    set_consistent_level(50U);
    loop();
    expect_outputs(app::TankState::Holding, false, false, false, true, false, false);
    set_consistent_level(25U);
    loop();
    expect_outputs(app::TankState::Holding, false, false, false, true, false, false);

    // Dropping below 25% reopens Inlet_Valve -> Filling.
    set_consistent_level(24U);
    loop();
    expect_outputs(app::TankState::Filling, true, false, true, false, false, false);
}

static void check_discard_and_silencing() {
    prepare(50U);
    pulse_button(cfg::PIN_START_PB);
    expect_outputs(app::TankState::Holding, false, false, false, true, false, false);

    // Analog overflow >= 90% -> Discarding with Alarm_Light and Buzzer.
    set_consistent_level(90U);
    loop();
    expect_outputs(app::TankState::Discarding, false, true, false, false, true, true);

    // Remains Discarding until <= 75% even while level drops to 76%.
    set_level_and_floats(76U, true, true, false);
    loop();
    expect_outputs(app::TankState::Discarding, false, true, false, false, true, true);

    // Silence_PB mutes Buzzer while keeping Alarm_Light and Discard_Valve.
    pulse_button(cfg::PIN_SILENCE_PB);
    expect_outputs(app::TankState::Discarding, false, true, false, false, true, false);

    // Returning to <= 75% exits Discarding -> Holding.
    set_consistent_level(75U);
    loop();
    expect_outputs(app::TankState::Holding, false, false, false, true, false, false);

    // Overflow triggered by Sensor_Overflow float alone even if analog reads 80%.
    set_level_and_floats(80U, true, true, true);
    loop();
    expect_outputs(app::TankState::Discarding, false, true, false, false, true, true);

    // Must wait until both <= 75% and !s_overflow.
    set_level_and_floats(75U, true, true, true);
    loop();
    expect_outputs(app::TankState::Discarding, false, true, false, false, true, true);
    set_consistent_level(75U);
    loop();
    expect_outputs(app::TankState::Holding, false, false, false, true, false, false);
}

static void check_high_capacity_profile() {
    prepare(34U);
    set_active_low_input(cfg::PIN_MODE_HIGH_CAP, true);
    pulse_button(cfg::PIN_START_PB);
    expect_outputs(app::TankState::Filling, true, false, true, false, false, false);

    // 75% still fills in high-capacity mode (High_Th = 85%).
    set_consistent_level(75U);
    loop();
    expect_outputs(app::TankState::Filling, true, false, true, false, false, false);

    // 85% switches to Holding; 91% stays Holding (Max_Th = 92%).
    set_consistent_level(85U);
    loop();
    expect_outputs(app::TankState::Holding, false, false, false, true, false, false);
    set_level_and_floats(91U, true, true, false);
    loop();
    expect_outputs(app::TankState::Holding, false, false, false, true, false, false);

    // 92% triggers Discarding until <= 85%.
    set_consistent_level(92U);
    loop();
    expect_outputs(app::TankState::Discarding, false, true, false, false, true, true);
    set_level_and_floats(86U, true, true, false);
    loop();
    expect_outputs(app::TankState::Discarding, false, true, false, false, true, true);
    set_consistent_level(85U);
    loop();
    expect_outputs(app::TankState::Holding, false, false, false, true, false, false);

    // Dropping to 35% holds; 34% refills.
    set_consistent_level(35U);
    loop();
    expect_outputs(app::TankState::Holding, false, false, false, true, false, false);
    set_consistent_level(34U);
    loop();
    expect_outputs(app::TankState::Filling, true, false, true, false, false, false);
}

static void check_sensor_faults_and_reset() {
    prepare(20U);
    pulse_button(cfg::PIN_START_PB);
    expect_outputs(app::TankState::Filling, true, false, true, false, false, false);

    // Criterion 1: High without Low.
    set_level_and_floats(50U, false, true, false);
    loop();
    expect_outputs(app::TankState::FaultSensor, false, false, false, false, true, true);

    // Normalizing sensors keeps FaultSensor latched until Reset_PB.
    set_consistent_level(50U);
    loop();
    expect_outputs(app::TankState::FaultSensor, false, false, false, false, true, true);
    pulse_button(cfg::PIN_SILENCE_PB);
    expect_outputs(app::TankState::FaultSensor, false, false, false, false, true, false);
    pulse_button(cfg::PIN_RESET_PB);
    expect_outputs(app::TankState::Idle, false, false, false, false, false, false);

    // Criterion 2: Overflow without High/Low.
    pulse_button(cfg::PIN_START_PB);
    set_level_and_floats(50U, true, false, true);
    loop();
    expect_outputs(app::TankState::FaultSensor, false, false, false, false, true, true);
    // Reset_PB while sensors remain inconsistent must keep FaultSensor.
    pulse_button(cfg::PIN_RESET_PB);
    expect_outputs(app::TankState::FaultSensor, false, false, false, false, true, true);
    set_consistent_level(50U);
    pulse_button(cfg::PIN_RESET_PB);
    expect_outputs(app::TankState::Idle, false, false, false, false, false, false);

    // Criterion 3: Level_Percent > 100.
    set_level_and_floats(101U, true, true, true);
    loop();
    expect_outputs(app::TankState::FaultSensor, false, false, false, false, true, true);
    set_consistent_level(50U);
    pulse_button(cfg::PIN_RESET_PB);
    expect_outputs(app::TankState::Idle, false, false, false, false, false, false);
}

static void check_stop_emergency_and_new_fault_buzzer() {
    prepare(95U);
    pulse_button(cfg::PIN_START_PB);
    expect_outputs(app::TankState::Discarding, false, true, false, false, true, true);

    // Silence buzzer in Discarding, then trigger a new FaultSensor -> buzzer must re-enable.
    pulse_button(cfg::PIN_SILENCE_PB);
    expect_outputs(app::TankState::Discarding, false, true, false, false, true, false);
    set_level_and_floats(101U, true, true, true);
    loop();
    expect_outputs(app::TankState::FaultSensor, false, false, false, false, true, true);

    // Silence FaultSensor, then open Emergency_Stop -> FaultEmergency re-enables buzzer.
    pulse_button(cfg::PIN_SILENCE_PB);
    expect_outputs(app::TankState::FaultSensor, false, false, false, false, true, false);
    set_active_low_input(cfg::PIN_EMERGENCY, false);
    loop();
    expect_outputs(app::TankState::FaultEmergency, false, false, false, false, true, true);

    // Reset_PB while Emergency_Stop is open cannot clear fault.
    pulse_button(cfg::PIN_RESET_PB);
    expect_outputs(app::TankState::FaultEmergency, false, false, false, false, true, true);

    // Close Emergency_Stop while sensors are still inconsistent -> Reset goes to FaultSensor with buzzer.
    set_active_low_input(cfg::PIN_EMERGENCY, true);
    loop();
    expect_outputs(app::TankState::FaultEmergency, false, false, false, false, true, true);
    pulse_button(cfg::PIN_RESET_PB);
    expect_outputs(app::TankState::FaultSensor, false, false, false, false, true, true);

    // Fix sensors, reset, start filling, then open NC Stop_PB -> returns to Idle.
    set_consistent_level(20U);
    pulse_button(cfg::PIN_RESET_PB);
    pulse_button(cfg::PIN_START_PB);
    expect_outputs(app::TankState::Filling, true, false, true, false, false, false);
    set_active_low_input(cfg::PIN_STOP_PB, false);
    loop();
    expect_outputs(app::TankState::Idle, false, false, false, false, false, false);
}

int main() {
    check_overloaded_sensor_checks();
    check_hysteresis_direct_calls();
    check_standard_hysteresis_cycle();
    check_discard_and_silencing();
    check_high_capacity_profile();
    check_sensor_faults_and_reset();
    check_stop_emergency_and_new_fault_buzzer();
    return 0;
}
