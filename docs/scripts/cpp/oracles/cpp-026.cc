#include "../CPP-026/components/irrigation_component.cpp"
#include "../CPP-026/cpp-026-esphome-irrigation.cpp"

#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <string>
#include <vector>

namespace {

struct TraceStep {
    uint32_t dt_ms;
    uint16_t soil_adc;
    float temp_c;
    float rh_pct;
    bool tank_ok;
    bool i2c_nack;
    bool corrupt_crc;
};

struct EventRecord {
    uint32_t time_ms;
    std::string kind;
    int value;

    bool operator==(const EventRecord& other) const {
        return time_ms == other.time_ms && kind == other.kind && value == other.value;
    }
};

uint32_t g_clock_ms = 0UL;
bool     g_pin_out[32] = {};
bool     g_pin_high[32] = {};
uint16_t g_soil_adc = 2300U;
bool     g_tank_ok = true;
uint8_t  g_i2c_frame[ext_sensor::FRAME_BYTES] = {};
bool     g_i2c_ack = true;

void encode_sht3x_frame(uint8_t out[ext_sensor::FRAME_BYTES],
                        float temp_c,
                        float rh_pct,
                        bool corrupt_crc = false) {
    const float t_norm = (temp_c + 45.0f) / 175.0f;
    const float rh_norm = rh_pct / 100.0f;
    const uint16_t raw_t = static_cast<uint16_t>(std::lround(t_norm * 65535.0f));
    const uint16_t raw_rh = static_cast<uint16_t>(std::lround(rh_norm * 65535.0f));

    out[0] = static_cast<uint8_t>((raw_t >> 8U) & 0xFFU);
    out[1] = static_cast<uint8_t>(raw_t & 0xFFU);
    out[2] = ext_sensor::crc8_sht3x(out, 2U);

    out[3] = static_cast<uint8_t>((raw_rh >> 8U) & 0xFFU);
    out[4] = static_cast<uint8_t>(raw_rh & 0xFFU);
    out[5] = ext_sensor::crc8_sht3x(out + 3U, 2U);

    if (corrupt_crc) {
        out[2] ^= 0xFFU;
    }
}

void set_sensors(uint16_t soil_adc,
                 float temp_c,
                 float rh_pct,
                 bool tank_ok = true,
                 bool i2c_nack = false,
                 bool corrupt_crc = false) {
    g_soil_adc = soil_adc;
    g_tank_ok = tank_ok;
    g_i2c_ack = !i2c_nack;
    encode_sht3x_frame(g_i2c_frame, temp_c, rh_pct, corrupt_crc);
}

void reset_sim(uint32_t start_ms = 0UL) {
    g_clock_ms = start_ms;
    for (bool& cfg : g_pin_out) cfg = false;
    for (bool& lvl : g_pin_high) lvl = false;
    set_sensors(2300U, 22.0f, 55.0f, true);
    setup();
}

void step_after(uint32_t dt_ms) {
    g_clock_ms += dt_ms;
    loop();
}

void attach_event_logger(esphome::irrigation_node::IrrigationTelemetryNode& node,
                         const esphome::irrigation_node::IClockPort& clock,
                         std::vector<EventRecord>& log) {
    node.valve_switch().add_on_state_callback([&](bool open) {
        log.push_back(EventRecord{clock.now_ms(), "valve", open ? 1 : 0});
    });
    node.add_on_alarm_callback([&](esphome::irrigation_node::AlarmCode code, bool active) {
        log.push_back(EventRecord{
            clock.now_ms(),
            "alarm_" + std::to_string(static_cast<unsigned>(code)),
            active ? 1 : 0
        });
    });
    node.soil_moisture_sensor().add_on_state_callback([&](float pct) {
        log.push_back(EventRecord{clock.now_ms(), "soil_x10", static_cast<int>(std::lround(pct * 10.0f))});
    });
    node.air_temp_sensor().add_on_state_callback([&](float temp_c) {
        log.push_back(EventRecord{clock.now_ms(), "temp_x10", static_cast<int>(std::lround(temp_c * 10.0f))});
    });
}

class MockTransport final : public ext_sensor::ITransport {
public:
    uint8_t frame[ext_sensor::FRAME_BYTES] = {};
    bool ack = true;

