/**
 * @file cpp-011-capacitive-irrigation.cpp
 * @brief Platform-agnostic capacitive-soil-moisture irrigation controller (CPP-011).
 *
 * Demonstrates lexical coverage of const, constexpr, references, ADC calibration
 * and hysteresis constants, plus deterministic irrigation control: water when
 * crossing the dry threshold, lockout at the wet threshold, and fault handling
 * for a broken sensor.
 */

#include <cstdint>
#include <cstddef>

// -----------------------------------------------------------------------------
// Configuration: thresholds, calibration & hysteresis
// -----------------------------------------------------------------------------
namespace cfg {

constexpr uint8_t  ADC_CHANNEL        = 0U;
constexpr uint8_t  ADC_RES_BITS       = 10U;
constexpr uint16_t ADC_MAX_COUNTS     = 1023U;

// Capacitive sensor: higher count = drier soil (inverted vs. resistive).
constexpr uint16_t DRY_THRESHOLD      = 700U;   // start watering above this
constexpr uint16_t WET_THRESHOLD      = 300U;   // stop watering below this
constexpr uint16_t SENSOR_FAULT_MIN   = 10U;    // below this: sensor shorted
constexpr uint16_t SENSOR_FAULT_MAX   = 1010U;  // above this: sensor open

// Timing
constexpr uint32_t READ_PERIOD_MS     = 1000UL;
constexpr uint32_t PUMP_MIN_ON_MS     = 2000UL;
constexpr uint32_t PUMP_MAX_ON_MS     = 30000UL;

// Calibration: two-point linear map from raw counts to percent moisture.
constexpr uint16_t CAL_DRY_COUNTS     = 900U;   // sensor in dry air
constexpr uint16_t CAL_WET_COUNTS     = 200U;   // sensor in water
constexpr uint8_t  CAL_DRY_PCT        = 0U;     // 0 % moisture
constexpr uint8_t  CAL_WET_PCT        = 100U;   // 100 % moisture

} // namespace cfg

// -----------------------------------------------------------------------------
// Platform-Agnostic Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

void     adc_init(uint8_t channel, uint8_t resolution_bits);
uint16_t adc_read_raw(uint8_t channel);
void     pump_set(bool on);
uint32_t uptime_ms();

} // namespace hal

// -----------------------------------------------------------------------------
// Irrigation State
// -----------------------------------------------------------------------------
namespace app {

struct IrrigationState {
    uint16_t raw_adc;
    uint8_t  moisture_pct;
    bool     pump_on;
    bool     sensor_fault;
    uint32_t last_read_ms;
    uint32_t pump_on_ms;
    uint32_t pump_total_on_ms;
    uint8_t  consecutive_faults;
};

static IrrigationState g_irr = {
    0U, 0U, false, false, 0UL, 0UL, 0UL, 0U
};

// -----------------------------------------------------------------------------
// Calibration (constexpr two-point linear map)
// -----------------------------------------------------------------------------

// Calibrate raw ADC counts to moisture percent using two reference points.
// Returns the percent value, clamped to [0, 100].
static constexpr uint8_t calibrate_moisture(uint16_t raw) {
    // Inverted response: more counts = drier = lower moisture.
    const int32_t span_counts = static_cast<int32_t>(cfg::CAL_DRY_COUNTS)
                              - static_cast<int32_t>(cfg::CAL_WET_COUNTS);
    const int32_t span_pct    = static_cast<int32_t>(cfg::CAL_WET_PCT)
                              - static_cast<int32_t>(cfg::CAL_DRY_PCT);

    if (raw <= cfg::CAL_WET_COUNTS) {
        return cfg::CAL_WET_PCT;
    }
    if (raw >= cfg::CAL_DRY_COUNTS) {
        return cfg::CAL_DRY_PCT;
    }

    const int32_t offset = static_cast<int32_t>(raw)
                         - static_cast<int32_t>(cfg::CAL_WET_COUNTS);
    const int32_t pct = cfg::CAL_WET_PCT
                      - static_cast<int32_t>((offset * span_pct) / span_counts);

    if (pct < 0) {
        return 0U;
    }
    if (pct > 100) {
        return 100U;
    }
    return static_cast<uint8_t>(pct);
}

// -----------------------------------------------------------------------------
// Sensor Fault Detection
// -----------------------------------------------------------------------------

static bool is_sensor_fault(uint16_t raw) {
    return (raw < cfg::SENSOR_FAULT_MIN) || (raw > cfg::SENSOR_FAULT_MAX);
}

// -----------------------------------------------------------------------------
// Irrigation Logic with Hysteresis
// -----------------------------------------------------------------------------

static void update_irrigation(IrrigationState& st, uint16_t raw,
                              uint32_t now_ms) {
    st.raw_adc = raw;

    // Sensor fault path: force pump off, count consecutive faults.
    if (is_sensor_fault(raw)) {
        st.sensor_fault = true;
        ++st.consecutive_faults;
        if (st.pump_on) {
            st.pump_on = false;
            hal::pump_set(false);
            st.pump_total_on_ms += (now_ms - st.pump_on_ms);
        }
        st.last_read_ms = now_ms;
        return;
    }

    st.sensor_fault = false;
    st.consecutive_faults = 0U;
    st.moisture_pct = calibrate_moisture(raw);

    const bool was_on = st.pump_on;

    // Hysteresis: water when dry, stop when wet.
    if (!was_on && st.moisture_pct < 50U) {   // crossed dry threshold
        st.pump_on = true;
        st.pump_on_ms = now_ms;
        hal::pump_set(true);
    } else if (was_on && st.moisture_pct >= 80U) { // crossed wet threshold
        st.pump_on = false;
        hal::pump_set(false);
        st.pump_total_on_ms += (now_ms - st.pump_on_ms);
    }

    // Pump safety: maximum on-time lockout.
    if (st.pump_on &&
        (now_ms - st.pump_on_ms) >= cfg::PUMP_MAX_ON_MS) {
        st.pump_on = false;
        hal::pump_set(false);
        st.pump_total_on_ms += (now_ms - st.pump_on_ms);
    }

    // Pump minimum on-time: do not turn off too quickly.
    if (!st.pump_on && was_on &&
        (now_ms - st.pump_on_ms) < cfg::PUMP_MIN_ON_MS) {
        st.pump_on = true;
        hal::pump_set(true);
        st.pump_on_ms = now_ms;
    }

    st.last_read_ms = now_ms;
}

// -----------------------------------------------------------------------------
// Public API
// -----------------------------------------------------------------------------

static void irrigation_init() {
    g_irr = IrrigationState{};
    hal::adc_init(cfg::ADC_CHANNEL, cfg::ADC_RES_BITS);
    hal::pump_set(false);
}

static void irrigation_step(uint32_t now_ms) {
    if ((now_ms - g_irr.last_read_ms) < cfg::READ_PERIOD_MS) {
        return;
    }

    const uint16_t raw = hal::adc_read_raw(cfg::ADC_CHANNEL);
    update_irrigation(g_irr, raw, now_ms);
}

} // namespace app

// -----------------------------------------------------------------------------
// Entry Points
// -----------------------------------------------------------------------------

void setup() {
    app::irrigation_init();
}

void loop() {
    app::irrigation_step(hal::uptime_ms());
}
