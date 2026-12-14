#include "../CPP-011/cpp-011-capacitive-irrigation.cpp"

#include <cassert>
#include <cstdint>

// -----------------------------------------------------------------------------
// HAL mock
// -----------------------------------------------------------------------------
static uint32_t clock_ms = 0UL;
static uint16_t fake_adc = 0U;
static bool pump_level = false;
static uint32_t adc_init_channel = 0U;
static uint8_t  adc_init_bits = 0U;

void hal::adc_init(uint8_t channel, uint8_t resolution_bits) {
    adc_init_channel = channel;
    adc_init_bits    = resolution_bits;
}
uint16_t hal::adc_read_raw(uint8_t channel) {
    assert(channel == cfg::ADC_CHANNEL);
    return fake_adc;
}
void hal::pump_set(bool on) {
    pump_level = on;
}
uint32_t hal::uptime_ms() {
    return clock_ms;
}

// -----------------------------------------------------------------------------
// Tests
// -----------------------------------------------------------------------------

int main() {
    // ============ Setup ============
    setup();
    assert(app::g_irr.raw_adc == 0U);
    assert(app::g_irr.moisture_pct == 0U);
    assert(app::g_irr.pump_on == false);
    assert(app::g_irr.sensor_fault == false);
    assert(app::g_irr.consecutive_faults == 0U);
    assert(pump_level == false);
    assert(adc_init_channel == cfg::ADC_CHANNEL);
    assert(adc_init_bits == cfg::ADC_RES_BITS);

    // ============ Calibration ============
    // Wet reference: 200 counts -> 100 % moisture.
    assert(app::calibrate_moisture(cfg::CAL_WET_COUNTS) == cfg::CAL_WET_PCT);
    // Dry reference: 900 counts -> 0 % moisture.
    assert(app::calibrate_moisture(cfg::CAL_DRY_COUNTS) == cfg::CAL_DRY_PCT);
    // Below wet: clamped to 100 %.
    assert(app::calibrate_moisture(100U) == 100U);
    // Above dry: clamped to 0 %.
    assert(app::calibrate_moisture(1000U) == 0U);
    // Mid point: (200+900)/2 = 550 -> ~50 %.
    assert(app::calibrate_moisture(550U) == 50U);

    // ============ Sensor fault detection ============
    assert(app::is_sensor_fault(5U) == true);    // shorted
    assert(app::is_sensor_fault(1020U) == true); // open
    assert(app::is_sensor_fault(500U) == false); // normal

    // ============ Dry soil -> pump on ============
    clock_ms = 1000UL;
    fake_adc = 800U; // dry soil (~22 % moisture)
    app::irrigation_step(clock_ms);
    assert(app::g_irr.pump_on == true);
    assert(pump_level == true);
    assert(app::g_irr.sensor_fault == false);
    assert(app::g_irr.moisture_pct < 50U);

    // ============ Hysteresis: still dry -> pump stays on ============
    clock_ms = 2000UL;
    fake_adc = 750U; // still dry
    app::irrigation_step(clock_ms);
    assert(app::g_irr.pump_on == true);
    assert(pump_level == true);

    // ============ Wet soil -> pump off ============
    clock_ms = 3000UL;
    fake_adc = 250U; // wet soil (~96 % moisture)
    app::irrigation_step(clock_ms);
    assert(app::g_irr.pump_on == false);
    assert(pump_level == false);
    assert(app::g_irr.moisture_pct >= 80U);

    // ============ Hysteresis: still wet -> pump stays off ============
    clock_ms = 4000UL;
    fake_adc = 200U; // still wet
    app::irrigation_step(clock_ms);
    assert(app::g_irr.pump_on == false);
    assert(pump_level == false);

    // ============ Read period gating ============
    clock_ms = 4500UL; // only 500 ms later, below READ_PERIOD_MS
    fake_adc = 800U; // dry
    app::irrigation_step(clock_ms);
    assert(app::g_irr.pump_on == false); // not re-evaluated yet
    assert(pump_level == false);

    clock_ms = 5500UL; // 1000 ms later, gate opens
    fake_adc = 800U; // dry
    app::irrigation_step(clock_ms);
    assert(app::g_irr.pump_on == true);
    assert(pump_level == true);

    // ============ Sensor fault -> pump off ============
    clock_ms = 6500UL;
    fake_adc = 5U; // shorted sensor
    app::irrigation_step(clock_ms);
    assert(app::g_irr.sensor_fault == true);
    assert(app::g_irr.pump_on == false);
    assert(pump_level == false);
    assert(app::g_irr.consecutive_faults == 1U);

    // ============ Sensor recovers -> back to normal ============
    clock_ms = 7500UL;
    fake_adc = 500U; // normal
    app::irrigation_step(clock_ms);
    assert(app::g_irr.sensor_fault == false);
    assert(app::g_irr.consecutive_faults == 0U);

    // ============ Pump max on-time lockout ============
    clock_ms = 8500UL;
    fake_adc = 800U; // dry -> pump on
    app::irrigation_step(clock_ms);
    assert(app::g_irr.pump_on == true);
    assert(pump_level == true);

    // Advance beyond PUMP_MAX_ON_MS (30000 ms) without a wet reading.
    clock_ms = 8500UL + cfg::PUMP_MAX_ON_MS + 1UL;
    app::irrigation_step(clock_ms);
    assert(app::g_irr.pump_on == false); // locked out by max on-time
    assert(pump_level == false);

    // ============ Pump min on-time ============
    clock_ms = 10000UL;
    fake_adc = 800U; // dry -> pump on
    app::irrigation_step(clock_ms);
    assert(app::g_irr.pump_on == true);
    assert(pump_level == true);

    // Try to turn off immediately (wet reading) but min on-time blocks it.
    clock_ms = 10500UL; // only 500 ms later, below PUMP_MIN_ON_MS
    fake_adc = 250U; // wet
    app::irrigation_step(clock_ms);
    assert(app::g_irr.pump_on == true); // min on-time prevents shutoff
    assert(pump_level == true);

    // After PUMP_MIN_ON_MS, wet reading turns pump off.
    clock_ms = 10500UL + cfg::PUMP_MIN_ON_MS + 1UL;
    fake_adc = 250U; // still wet
    app::irrigation_step(clock_ms);
    assert(app::g_irr.pump_on == false);
    assert(pump_level == false);

    return 0;
}
