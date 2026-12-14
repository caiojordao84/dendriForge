#include "../CPP-020/cpp-020-template-sensor-node.cpp"

#include <cassert>
#include <cmath>
#include <cstdint>
#include <limits>

namespace {

uint32_t g_clock_ms = 0UL;
uint16_t g_adc_raw[3] = {250U, 500U, 660U};
bool g_adc_init[3] = {};
bool g_out_cfg[4] = {};
bool g_out_high[4] = {};

constexpr uint32_t fnv1a_ref_step(const char* s, size_t n, size_t i, uint32_t h) {
    return (i >= n)
        ? h
        : fnv1a_ref_step(
              s,
              n,
              i + 1U,
              static_cast<uint32_t>(
                  (static_cast<uint64_t>(h ^ static_cast<uint8_t>(s[i])) * 16777619ULL) &
                  0xFFFFFFFFULL
              )
          );
}

constexpr uint32_t fnv1a_ref(const char* s, size_t n) {
    return fnv1a_ref_step(s, n, 0U, 2166136261UL);
}

using namespace units::literals;

// Compile-time checks across all 4 UDL categories.
static_assert(2000_mV == 2000, "integer _mV UDL failed");
static_assert(20_ms == 20UL, "integer _ms UDL failed");
static_assert(35.0_C == 350, "floating _C UDL failed");
static_assert(-5.5_C == -55, "negative _C UDL failed");
static_assert(101.3_kPa == 1013, "floating _kPa UDL failed");
static_assert('A'_ch == 0U && 'C'_ch == 2U && '9'_ch == 9U, "char _ch UDL failed");
static_assert("TEMP"_tag != "PRES"_tag, "string _tag UDL collision");
static_assert("TEMP"_tag == fnv1a_ref("TEMP", 4U), "string _tag FNV-1a mismatch");

void reset_sim(uint32_t now_ms = 0UL) {
    g_clock_ms = now_ms;
    g_adc_raw[0] = 250U; // 25.0 C
    g_adc_raw[1] = 500U; // 100.0 kPa
    g_adc_raw[2] = 660U; // 3300 mV
    for (bool& flag : g_adc_init) flag = false;
    for (bool& flag : g_out_cfg) flag = false;
    for (bool& lvl : g_out_high) lvl = false;
    setup();
}

void step_after(uint32_t delta_ms) {
    g_clock_ms += delta_ms;
    loop();
}

} // namespace

void hal::adc_init(uint8_t channel) {
    assert(channel < 3U);
    g_adc_init[channel] = true;
}

uint16_t hal::adc_read_raw(uint8_t channel) {
    assert(channel < 3U && g_adc_init[channel]);
    return g_adc_raw[channel];
}

void hal::gpio_set_output(uint8_t pin) {
    assert(pin < 4U && !g_out_high[pin]);
    g_out_cfg[pin] = true;
}

void hal::gpio_write(uint8_t pin, bool level) {
    assert(pin < 4U && (g_out_cfg[pin] || !level));
    g_out_high[pin] = level;
}

uint32_t hal::uptime_ms() {
    return g_clock_ms;
}

static void check_function_templates() {
    assert(sensor::clamp_value<int32_t>(-5, 0, 100) == 0);
    assert(sensor::clamp_value<int32_t>(150, 0, 100) == 100);
    assert(sensor::clamp_value<int32_t>(42, 0, 100) == 42);
    assert(sensor::is_in_range(25.0f, 10.0f, 35.0f));
    assert(!sensor::is_in_range(35.1f, 10.0f, 35.0f));

    assert(sensor::scale_linear<int32_t>(500U, 0U, 1000U, 0, 1000) == 500);
    assert(sensor::scale_linear<uint16_t>(500U, 0U, 1000U, 0U, 5000U) == 2500U);
    const float fval = sensor::scale_linear<float>(500U, 0U, 1000U, 0.0f, 100.0f);
    assert(std::fabs(fval - 50.0f) < 1e-4f);
}

