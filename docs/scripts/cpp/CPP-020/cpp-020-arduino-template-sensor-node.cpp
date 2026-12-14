/**
 * @file cpp-020-arduino-template-sensor-node.cpp
 * @brief Arduino Uno variant of the CPP-020 reusable template sensor node.
 *
 * Mirrors all class/function templates, nested instantiation (>>), alias
 * templates, and four user-defined literal categories of
 * cpp-020-template-sensor-node.cpp using Arduino analogRead(A0..A2),
 * digitalWrite(D8..D11), and millis().
 */

#include <Arduino.h>
#include <stddef.h>
#include <stdint.h>

// -----------------------------------------------------------------------------
// User-Defined Literals (Integer, Floating-Point, Character & String)
// -----------------------------------------------------------------------------
namespace units {
namespace literals {

constexpr int32_t round_deci(long double v) {
    return (v >= 0.0L)
        ? static_cast<int32_t>((v * 10.0L) + 0.5L)
        : static_cast<int32_t>((v * 10.0L) - 0.5L);
}

constexpr uint32_t fnv1a_step(const char* s, size_t n, size_t i, uint32_t h) {
    return (i >= n)
        ? h
        : fnv1a_step(
              s,
              n,
              i + 1U,
              static_cast<uint32_t>(
                  (static_cast<uint64_t>(h ^ static_cast<uint8_t>(s[i])) * 16777619ULL) &
                  0xFFFFFFFFULL
              )
          );
}

constexpr int32_t operator"" _mV(unsigned long long v) {
    return static_cast<int32_t>(v);
}

constexpr uint32_t operator"" _ms(unsigned long long v) {
    return static_cast<uint32_t>(v);
}

constexpr int32_t operator"" _C(long double v) {
    return round_deci(v);
}

constexpr int32_t operator"" _kPa(long double v) {
    return round_deci(v);
}

constexpr uint8_t operator"" _ch(char c) {
    return (c >= 'A' && c <= 'Z')
        ? static_cast<uint8_t>(c - 'A')
        : ((c >= '0' && c <= '9') ? static_cast<uint8_t>(c - '0') : 0xFFU);
}

constexpr uint32_t operator"" _tag(const char* s, size_t n) {
    return fnv1a_step(s, n, 0U, 2166136261UL);
}

} // namespace literals
} // namespace units

// -----------------------------------------------------------------------------
// Arduino Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

void adc_init(uint8_t /*channel*/) {}

uint16_t adc_read_raw(uint8_t channel) {
    uint8_t pin = A0;
    if (channel == 1U) {
        pin = A1;
    } else if (channel == 2U) {
        pin = A2;
    }
    const int raw = analogRead(pin);
    return (raw < 0) ? 1023U : static_cast<uint16_t>(raw);
}

void gpio_set_output(uint8_t pin) { pinMode(pin, OUTPUT); }
void gpio_write(uint8_t pin, bool level) { digitalWrite(pin, level ? HIGH : LOW); }
uint32_t uptime_ms() { return millis(); }

} // namespace hal

// -----------------------------------------------------------------------------
// Generic Sensor Templates (Functions, RingFilter, SensorChannel, SensorNode)
// -----------------------------------------------------------------------------
namespace sensor {

enum class AlarmState : uint8_t {
    Normal = 0U,
    LowAlarm,
    HighAlarm,
    SensorFault
};

template <typename T>
constexpr T clamp_value(T value, T lo, T hi) {
    return (value < lo) ? lo : ((value > hi) ? hi : value);
}

template <typename T>
constexpr bool is_in_range(T value, T lo, T hi) {
    return (value >= lo) && (value <= hi);
}

template <typename OutT, typename InT>
OutT scale_linear(InT raw, InT raw_min, InT raw_max, OutT out_min, OutT out_max) {
    if (raw <= raw_min) {
        return out_min;
    }
    if (raw >= raw_max) {
        return out_max;
    }
    const double span_in = static_cast<double>(raw_max - raw_min);
    const double span_out = static_cast<double>(out_max) - static_cast<double>(out_min);
    const double scaled = static_cast<double>(out_min) +
                          ((static_cast<double>(raw - raw_min) * span_out) / span_in);
    return static_cast<OutT>(scaled);
}

template <typename ChannelT, size_t N>
AlarmState feed_batch(ChannelT& ch, const typename ChannelT::sample_type (&samples)[N]) {
    AlarmState last = ch.state();
    for (size_t i = 0U; i < N; ++i) {
        last = ch.push_sample(samples[i]);
    }
    return last;
}

template <typename T, size_t WindowSize>
class RingFilter {
public:
    RingFilter() : buf_{}, head_(0U), count_(0U) {}

    void reset() {
        head_ = 0U;
        count_ = 0U;
    }

    void push(T value) {
        buf_[head_] = value;
        head_ = static_cast<size_t>((head_ + 1U) % WindowSize);
        if (count_ < WindowSize) {
            ++count_;
        }
    }

    size_t count() const { return count_; }
    bool full() const { return count_ == WindowSize; }

