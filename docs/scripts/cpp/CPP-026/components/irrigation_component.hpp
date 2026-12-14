#pragma once

/**
 * @file irrigation_component.hpp
 * @brief ESPHome-compatible irrigation and telemetry node component (CPP-026).
 */

#include <stdint.h>
#include <functional>

#include "env_sensor_lib.hpp"
#include "esphome_adapter.hpp"

namespace esphome {
namespace irrigation_node {

constexpr uint32_t DEFAULT_UPDATE_INTERVAL_MS = 1000UL;
constexpr float SOIL_DRY_THRESHOLD_PCT = 30.0f;
constexpr float SOIL_WET_THRESHOLD_PCT = 55.0f;
constexpr float FROST_LOCKOUT_ON_C = 4.0f;
constexpr float FROST_LOCKOUT_OFF_C = 6.0f;
constexpr uint32_t MAX_CONTINUOUS_RUN_MS = 30000UL;
constexpr uint8_t SENSOR_FAULT_DEBOUNCE = 2U;

constexpr uint16_t SOIL_ADC_DRY = 3200U;
constexpr uint16_t SOIL_ADC_WET = 1200U;
constexpr uint16_t SOIL_ADC_MIN_VALID = 100U;
constexpr uint16_t SOIL_ADC_MAX_VALID = 4000U;

enum class AlarmCode : uint8_t {
    SensorFault = 0U,
    TankLow = 1U,
    FrostLockout = 2U,
    MaxRuntime = 3U
};

struct SensorSnapshot {
    float soil_pct = 0.0f;
    float temp_c = 0.0f;
    float humidity_pct = 0.0f;
    bool env_ok = false;
    bool soil_ok = false;
    bool tank_ok = false;
};

class ISensorPort {
public:
    virtual ~ISensorPort() = default;
    virtual SensorSnapshot sample() = 0;
};

class IActuatorPort {
public:
    virtual ~IActuatorPort() = default;
    virtual void set_valve(bool open) = 0;
    virtual void set_alarm_led(bool active) = 0;
};

class IClockPort {
public:
    virtual ~IClockPort() = default;
    virtual uint32_t now_ms() const = 0;
};

/**
 * @brief Adapts external I2C driver, capacitive soil ADC, and tank float switch
 *        into an atomic SensorSnapshot.
 */
class EnvSensorAdapter final : public ISensorPort {
public:
    using SoilAdcReader = std::function<uint16_t()>;
    using TankFloatReader = std::function<bool()>;

    EnvSensorAdapter(ext_sensor::EnvSensorDriver& driver,
                     SoilAdcReader soil_reader,
                     TankFloatReader tank_reader)
        : driver_(driver),
          soil_reader_(soil_reader),
          tank_reader_(tank_reader) {}

    SensorSnapshot sample() override;

private:
    ext_sensor::EnvSensorDriver& driver_;
    SoilAdcReader soil_reader_;
    TankFloatReader tank_reader_;
};

class IrrigationTelemetryNode;

class ValveSwitch final : public esphome::switch_::Switch {
public:
    explicit ValveSwitch(IrrigationTelemetryNode* owner = nullptr) : owner_(owner) {}

    void bind_owner(IrrigationTelemetryNode* owner) { owner_ = owner; }

protected:
    void write_state(bool state) override;

private:
    IrrigationTelemetryNode* owner_;
};

/**
 * @brief ESPHome PollingComponent managing irrigation hysteresis, safety
 *        interlocks, external sensor diagnostics, and entity callbacks.
 */
class IrrigationTelemetryNode final : public esphome::PollingComponent {
public:
    IrrigationTelemetryNode(ISensorPort& sensors,
                            IActuatorPort& actuators,
                            IClockPort& clock,
                            uint32_t update_interval_ms = DEFAULT_UPDATE_INTERVAL_MS);

    void setup() override;
    void update() override;

    void set_auto_mode(bool enabled) { auto_mode_ = enabled; }
    bool is_auto_mode() const { return auto_mode_; }
    bool is_valve_open() const { return valve_open_; }
    bool any_alarm_active() const;

    void clear_alarms();
    void handle_valve_command(bool requested);

    void add_on_alarm_callback(std::function<void(AlarmCode, bool)>&& cb) {
        alarm_callbacks_.add(std::move(cb));
    }

    esphome::sensor::Sensor& soil_moisture_sensor() { return soil_moisture_sensor_; }
    esphome::sensor::Sensor& air_temp_sensor() { return air_temp_sensor_; }
    esphome::sensor::Sensor& air_humidity_sensor() { return air_humidity_sensor_; }

    esphome::binary_sensor::BinarySensor& sensor_fault_alarm() { return sensor_fault_alarm_; }
    esphome::binary_sensor::BinarySensor& tank_low_alarm() { return tank_low_alarm_; }
    esphome::binary_sensor::BinarySensor& frost_lockout_alarm() { return frost_lockout_alarm_; }
    esphome::binary_sensor::BinarySensor& max_runtime_alarm() { return max_runtime_alarm_; }

    ValveSwitch& valve_switch() { return valve_switch_; }

private:
    void apply_valve_state(bool open);
    void set_alarm(AlarmCode code, bool next_state,
                   bool& current_flag,
                   esphome::binary_sensor::BinarySensor& entity);

    ISensorPort& sensors_;
    IActuatorPort& actuators_;
    IClockPort& clock_;

    bool auto_mode_ = true;
    bool valve_open_ = false;
    uint32_t valve_on_since_ms_ = 0UL;
    uint8_t consecutive_sensor_errors_ = 0U;

    bool sensor_fault_active_ = false;
    bool tank_low_active_ = false;
    bool frost_lockout_active_ = false;
    bool max_runtime_latched_ = false;

    esphome::sensor::Sensor soil_moisture_sensor_;
    esphome::sensor::Sensor air_temp_sensor_;
    esphome::sensor::Sensor air_humidity_sensor_;

    esphome::binary_sensor::BinarySensor sensor_fault_alarm_;
    esphome::binary_sensor::BinarySensor tank_low_alarm_;
    esphome::binary_sensor::BinarySensor frost_lockout_alarm_;
    esphome::binary_sensor::BinarySensor max_runtime_alarm_;

    ValveSwitch valve_switch_;
    esphome::CallbackManager<void(AlarmCode, bool)> alarm_callbacks_;
};

} // namespace irrigation_node
} // namespace esphome
