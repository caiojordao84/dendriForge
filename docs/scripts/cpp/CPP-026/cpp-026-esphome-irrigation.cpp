/**
 * @file cpp-026-esphome-irrigation.cpp
 * @brief Platform-agnostic ESPHome-compatible irrigation and telemetry node (CPP-026).
 *
 * Bridges the MCU-agnostic HAL to the ESPHome PollingComponent, external I2C
 * sensor driver library, adapter ports, and entity/alarm callbacks.
 */

#include <stddef.h>
#include <stdint.h>

#include "components/env_sensor_lib.hpp"
#include "components/esphome_adapter.hpp"
#include "components/irrigation_component.hpp"

constexpr uint8_t PIN_VALVE_RELAY = 25U;
constexpr uint8_t PIN_ALARM_LED   = 26U;

namespace hal {

uint32_t uptime_ms();
bool     i2c_read(uint8_t addr, uint8_t* out, size_t len);
uint16_t adc_read_soil();
bool     gpio_read_tank_ok();
void     gpio_set_output(uint8_t pin);
void     gpio_write(uint8_t pin, bool level);

} // namespace hal

namespace node_app {

class HalI2cTransport final : public ext_sensor::ITransport {
public:
    bool read_registers(uint8_t addr, uint8_t* out, size_t len) override {
        return hal::i2c_read(addr, out, len);
    }
};

class HalActuatorPort final : public esphome::irrigation_node::IActuatorPort {
public:
    void init() {
        hal::gpio_set_output(PIN_VALVE_RELAY);
        hal::gpio_set_output(PIN_ALARM_LED);
        set_valve(false);
        set_alarm_led(false);
    }

    void set_valve(bool open) override {
        hal::gpio_write(PIN_VALVE_RELAY, open);
    }

    void set_alarm_led(bool active) override {
        hal::gpio_write(PIN_ALARM_LED, active);
    }
};

class HalClockPort final : public esphome::irrigation_node::IClockPort {
public:
    uint32_t now_ms() const override {
        return hal::uptime_ms();
    }
};

HalI2cTransport g_i2c_transport;
ext_sensor::EnvSensorDriver g_env_driver(g_i2c_transport, ext_sensor::DEFAULT_I2C_ADDR);
esphome::irrigation_node::EnvSensorAdapter g_sensor_adapter(
    g_env_driver,
    []() -> uint16_t { return hal::adc_read_soil(); },
    []() -> bool { return hal::gpio_read_tank_ok(); }
);
HalActuatorPort g_actuators;
HalClockPort g_clock;
esphome::irrigation_node::IrrigationTelemetryNode g_node(
    g_sensor_adapter,
    g_actuators,
    g_clock,
    esphome::irrigation_node::DEFAULT_UPDATE_INTERVAL_MS
);

uint32_t g_last_poll_ms = 0UL;
bool g_first_poll_done = false;

} // namespace node_app

inline void setup() {
    node_app::g_actuators.init();
    node_app::g_node.setup();
    node_app::g_last_poll_ms = hal::uptime_ms();
    node_app::g_first_poll_done = false;
}

inline void loop() {
    node_app::g_node.loop();
    const uint32_t now = hal::uptime_ms();
    const uint32_t interval = node_app::g_node.get_update_interval();
    if (!node_app::g_first_poll_done || (now - node_app::g_last_poll_ms) >= interval) {
        node_app::g_last_poll_ms = now;
        node_app::g_first_poll_done = true;
        node_app::g_node.update();
    }
}