    T mean() const {
        if (count_ == 0U) {
            return static_cast<T>(0);
        }
        double sum = 0.0;
        for (size_t i = 0U; i < count_; ++i) {
            sum += static_cast<double>(buf_[i]);
        }
        return static_cast<T>(sum / static_cast<double>(count_));
    }

private:
    T      buf_[WindowSize];
    size_t head_;
    size_t count_;
};

template <typename T>
struct AlarmThresholds {
    T       low_limit;
    T       high_limit;
    T       hysteresis;
    T       valid_min;
    T       valid_max;
    uint8_t fault_limit;
};

template <typename SampleT, typename FilterT>
class SensorChannel {
public:
    using sample_type = SampleT;
    using filter_type = FilterT;

    SensorChannel(uint32_t tag_id,
                  uint8_t adc_channel,
                  const AlarmThresholds<SampleT>& thresholds)
        : tag_id_(tag_id),
          adc_channel_(adc_channel),
          thresholds_(thresholds),
          filter_(),
          state_(AlarmState::Normal),
          last_avg_(static_cast<SampleT>(0)),
          consecutive_faults_(0U) {}

    void reset() {
        filter_.reset();
        state_ = AlarmState::Normal;
        last_avg_ = static_cast<SampleT>(0);
        consecutive_faults_ = 0U;
    }

    AlarmState push_sample(SampleT value) {
        if (!is_in_range(value, thresholds_.valid_min, thresholds_.valid_max)) {
            if (consecutive_faults_ < thresholds_.fault_limit) {
                ++consecutive_faults_;
            }
            if (consecutive_faults_ >= thresholds_.fault_limit) {
                state_ = AlarmState::SensorFault;
            }
            return state_;
        }

        consecutive_faults_ = 0U;
        filter_.push(value);
        const SampleT avg = filter_.mean();
        last_avg_ = avg;

        if (state_ == AlarmState::SensorFault) {
            state_ = AlarmState::Normal;
        }

        const SampleT low_clear = static_cast<SampleT>(
            thresholds_.low_limit + thresholds_.hysteresis
        );
        const SampleT high_clear = static_cast<SampleT>(
            thresholds_.high_limit - thresholds_.hysteresis
        );

        if (avg < thresholds_.low_limit) {
            state_ = AlarmState::LowAlarm;
        } else if (avg > thresholds_.high_limit) {
            state_ = AlarmState::HighAlarm;
        } else if (state_ == AlarmState::LowAlarm) {
            if (avg >= low_clear) {
                state_ = AlarmState::Normal;
            }
        } else if (state_ == AlarmState::HighAlarm) {
            if (avg <= high_clear) {
                state_ = AlarmState::Normal;
            }
        } else {
            state_ = AlarmState::Normal;
        }

        return state_;
    }

    uint32_t tag_id() const { return tag_id_; }
    uint8_t adc_channel() const { return adc_channel_; }
    AlarmState state() const { return state_; }
    SampleT average() const { return last_avg_; }
    uint8_t consecutive_faults() const { return consecutive_faults_; }

private:
    uint32_t                 tag_id_;
    uint8_t                  adc_channel_;
    AlarmThresholds<SampleT> thresholds_;
    FilterT                  filter_;
    AlarmState               state_;
    SampleT                  last_avg_;
    uint8_t                  consecutive_faults_;
};

template <typename T, size_t N>
using FilteredChannel = SensorChannel<T, RingFilter<T, N>>;

template <typename Ch0, typename Ch1, typename Ch2>
class SensorNode {
public:
    SensorNode(const Ch0& c0, const Ch1& c1, const Ch2& c2)
        : ch0_(c0), ch1_(c1), ch2_(c2) {}

    void reset_all() {
        ch0_.reset();
        ch1_.reset();
        ch2_.reset();
    }

    bool any_fault() const {
        return ch0_.state() == AlarmState::SensorFault ||
               ch1_.state() == AlarmState::SensorFault ||
               ch2_.state() == AlarmState::SensorFault;
    }

    Ch0& ch0() { return ch0_; }
    Ch1& ch1() { return ch1_; }
    Ch2& ch2() { return ch2_; }

    const Ch0& ch0() const { return ch0_; }
    const Ch1& ch1() const { return ch1_; }
    const Ch2& ch2() const { return ch2_; }

private:
    Ch0 ch0_;
    Ch1 ch1_;
    Ch2 ch2_;
};

} // namespace sensor

// -----------------------------------------------------------------------------
// Node Configuration & Arduino Uno Pin Map
// -----------------------------------------------------------------------------
namespace cfg {

using namespace units::literals;

constexpr uint32_t SAMPLE_PERIOD_MS = 20_ms;
constexpr uint16_t ADC_RAW_MAX      = 1000U;

constexpr uint8_t  CH_TEMP          = 'A'_ch; // A0
constexpr uint8_t  CH_PRES          = 'B'_ch; // A1
constexpr uint8_t  CH_VOLT          = 'C'_ch; // A2

constexpr uint32_t TAG_TEMP         = "TEMP"_tag;
constexpr uint32_t TAG_PRES         = "PRES"_tag;
constexpr uint32_t TAG_VOLT         = "VOLT"_tag;

constexpr uint8_t  PIN_TEMP_ALARM   = 8U;  // D8 (PB0)
constexpr uint8_t  PIN_PRES_ALARM   = 9U;  // D9 (PB1)
constexpr uint8_t  PIN_VOLT_ALARM   = 10U; // D10 (PB2)
constexpr uint8_t  PIN_ANY_FAULT    = 11U; // D11 (PB3)

} // namespace cfg

