/**
 * @file cpp-003-adc-pwm-calibration.cpp
 * @brief Platform-agnostic ADC calibration to PWM duty controller (CPP-003).
 *
 * Demonstrates lexical coverage of floating-point types (float, double,
 * long double), scientific notation exponents, explicit type casts, and
 * boolean logic for two-point ADC calibration, range clamping, and
 * declared-resolution PWM duty calculation.
 */

#include <cstdint>

// -----------------------------------------------------------------------------
// Calibration & Resolution Constants
// -----------------------------------------------------------------------------
namespace cfg {

constexpr uint8_t     ADC_CHANNEL         = 0U;
constexpr uint8_t     PWM_CHANNEL         = 1U;

// Declared hardware resolutions
constexpr uint8_t     ADC_RES_BITS        = 12U;
constexpr uint16_t    ADC_MAX_COUNTS      = 4095U;
constexpr uint16_t    ADC_REFERENCE_MV    = 5000U;
constexpr uint8_t     PWM_RES_BITS        = 10U;
constexpr uint16_t    PWM_MAX_DUTY        = 1023U;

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

} // namespace cfg

// -----------------------------------------------------------------------------
// Platform-Agnostic Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

void     adc_init(uint8_t channel, uint8_t resolution_bits);
uint16_t adc_read_raw(uint8_t channel);
void     pwm_init(uint8_t channel, uint8_t resolution_bits);
void     pwm_write_duty(uint8_t channel, uint16_t duty_counts);

} // namespace hal

// -----------------------------------------------------------------------------
// Calibration & PWM Mapping Logic
// -----------------------------------------------------------------------------
namespace app {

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
    const bool valid_span  = (input_span > cfg::MIN_SPAN_EPSILON);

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
        g_telem.calibrated_v = cfg::VOLT_OUT_MIN;
        g_telem.duty_percent = 0.0f;
        g_telem.pwm_duty     = 0U;
        g_telem.under_range  = false;
        g_telem.over_range   = false;
        return;
    }

    // Apply linear calibration in extended precision, then narrow to double
    const long double input_ld  = static_cast<long double>(input_mv);
    const double      unclamped_v = static_cast<double>((input_ld * g_cal.gain_v_per_mv) + g_cal.offset_v);

    g_telem.under_range = (unclamped_v < cfg::VOLT_OUT_MIN);
    g_telem.over_range  = (unclamped_v > cfg::VOLT_OUT_MAX);

    double clamped_v = unclamped_v;
    if (g_telem.under_range) {
        clamped_v = cfg::VOLT_OUT_MIN;
    } else if (g_telem.over_range) {
        clamped_v = cfg::VOLT_OUT_MAX;
    }
    g_telem.calibrated_v = clamped_v;

    // Normalize voltage to [0.0f, 1.0f] and quantize to declared PWM resolution
    const double volt_span = cfg::VOLT_OUT_MAX - cfg::VOLT_OUT_MIN;
    float ratio = static_cast<float>((clamped_v - cfg::VOLT_OUT_MIN) / volt_span);

    if (ratio < cfg::DUTY_MIN_RATIO) {
        ratio = cfg::DUTY_MIN_RATIO;
    } else if (ratio > cfg::DUTY_MAX_RATIO) {
        ratio = cfg::DUTY_MAX_RATIO;
    }

    g_telem.duty_percent = ratio * cfg::PERCENT_SCALE;
    const float scaled_counts = (ratio * static_cast<float>(cfg::PWM_MAX_DUTY)) + cfg::ROUND_HALF_UP;
    g_telem.pwm_duty = static_cast<uint16_t>(scaled_counts);
}

} // namespace app

// -----------------------------------------------------------------------------
// Entry Points
// -----------------------------------------------------------------------------
void setup() {
    hal::adc_init(cfg::ADC_CHANNEL, cfg::ADC_RES_BITS);
    hal::pwm_init(cfg::PWM_CHANNEL, cfg::PWM_RES_BITS);

    app::g_cal = app::compute_calibration(
        cfg::CAL_INPUT_LOW_MV,
        cfg::CAL_INPUT_HIGH_MV,
        cfg::CAL_VOLT_LOW,
        cfg::CAL_VOLT_HIGH
    );

    hal::pwm_write_duty(cfg::PWM_CHANNEL, 0U);
}

void loop() {
    const uint16_t raw = hal::adc_read_raw(cfg::ADC_CHANNEL);
    const uint16_t input_mv = static_cast<uint16_t>(
        (static_cast<uint32_t>(raw) * cfg::ADC_REFERENCE_MV + cfg::ADC_MAX_COUNTS / 2U)
        / cfg::ADC_MAX_COUNTS);
    app::process_sample(input_mv);
    hal::pwm_write_duty(cfg::PWM_CHANNEL, app::g_telem.pwm_duty);
}
