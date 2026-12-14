/**
 * @file cpp-026-esp32-esphome-irrigation.cpp
 * @brief ESP32 profile for the ESPHome-compatible irrigation & telemetry node (CPP-026).
 *
 * Uses Wire I2C (SDA=21, SCL=22) for the external SHT3x-compatible sensor library
 * at 0x44, ADC1 (GPIO34) for capacitive soil moisture, INPUT_PULLUP (GPIO27) for
 * tank float level (LOW = OK), and digital outputs GPIO25 (valve) / GPIO26 (alarm).
 */

#include <Arduino.h>
#include <Wire.h>
#include <stddef.h>
#include <stdint.h>

#include "env_sensor_lib.hpp"
#include "esphome_adapter.hpp"
#include "irrigation_component.hpp"

namespace {

constexpr uint8_t PIN_SOIL_ADC   = 34U;
constexpr uint8_t PIN_TANK_FLOAT = 27U; // INPUT_PULLUP: LOW = tank OK, HIGH = empty
constexpr uint8_t PIN_VALVE_OUT  = 25U;
constexpr uint8_t PIN_ALARM_LED  = 26U;
constexpr int     PIN_I2C_SDA    = 21;
constexpr int     PIN_I2C_SCL    = 22;

class Esp32I2cTransport final : public ext_sensor::ITransport {
public:
    bool read_registers(uint8_t addr, uint8_t* out, size_t len) override {
        Wire.beginTransmission(addr);
        Wire.write(0x2CU);
        Wire.write(0x06U);
        if (Wire.endTransmission(false) != 0) {
            return false;
        }
        const uint8_t received = Wire.requestFrom(static_cast<uint16_t>(addr),
                                                  static_cast<uint8_t>(len),
                                                  true);
        if (received != len) {
            return false;
        }
        for (size_t i = 0U; i < len; ++i) {
            const int b = Wire.read();
            if (b < 0) {
                return false;
            }
            out[i] = static_cast<uint8_t>(b);
        }
        return true;
    }
};

class Esp32ActuatorPort final : public esphome::irrigation_node::IActuatorPort {
public:
    void set_valve(bool open) override {
        digitalWrite(PIN_VALVE_OUT, open ? HIGH : LOW);
    }

    void set_alarm_led(bool active) override {
        digitalWrite(PIN_ALARM_LED, active ? HIGH : LOW);
    }
};

class Esp32ClockPort final : public esphome::irrigation_node::IClockPort {
public:
    uint32_t now_ms() const override {
        return static_cast<uint32_t>(millis());
    }
};

Esp32I2cTransport g_i2c_transport;
ext_sensor::EnvSensorDriver g_env_driver(g_i2c_transport, ext_sensor::DEFAULT_I2C_ADDR);
esphome::irrigation_node::EnvSensorAdapter g_sensor_adapter(
    g_env_driver,
    []() -> uint16_t { return static_cast<uint16_t>(analogRead(PIN_SOIL_ADC)); },
    []() -> bool { return digitalRead(PIN_TANK_FLOAT) == LOW; }
);
Esp32ActuatorPort g_actuators;
Esp32ClockPort g_clock;
esphome::irrigation_node::IrrigationTelemetryNode g_node(
    g_sensor_adapter,
    g_actuators,
    g_clock,
    esphome::irrigation_node::DEFAULT_UPDATE_INTERVAL_MS
);

uint32_t g_last_poll_ms = 0UL;

} // namespace

void setup() {
    pinMode(PIN_TANK_FLOAT, INPUT_PULLUP);
    pinMode(PIN_VALVE_OUT, OUTPUT);
    pinMode(PIN_ALARM_LED, OUTPUT);
    digitalWrite(PIN_VALVE_OUT, LOW);
    digitalWrite(PIN_ALARM_LED, LOW);

    Serial.begin(115200);
    Wire.begin(PIN_I2C_SDA, PIN_I2C_SCL);

    g_node.setup();

    g_node.soil_moisture_sensor().add_on_state_callback([](float pct) {
        Serial.printf("{\"entity\":\"soil_moisture\",\"value\":%.1f}\n",
                      static_cast<double>(pct));
    });
    g_node.air_temp_sensor().add_on_state_callback([](float temp_c) {
        Serial.printf("{\"entity\":\"air_temperature\",\"value\":%.2f}\n",
                      static_cast<double>(temp_c));
    });
    g_node.valve_switch().add_on_state_callback([](bool open) {
        Serial.printf("{\"entity\":\"valve_switch\",\"state\":%s}\n",
                      open ? "true" : "false");
    });
    g_node.add_on_alarm_callback([](esphome::irrigation_node::AlarmCode code, bool active) {
        Serial.printf("{\"alarm\":%u,\"active\":%s}\n",
                      static_cast<unsigned>(code), active ? "true" : "false");
    });

    g_last_poll_ms = g_clock.now_ms();
}

void loop() {
    g_node.loop();
    const uint32_t now = g_clock.now_ms();
    if ((now - g_last_poll_ms) >= g_node.get_update_interval()) {
        g_last_poll_ms = now;
        g_node.update();
    }
}
