/**
 * @file cpp-011-arduino-capacitive-irrigation.cpp
 * @brief Arduino-targeted capacitive-soil-moisture irrigation controller (CPP-011).
 *
 * Mirrors the deterministic const, constexpr, references, ADC calibration
 * and hysteresis behavior of cpp-011-capacitive-irrigation.cpp using the
 * Arduino core API (analogRead, digitalWrite, millis).
 */

#include <Arduino.h>
#include <stdint.h>
#include <stddef.h>

// -----------------------------------------------------------------------------
// Hardware Pins & Configuration
// -----------------------------------------------------------------------------
constexpr uint8_t  PIN_SENSOR   = A0;
constexpr uint8_t  PIN_PUMP     = 8;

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

// -----------------------------------------------------------------------------
// Irrigation State
// -----------------------------------------------------------------------------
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
// Calibration (two-point linear map; not constexpr on AVR-g++11)
// -----------------------------------------------------------------------------

static uint8_t calibrate_moisture(uint16_t raw) {
    const int32_t span_counts = static_cast<int32_t>(CAL_DRY_COUNTS)
                              - static_cast<int32_t>(CAL_WET_COUNTS);
    const int32_t span_pct    = static_cast<int32_t>(CAL_WET_PCT)
                              - static_cast<int32_t>(CAL_DRY_PCT);

    if (raw <= CAL_WET_COUNTS) {
        return CAL_WET_PCT;
    }
    if (raw >= CAL_DRY_COUNTS) {
        return CAL_DRY_PCT;
    }

    const int32_t offset = static_cast<int32_t>(raw)
                         - static_cast<int32_t>(CAL_WET_COUNTS);
    const int32_t pct = CAL_WET_PCT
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
    return (raw < SENSOR_FAULT_MIN) || (raw > SENSOR_FAULT_MAX);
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
            digitalWrite(PIN_PUMP, LOW);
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
        digitalWrite(PIN_PUMP, HIGH);
    } else if (was_on && st.moisture_pct >= 80U) { // crossed wet threshold
        st.pump_on = false;
        digitalWrite(PIN_PUMP, LOW);
        st.pump_total_on_ms += (now_ms - st.pump_on_ms);
    }

    // Pump safety: maximum on-time lockout.
    if (st.pump_on &&
        (now_ms - st.pump_on_ms) >= PUMP_MAX_ON_MS) {
        st.pump_on = false;
        digitalWrite(PIN_PUMP, LOW);
        st.pump_total_on_ms += (now_ms - st.pump_on_ms);
    }

    // Pump minimum on-time: do not turn off too quickly.
    if (!st.pump_on && was_on &&
        (now_ms - st.pump_on_ms) < PUMP_MIN_ON_MS) {
        st.pump_on = true;
        digitalWrite(PIN_PUMP, HIGH);
        st.pump_on_ms = now_ms;
    }

    st.last_read_ms = now_ms;
}

// -----------------------------------------------------------------------------
// Public API
// -----------------------------------------------------------------------------

static void irrigation_init() {
    g_irr = IrrigationState{};
    pinMode(PIN_PUMP, OUTPUT);
    digitalWrite(PIN_PUMP, LOW);
}

static void irrigation_step(uint32_t now_ms) {
    if ((now_ms - g_irr.last_read_ms) < READ_PERIOD_MS) {
        return;
    }

    const uint16_t raw = static_cast<uint16_t>(analogRead(PIN_SENSOR));
    update_irrigation(g_irr, raw, now_ms);
}

// -----------------------------------------------------------------------------
// Entry Points
// -----------------------------------------------------------------------------

void setup() {
    irrigation_init();
}

void loop() {
    irrigation_step(millis());
}