static void check_identical_alarms_across_instantiations() {
    using sensor::AlarmState;
    using sensor::AlarmThresholds;
    using sensor::FilteredChannel;
    using sensor::RingFilter;
    using sensor::SensorChannel;

    SensorChannel<int32_t, RingFilter<int32_t, 4>> ch_i32(
        "T32"_tag, 'A'_ch, AlarmThresholds<int32_t>{100, 350, 20, -400, 1000, 3U}
    );
    SensorChannel<int16_t, RingFilter<int16_t, 4>> ch_i16(
        "T16"_tag, 'A'_ch, AlarmThresholds<int16_t>{100, 350, 20, -400, 1000, 3U}
    );
    FilteredChannel<float, 4> ch_f32(
        "TF32"_tag, 'A'_ch, AlarmThresholds<float>{100.0f, 350.0f, 20.0f, -400.0f, 1000.0f, 3U}
    );

    const int32_t trace[] = {
        250, 250, 250, 250,       // Normal (avg 250)
        400, 400, 400, 400,       // HighAlarm (avg 400 > 350)
        340, 340, 340, 340,       // Stay HighAlarm in hysteresis band (340 > 330)
        320, 320, 320, 320,       // Clear to Normal (avg 320 <= 330)
        80, 80, 80, 80,           // LowAlarm (avg 80 < 100)
        110, 110, 110, 110,       // Stay LowAlarm in hysteresis band (110 < 120)
        130, 130, 130, 130,       // Clear to Normal (avg 130 >= 120)
        1500, 1500,               // 2 out-of-range samples: still Normal before fault_limit=3
        1500,                     // 3rd fault -> SensorFault
        250                       // Valid sample recovers back to Normal (avg 190)
    };
    const AlarmState expected[] = {
        AlarmState::Normal, AlarmState::Normal, AlarmState::Normal, AlarmState::Normal,
        AlarmState::Normal, AlarmState::Normal, AlarmState::HighAlarm, AlarmState::HighAlarm,
        AlarmState::HighAlarm, AlarmState::HighAlarm, AlarmState::HighAlarm, AlarmState::HighAlarm,
        AlarmState::HighAlarm, AlarmState::Normal, AlarmState::Normal, AlarmState::Normal,
        AlarmState::Normal, AlarmState::Normal, AlarmState::Normal, AlarmState::LowAlarm,
        AlarmState::LowAlarm, AlarmState::LowAlarm, AlarmState::LowAlarm, AlarmState::LowAlarm,
        AlarmState::LowAlarm, AlarmState::Normal, AlarmState::Normal, AlarmState::Normal,
        AlarmState::Normal, AlarmState::Normal,
        AlarmState::SensorFault,
        AlarmState::Normal
    };

    for (size_t i = 0U; i < sizeof(trace) / sizeof(trace[0]); ++i) {
        const AlarmState s32 = ch_i32.push_sample(trace[i]);
        const AlarmState s16 = ch_i16.push_sample(static_cast<int16_t>(trace[i]));
        const AlarmState sf = ch_f32.push_sample(static_cast<float>(trace[i]));
        assert(s32 == expected[i]);
        assert(s16 == expected[i]);
        assert(sf == expected[i]);
    }

    // Exercise feed_batch template deduction on array size.
    ch_i32.reset();
    const int32_t batch[4] = {400, 400, 400, 400};
    assert(sensor::feed_batch(ch_i32, batch) == AlarmState::HighAlarm);
}

static void check_node_loop_and_rollover() {
    reset_sim(std::numeric_limits<uint32_t>::max() - 30UL);
    step_after(0UL); // Initial sample due immediately
    assert(!g_out_high[cfg::PIN_TEMP_ALARM]);
    assert(!g_out_high[cfg::PIN_PRES_ALARM]);
    assert(!g_out_high[cfg::PIN_VOLT_ALARM]);
    assert(!g_out_high[cfg::PIN_ANY_FAULT]);

    // Trigger HighAlarm on TEMP (raw 420 -> 42.0 C) after filling 4-sample window across rollover.
    g_adc_raw[0] = 420U;
    for (int i = 0; i < 4; ++i) {
        step_after(20UL);
    }
    assert(g_out_high[cfg::PIN_TEMP_ALARM]);
    assert(!g_out_high[cfg::PIN_PRES_ALARM]);
    assert(!g_out_high[cfg::PIN_VOLT_ALARM]);

    // Drop to 34.0 C (raw 340): stays HighAlarm due to 2.0 C hysteresis.
    g_adc_raw[0] = 340U;
    for (int i = 0; i < 4; ++i) {
        step_after(20UL);
    }
    assert(g_out_high[cfg::PIN_TEMP_ALARM]);

    // Drop to 30.0 C (raw 300 <= 33.0 C): clears.
    g_adc_raw[0] = 300U;
    for (int i = 0; i < 4; ++i) {
        step_after(20UL);
    }
    assert(!g_out_high[cfg::PIN_TEMP_ALARM]);

    // Trigger PRES HighAlarm (raw 800 -> 160.0 kPa > 140.0 kPa) and VOLT LowAlarm (raw 200 -> 1000 mV).
    g_adc_raw[1] = 800U;
    g_adc_raw[2] = 200U;
    for (int i = 0; i < 4; ++i) {
        step_after(20UL);
    }
    assert(g_out_high[cfg::PIN_PRES_ALARM]);
    assert(g_out_high[cfg::PIN_VOLT_ALARM]);
    assert(!g_out_high[cfg::PIN_ANY_FAULT]);

    // Out-of-range ADC on TEMP (> 1000) for 3 samples triggers SensorFault -> PIN_ANY_FAULT.
    g_adc_raw[0] = 1020U;
    step_after(20UL);
    assert(!g_out_high[cfg::PIN_ANY_FAULT]);
    step_after(20UL);
    assert(!g_out_high[cfg::PIN_ANY_FAULT]);
    step_after(20UL);
    assert(g_out_high[cfg::PIN_ANY_FAULT]);

    // Valid reading recovers from SensorFault.
    g_adc_raw[0] = 250U;
    step_after(20UL);
    assert(!g_out_high[cfg::PIN_ANY_FAULT]);
}

int main() {
    check_function_templates();
    check_identical_alarms_across_instantiations();
    check_node_loop_and_rollover();
    return 0;
}