    bool read_registers(uint8_t addr, uint8_t* out, size_t len) override {
        assert(addr == ext_sensor::DEFAULT_I2C_ADDR);
        if (!ack || len != ext_sensor::FRAME_BYTES) {
            return false;
        }
        std::memcpy(out, frame, len);
        return true;
    }
};

class MockActuators final : public esphome::irrigation_node::IActuatorPort {
public:
    bool valve_open = false;
    bool alarm_led = false;

    void set_valve(bool open) override { valve_open = open; }
    void set_alarm_led(bool active) override { alarm_led = active; }
};

class MockClock final : public esphome::irrigation_node::IClockPort {
public:
    uint32_t ms = 0UL;
    uint32_t now_ms() const override { return ms; }
};

} // namespace

namespace hal {

uint32_t uptime_ms() { return g_clock_ms; }

bool i2c_read(uint8_t addr, uint8_t* out, size_t len) {
    assert(addr == ext_sensor::DEFAULT_I2C_ADDR);
    if (!g_i2c_ack || len != ext_sensor::FRAME_BYTES) {
        return false;
    }
    std::memcpy(out, g_i2c_frame, len);
    return true;
}

uint16_t adc_read_soil() { return g_soil_adc; }

bool gpio_read_tank_ok() { return g_tank_ok; }

void gpio_set_output(uint8_t pin) {
    assert(pin < 32U);
    g_pin_out[pin] = true;
}

void gpio_write(uint8_t pin, bool level) {
    assert(pin < 32U);
    assert(g_pin_out[pin]);
    g_pin_high[pin] = level;
}

} // namespace hal

