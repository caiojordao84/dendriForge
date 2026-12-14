/**
 * @file cpp-003-arduino-adc-pwm-calibration.cpp
 * @brief Arduino-targeted ADC calibration to PWM duty controller (CPP-003).
 *
 * Mirrors the deterministic two-point calibration, clamping, PWM quantization,
 * and lexical coverage of cpp-003-adc-pwm-calibration.cpp (float, double,
 * long double, scientific notation exponents, explicit casts, and booleans)
 * using the standard Arduino core API.
 */

#include <Arduino.h>
#include <stdint.h>

// -----------------------------------------------------------------------------
// Hardware Pins, Resolutions & Calibration Constants
// -----------------------------------------------------------------------------
#if defined(ARDUINO_ARCH_ESP32)
#include <esp_arduino_version.h>
constexpr uint8_t ADC_INPUT_PIN = 36U; // ADC1 on ESP32 Dev Module.
constexpr uint8_t PWM_OUTPUT_PIN = 25U;
constexpr uint8_t PWM_RES_BITS = 10U;
#elif defined(ARDUINO_ARCH_SAMD) || defined(ARDUINO_ARCH_RP2040)
constexpr uint8_t ADC_INPUT_PIN = A0;
constexpr uint8_t PWM_OUTPUT_PIN = 9U;
constexpr uint8_t PWM_RES_BITS = 10U;
constexpr uint16_t ADC_REFERENCE_MV = 3300U;
constexpr uint16_t ADC_MAX_COUNTS = 4095U;
#else
constexpr uint8_t ADC_INPUT_PIN = A0;
constexpr uint8_t PWM_OUTPUT_PIN = 9U;
constexpr uint8_t PWM_RES_BITS = 8U;
constexpr uint16_t ADC_REFERENCE_MV = 5000U; // Nominal AVcc on Uno.
constexpr uint16_t ADC_MAX_COUNTS = 1023U;
#endif
constexpr uint16_t PWM_MAX_DUTY = (1U << PWM_RES_BITS) - 1U;

// Two-point calibration references (input millivolts -> calibrated output voltage)
constexpr uint16_t    CAL_INPUT_LOW_MV    = 250U;
constexpr uint16_t    CAL_INPUT_HIGH_MV   = 2750U;
constexpr double      CAL_VOLT_LOW        = 0.0e0;
constexpr double      CAL_VOLT_HIGH       = 3.3e0;

// Floating-point tolerances and rounding constants (exponents across all 3 types)
constexpr long double MIN_SPAN_EPSILON    = 1.0e-9L;
constexpr double      VOLT_OUT_MIN        = 0.0e0;
constexpr double      VOLT_OUT_MAX        = 3.3e0;
constexpr float       DUTY_MIN_RATIO      = 0.0e0f;
constexpr float       DUTY_MAX_RATIO      = 1.0e0f;
constexpr float       ROUND_HALF_UP       = 5.0e-1f;
constexpr float       PERCENT_SCALE       = 1.0E+2f;

// -----------------------------------------------------------------------------
// Calibration & PWM Mapping State
// -----------------------------------------------------------------------------
struct CalibrationModel {
    long double gain_v_per_mv;
    long double offset_v;
    bool        is_valid;
};

struct ChannelTelemetry {
    uint16_t input_mv;
    double   calibrated_v;
    float    duty_percent;
    uint16_t pwm_duty;
    bool     under_range;
    bool     over_range;
    bool     output_enabled;
};

static CalibrationModel g_cal = {
    0.0L,
    0.0L,
    false
};

static ChannelTelemetry g_telem = {
    0U,
    0.0,
    0.0f,
    0U,
    false,
    false,
    false
};

static CalibrationModel compute_calibration(uint16_t mv_lo,
                                            uint16_t mv_hi,
                                            double   volt_lo,
                                            double   volt_hi) {
    CalibrationModel model = {0.0L, 0.0L, false};

    const long double input_span  = static_cast<long double>(mv_hi) - static_cast<long double>(mv_lo);
    const long double volt_span = static_cast<long double>(volt_hi) - static_cast<long double>(volt_lo);

    const bool valid_order = (mv_hi > mv_lo) && (volt_hi > volt_lo);
    const bool valid_span  = (input_span > MIN_SPAN_EPSILON);

    if (valid_order && valid_span) {
        model.gain_v_per_mv = volt_span / input_span;
        model.offset_v         = static_cast<long double>(volt_lo)
                                 - (model.gain_v_per_mv * static_cast<long double>(mv_lo));
        model.is_valid         = true;
    }

    return model;
}