namespace app {

using namespace units::literals;

using TempChannel = sensor::SensorChannel<int32_t, sensor::RingFilter<int32_t, 4>>;
using PresChannel = sensor::SensorChannel<int16_t, sensor::RingFilter<int16_t, 4>>;
using VoltChannel = sensor::SensorChannel<uint16_t, sensor::RingFilter<uint16_t, 4>>;

using IndustrialNode = sensor::SensorNode<
    sensor::SensorChannel<int32_t, sensor::RingFilter<int32_t, 4>>,
    sensor::SensorChannel<int16_t, sensor::RingFilter<int16_t, 4>>,
    sensor::SensorChannel<uint16_t, sensor::RingFilter<uint16_t, 4>>>;

static IndustrialNode g_node(
    TempChannel(
        cfg::TAG_TEMP,
        cfg::CH_TEMP,
        sensor::AlarmThresholds<int32_t>{10.0_C, 35.0_C, 2.0_C, -40.0_C, 100.0_C, 3U}
    ),
    PresChannel(
        cfg::TAG_PRES,
        cfg::CH_PRES,
        sensor::AlarmThresholds<int16_t>{
            static_cast<int16_t>(40.0_kPa),
            static_cast<int16_t>(140.0_kPa),
            static_cast<int16_t>(5.0_kPa),
            0,
            2000,
            3U
        }
    ),
    VoltChannel(
        cfg::TAG_VOLT,
        cfg::CH_VOLT,
        sensor::AlarmThresholds<uint16_t>{
            static_cast<uint16_t>(2000_mV),
            static_cast<uint16_t>(4500_mV),
            static_cast<uint16_t>(150_mV),
            0U,
            5000U,
            3U
        }
    )
);

static uint32_t g_last_sample_ms = 0UL;

template <typename SampleT>
static SampleT read_scaled_channel(uint8_t adc_ch, SampleT out_min, SampleT out_max, SampleT fault_val) {
    const uint16_t raw = hal::adc_read_raw(adc_ch);
    if (raw > cfg::ADC_RAW_MAX) {
        return fault_val;
    }
    return sensor::scale_linear<SampleT>(
        raw, static_cast<uint16_t>(0U), cfg::ADC_RAW_MAX, out_min, out_max
    );
}

static bool is_active_alarm(sensor::AlarmState s) {
    return s == sensor::AlarmState::LowAlarm || s == sensor::AlarmState::HighAlarm;
}

static void apply_alarm_outputs() {
    hal::gpio_write(cfg::PIN_TEMP_ALARM, is_active_alarm(g_node.ch0().state()));
    hal::gpio_write(cfg::PIN_PRES_ALARM, is_active_alarm(g_node.ch1().state()));
    hal::gpio_write(cfg::PIN_VOLT_ALARM, is_active_alarm(g_node.ch2().state()));
    hal::gpio_write(cfg::PIN_ANY_FAULT, g_node.any_fault());
}

static void node_init() {
    constexpr uint8_t output_pins[] = {
        cfg::PIN_TEMP_ALARM, cfg::PIN_PRES_ALARM, cfg::PIN_VOLT_ALARM, cfg::PIN_ANY_FAULT,
    };
    for (const uint8_t pin : output_pins) {
        hal::gpio_write(pin, false);
        hal::gpio_set_output(pin);
    }
    hal::adc_init(cfg::CH_TEMP);
    hal::adc_init(cfg::CH_PRES);
    hal::adc_init(cfg::CH_VOLT);

    g_node.reset_all();
    g_last_sample_ms = static_cast<uint32_t>(hal::uptime_ms() - cfg::SAMPLE_PERIOD_MS);
    apply_alarm_outputs();
}

static void node_step() {
    const uint32_t now_ms = hal::uptime_ms();
    if ((now_ms - g_last_sample_ms) < cfg::SAMPLE_PERIOD_MS) {
        return;
    }
    g_last_sample_ms = now_ms;

    const int32_t temp_dc = read_scaled_channel<int32_t>(cfg::CH_TEMP, 0, 1000, 1001);
    const int16_t pres_dkpa = read_scaled_channel<int16_t>(cfg::CH_PRES, 0, 2000, 2001);
    const uint16_t volt_mv = read_scaled_channel<uint16_t>(cfg::CH_VOLT, 0U, 5000U, 5001U);

    g_node.ch0().push_sample(temp_dc);
    g_node.ch1().push_sample(pres_dkpa);
    g_node.ch2().push_sample(volt_mv);
    apply_alarm_outputs();
}

} // namespace app

void setup() {
    app::node_init();
}

void loop() {
    app::node_step();
}