int main() {
    using namespace esphome::irrigation_node;

    // 1. Steady initial band (45% soil, 22 C, 55% RH): valve remains OFF, no alarms.
    reset_sim(0UL);
    assert(g_pin_out[PIN_VALVE_RELAY] && !g_pin_high[PIN_VALVE_RELAY]);
    assert(g_pin_out[PIN_ALARM_LED] && !g_pin_high[PIN_ALARM_LED]);

    float last_soil_cb = -1.0f;
    float last_temp_cb = -100.0f;
    float last_hum_cb = -1.0f;
    int switch_cb_count = 0;
    int alarm_cb_count = 0;

    node_app::g_node.soil_moisture_sensor().add_on_state_callback([&](float v) { last_soil_cb = v; });
    node_app::g_node.air_temp_sensor().add_on_state_callback([&](float v) { last_temp_cb = v; });
    node_app::g_node.air_humidity_sensor().add_on_state_callback([&](float v) { last_hum_cb = v; });
    node_app::g_node.valve_switch().add_on_state_callback([&](bool) { ++switch_cb_count; });
    node_app::g_node.add_on_alarm_callback([&](AlarmCode, bool) { ++alarm_cb_count; });

    step_after(0UL);
    assert(!node_app::g_node.is_valve_open() && !g_pin_high[PIN_VALVE_RELAY]);
    assert(!node_app::g_node.any_alarm_active() && !g_pin_high[PIN_ALARM_LED]);
    assert(std::fabs(last_soil_cb - 45.0f) < 0.1f);
    assert(std::fabs(last_temp_cb - 22.0f) < 0.05f);
    assert(std::fabs(last_hum_cb - 55.0f) < 0.05f);

    // 2. Soil hysteresis: open < 30%, retain [30%, 55%), close >= 55%, retain > 30%.
    set_sensors(2640U, 22.0f, 55.0f); // 28.0%
    step_after(1000UL);
    assert(node_app::g_node.is_valve_open() && g_pin_high[PIN_VALVE_RELAY]);
    assert(node_app::g_node.valve_switch().get_state());
    assert(switch_cb_count == 1);

    set_sensors(2500U, 22.0f, 55.0f); // 35.0% -> stays open
    step_after(1000UL);
    assert(node_app::g_node.is_valve_open());

    set_sensors(2200U, 22.0f, 55.0f); // 50.0% -> stays open
    step_after(1000UL);
    assert(node_app::g_node.is_valve_open());

    set_sensors(2080U, 22.0f, 55.0f); // 56.0% -> closes
    step_after(1000UL);
    assert(!node_app::g_node.is_valve_open() && !g_pin_high[PIN_VALVE_RELAY]);
    assert(switch_cb_count == 2);

    set_sensors(2580U, 22.0f, 55.0f); // 31.0% -> stays closed
    step_after(1000UL);
    assert(!node_app::g_node.is_valve_open());

    // 3. Frost lockout hysteresis (<= 4.0 C trips, >= 6.0 C clears) overrides dry soil.
    set_sensors(2700U, 3.5f, 70.0f); // 25.0% dry + 3.5 C frost
    step_after(1000UL);
    assert(node_app::g_node.frost_lockout_alarm().get_state());
    assert(node_app::g_node.any_alarm_active() && g_pin_high[PIN_ALARM_LED]);
    assert(!node_app::g_node.is_valve_open() && !g_pin_high[PIN_VALVE_RELAY]);

    set_sensors(2700U, 5.0f, 70.0f); // 5.0 C retains frost lockout
    step_after(1000UL);
    assert(node_app::g_node.frost_lockout_alarm().get_state());
    assert(!node_app::g_node.is_valve_open());

    set_sensors(2700U, 6.2f, 65.0f); // 6.2 C clears frost -> dry soil opens valve
    step_after(1000UL);
    assert(!node_app::g_node.frost_lockout_alarm().get_state());
    assert(!node_app::g_node.any_alarm_active() && !g_pin_high[PIN_ALARM_LED]);
    assert(node_app::g_node.is_valve_open() && g_pin_high[PIN_VALVE_RELAY]);

    // 4. Tank low alarm forces valve OFF and blocks manual switch::turn_on().
    set_sensors(2700U, 20.0f, 50.0f, false);
    step_after(1000UL);
    assert(node_app::g_node.tank_low_alarm().get_state());
    assert(!node_app::g_node.is_valve_open() && g_pin_high[PIN_ALARM_LED]);
    node_app::g_node.valve_switch().turn_on();
    assert(!node_app::g_node.is_valve_open() && !node_app::g_node.valve_switch().get_state());

    set_sensors(2080U, 20.0f, 50.0f, true); // refill tank with wet soil
    step_after(1000UL);
    assert(!node_app::g_node.tank_low_alarm().get_state());
    assert(!node_app::g_node.any_alarm_active() && !g_pin_high[PIN_ALARM_LED]);

    // 5. External SHT3x CRC-8 corruption & I2C NACK debounce (2 consecutive faults).
    set_sensors(2700U, 22.0f, 55.0f, true); // open valve
    step_after(1000UL);
    assert(node_app::g_node.is_valve_open());

    set_sensors(2700U, 22.0f, 55.0f, true, false, true); // 1st bad CRC -> no fault yet
    step_after(1000UL);
    assert(!node_app::g_node.sensor_fault_alarm().get_state());
    assert(node_app::g_node.is_valve_open());

    set_sensors(2700U, 22.0f, 55.0f, true, true, false); // 2nd error (I2C NACK) -> trips fault
    step_after(1000UL);
    assert(node_app::g_node.sensor_fault_alarm().get_state());
    assert(!node_app::g_node.is_valve_open() && g_pin_high[PIN_ALARM_LED]);

    set_sensors(2080U, 22.0f, 55.0f, true); // valid read clears sensor fault
    step_after(1000UL);
    assert(!node_app::g_node.sensor_fault_alarm().get_state());
    assert(!g_pin_high[PIN_ALARM_LED]);

    // 6. Capacitive soil ADC out-of-range debounce.
    set_sensors(4050U, 22.0f, 55.0f, true);
    step_after(1000UL);
    assert(!node_app::g_node.sensor_fault_alarm().get_state());
    set_sensors(50U, 22.0f, 55.0f, true);
    step_after(1000UL);
    assert(node_app::g_node.sensor_fault_alarm().get_state());
    set_sensors(2080U, 22.0f, 55.0f, true);
    step_after(1000UL);
    assert(!node_app::g_node.sensor_fault_alarm().get_state());
    assert(alarm_cb_count > 0);

    // 7. 30 s max continuous runtime watchdog across 32-bit millis rollover.
    reset_sim(0xFFFFD8F0UL); // UINT32_MAX - 9999
    set_sensors(2640U, 22.0f, 55.0f, true);
    step_after(0UL); // t = 0xFFFFD8F0 -> valve opens
    assert(node_app::g_node.is_valve_open());
    for (int sec = 1; sec <= 29; ++sec) {
        step_after(1000UL);
        assert(!node_app::g_node.max_runtime_alarm().get_state());
        assert(node_app::g_node.is_valve_open());
    }
    step_after(1000UL); // elapsed == 30000 ms after rollover!
    assert(node_app::g_node.max_runtime_alarm().get_state());
    assert(!node_app::g_node.is_valve_open() && g_pin_high[PIN_ALARM_LED]);
    node_app::g_node.valve_switch().turn_on();
    assert(!node_app::g_node.is_valve_open());

    node_app::g_node.clear_alarms();
    assert(!node_app::g_node.max_runtime_alarm().get_state());
    assert(!node_app::g_node.any_alarm_active());

    // 8. Determinism check: identical sensor trace across two independent node/adapter instances.
    const std::vector<TraceStep> trace = {
        {0UL,    2300U, 22.0f, 55.0f, true,  false, false},
        {1000UL, 2650U, 21.5f, 56.0f, true,  false, false},
        {1000UL, 2400U, 21.5f, 56.0f, true,  false, false},
        {1000UL, 2400U, 3.8f,  60.0f, true,  false, false},
        {1000UL, 2400U, 6.5f,  58.0f, true,  false, false},
        {1000UL, 2400U, 20.0f, 50.0f, false, false, false},
        {1000UL, 2400U, 20.0f, 50.0f, true,  true,  false},
        {1000UL, 2400U, 20.0f, 50.0f, true,  false, true},
        {1000UL, 2050U, 20.0f, 50.0f, true,  false, false},
    };

    std::vector<EventRecord> hal_log;
    reset_sim(0UL);
    attach_event_logger(node_app::g_node, node_app::g_clock, hal_log);
    for (const TraceStep& s : trace) {
        set_sensors(s.soil_adc, s.temp_c, s.rh_pct, s.tank_ok, s.i2c_nack, s.corrupt_crc);
        step_after(s.dt_ms);
    }

    std::vector<EventRecord> standalone_log;
    MockTransport mock_i2c;
    ext_sensor::EnvSensorDriver mock_drv(mock_i2c);
    uint16_t mock_soil_adc = 2300U;
    bool mock_tank_ok = true;
    EnvSensorAdapter mock_adapter(
        mock_drv,
        [&]() -> uint16_t { return mock_soil_adc; },
        [&]() -> bool { return mock_tank_ok; }
    );
    MockActuators mock_act;
    MockClock mock_clk;
    IrrigationTelemetryNode standalone_node(mock_adapter, mock_act, mock_clk);
    standalone_node.setup();
    attach_event_logger(standalone_node, mock_clk, standalone_log);
    for (const TraceStep& s : trace) {
        mock_clk.ms += s.dt_ms;
        mock_soil_adc = s.soil_adc;
        mock_tank_ok = s.tank_ok;
        mock_i2c.ack = !s.i2c_nack;
        encode_sht3x_frame(mock_i2c.frame, s.temp_c, s.rh_pct, s.corrupt_crc);
        standalone_node.update();
    }

    assert(!hal_log.empty());
    assert(hal_log == standalone_log);

    return 0;
}