static void process_sample(uint16_t input_mv) {
    g_telem.input_mv        = input_mv;
    g_telem.output_enabled = g_cal.is_valid;

    if (!g_telem.output_enabled) {
        g_telem.calibrated_v = VOLT_OUT_MIN;
        g_telem.duty_percent = 0.0f;
        g_telem.pwm_duty     = 0U;
        g_telem.under_range  = false;
        g_telem.over_range   = false;
        return;
    }

    // Apply linear calibration in extended precision, then narrow to double
    const long double input_ld      = static_cast<long double>(input_mv);
    const double      unclamped_v = static_cast<double>((input_ld * g_cal.gain_v_per_mv) + g_cal.offset_v);

    g_telem.under_range = (unclamped_v < VOLT_OUT_MIN);
    g_telem.over_range  = (unclamped_v > VOLT_OUT_MAX);

    double clamped_v = unclamped_v;
    if (g_telem.under_range) {
        clamped_v = VOLT_OUT_MIN;
    } else if (g_telem.over_range) {
        clamped_v = VOLT_OUT_MAX;
    }
    g_telem.calibrated_v = clamped_v;

    // Normalize voltage to [0.0f, 1.0f] and quantize to declared PWM resolution
    const double volt_span = VOLT_OUT_MAX - VOLT_OUT_MIN;
    float ratio = static_cast<float>((clamped_v - VOLT_OUT_MIN) / volt_span);

    if (ratio < DUTY_MIN_RATIO) {
        ratio = DUTY_MIN_RATIO;
    } else if (ratio > DUTY_MAX_RATIO) {
        ratio = DUTY_MAX_RATIO;
    }

    g_telem.duty_percent = ratio * PERCENT_SCALE;
    const float scaled_counts = (ratio * static_cast<float>(PWM_MAX_DUTY)) + ROUND_HALF_UP;
    g_telem.pwm_duty = static_cast<uint16_t>(scaled_counts);
}

// -----------------------------------------------------------------------------
// Arduino Entry Points
// -----------------------------------------------------------------------------
void setup() {
    pinMode(PWM_OUTPUT_PIN, OUTPUT);

#if defined(ARDUINO_ARCH_ESP32)
    analogReadResolution(12);
    analogSetPinAttenuation(ADC_INPUT_PIN, ADC_11db);
#if ESP_ARDUINO_VERSION_MAJOR >= 3
    analogWriteResolution(PWM_OUTPUT_PIN, PWM_RES_BITS);
#else
    analogWriteResolution(PWM_RES_BITS);
#endif
#elif defined(ARDUINO_ARCH_SAMD) || defined(ARDUINO_ARCH_RP2040)
    analogReadResolution(12);
    analogWriteResolution(PWM_RES_BITS);
#endif

    g_cal = compute_calibration(
        CAL_INPUT_LOW_MV,
        CAL_INPUT_HIGH_MV,
        CAL_VOLT_LOW,
        CAL_VOLT_HIGH
    );

    analogWrite(PWM_OUTPUT_PIN, 0);
}

void loop() {
#if defined(ARDUINO_ARCH_ESP32)
    const uint16_t input_mv = static_cast<uint16_t>(analogReadMilliVolts(ADC_INPUT_PIN));
#else
    const uint32_t raw = static_cast<uint32_t>(analogRead(ADC_INPUT_PIN));
    const uint16_t input_mv = static_cast<uint16_t>(
        (raw * ADC_REFERENCE_MV + ADC_MAX_COUNTS / 2U) / ADC_MAX_COUNTS);
#endif
    process_sample(input_mv);
    analogWrite(PWM_OUTPUT_PIN, static_cast<int>(g_telem.pwm_duty));
}
