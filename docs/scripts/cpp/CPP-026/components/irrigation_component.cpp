/**
 * @file irrigation_component.cpp
 * @brief Implementation of the ESPHome irrigation and telemetry component (CPP-026).
 */

#include "irrigation_component.hpp"

namespace esphome {
namespace irrigation_node {

namespace {

float clamp_pct(float value) {
    if (value < 0.0f) {
        return 0.0f;
    }
    if (value > 100.0f) {
        return 100.0f;
    }
    return value;
}

float convert_soil_adc_to_pct(uint16_t raw) {
    const float span = static_cast<float>(SOIL_ADC_DRY - SOIL_ADC_WET);
    const float pct = (static_cast<float>(SOIL_ADC_DRY) - static_cast<float>(raw)) * 100.0f / span;
    return clamp_pct(pct);
}

} // namespace

SensorSnapshot EnvSensorAdapter::sample() {
    SensorSnapshot snap;

    ext_sensor::RawSample env;
    if (driver_.read(env)) {
        snap.temp_c = env.temperature_c;
        snap.humidity_pct = env.humidity_pct;
        snap.env_ok = env.valid;
    }

    const uint16_t raw_soil = soil_reader_ ? soil_reader_() : 0U;
    if (raw_soil >= SOIL_ADC_MIN_VALID && raw_soil <= SOIL_ADC_MAX_VALID) {
        snap.soil_pct = convert_soil_adc_to_pct(raw_soil);
        snap.soil_ok = true;
    } else {
        snap.soil_ok = false;
    }

    snap.tank_ok = tank_reader_ ? tank_reader_() : false;
    return snap;
}

void ValveSwitch::write_state(bool state) {
    if (owner_ != nullptr) {
        owner_->handle_valve_command(state);
    }
}

IrrigationTelemetryNode::IrrigationTelemetryNode(ISensorPort& sensors,
                                                 IActuatorPort& actuators,
                                                 IClockPort& clock,
                                                 uint32_t update_interval_ms)
    : esphome::PollingComponent(update_interval_ms),
      sensors_(sensors),
      actuators_(actuators),
      clock_(clock),
      valve_switch_(this) {}

bool IrrigationTelemetryNode::any_alarm_active() const {
    return sensor_fault_active_ || tank_low_active_ ||
           frost_lockout_active_ || max_runtime_latched_;
}

void IrrigationTelemetryNode::set_alarm(AlarmCode code, bool next_state,
                                        bool& current_flag,
                                        esphome::binary_sensor::BinarySensor& entity) {
    const bool changed = (!entity.has_state()) || (current_flag != next_state);
    current_flag = next_state;
    entity.publish_state(next_state);
    if (changed) {
        alarm_callbacks_.call(code, next_state);
    }
}

void IrrigationTelemetryNode::apply_valve_state(bool open) {
    if (open && !valve_open_) {
        valve_on_since_ms_ = clock_.now_ms();
    }
    valve_open_ = open;
    actuators_.set_valve(valve_open_);
    valve_switch_.publish_state(valve_open_);
}

void IrrigationTelemetryNode::clear_alarms() {
    max_runtime_latched_ = false;
    consecutive_sensor_errors_ = 0U;
    set_alarm(AlarmCode::MaxRuntime, false, max_runtime_latched_, max_runtime_alarm_);
    actuators_.set_alarm_led(any_alarm_active());
}

void IrrigationTelemetryNode::handle_valve_command(bool requested) {
    if (requested && any_alarm_active()) {
        apply_valve_state(false);
        return;
    }
    apply_valve_state(requested);
}

void IrrigationTelemetryNode::setup() {
    auto_mode_ = true;
    valve_open_ = false;
    valve_on_since_ms_ = clock_.now_ms();
    consecutive_sensor_errors_ = 0U;

    sensor_fault_active_ = false;
    tank_low_active_ = false;
    frost_lockout_active_ = false;
    max_runtime_latched_ = false;

    actuators_.set_valve(false);
    actuators_.set_alarm_led(false);
    valve_switch_.publish_state(false);

    sensor_fault_alarm_.publish_state(false);
    tank_low_alarm_.publish_state(false);
    frost_lockout_alarm_.publish_state(false);
    max_runtime_alarm_.publish_state(false);
}

void IrrigationTelemetryNode::update() {
    const SensorSnapshot snap = sensors_.sample();
    const uint32_t now = clock_.now_ms();

    // 1. Debounced sensor fault on external I2C driver or capacitive soil ADC.
    bool next_sensor_fault = sensor_fault_active_;
    if (!snap.env_ok || !snap.soil_ok) {
        if (consecutive_sensor_errors_ < SENSOR_FAULT_DEBOUNCE) {
            ++consecutive_sensor_errors_;
        }
        if (consecutive_sensor_errors_ >= SENSOR_FAULT_DEBOUNCE) {
            next_sensor_fault = true;
        }
    } else {
        consecutive_sensor_errors_ = 0U;
        next_sensor_fault = false;
    }
    set_alarm(AlarmCode::SensorFault, next_sensor_fault, sensor_fault_active_, sensor_fault_alarm_);

    // 2. Telemetry publishing & frost lockout hysteresis on valid env readings.
    bool next_frost = frost_lockout_active_;
    if (snap.env_ok) {
        air_temp_sensor_.publish_state(snap.temp_c);
        air_humidity_sensor_.publish_state(snap.humidity_pct);
        if (snap.temp_c <= FROST_LOCKOUT_ON_C) {
            next_frost = true;
        } else if (snap.temp_c >= FROST_LOCKOUT_OFF_C) {
            next_frost = false;
        }
    }
    set_alarm(AlarmCode::FrostLockout, next_frost, frost_lockout_active_, frost_lockout_alarm_);

    if (snap.soil_ok) {
        soil_moisture_sensor_.publish_state(snap.soil_pct);
    }

    // 3. Tank low alarm.
    set_alarm(AlarmCode::TankLow, !snap.tank_ok, tank_low_active_, tank_low_alarm_);

    // 4. Maximum continuous runtime watchdog (unsigned rollover-safe).
    bool next_max_runtime = max_runtime_latched_;
    if (valve_open_) {
        const bool soil_reached_wet = snap.soil_ok && (snap.soil_pct >= SOIL_WET_THRESHOLD_PCT);
        const uint32_t elapsed_ms = now - valve_on_since_ms_;
        if (!soil_reached_wet && elapsed_ms >= MAX_CONTINUOUS_RUN_MS) {
            next_max_runtime = true;
        }
    }
    set_alarm(AlarmCode::MaxRuntime, next_max_runtime, max_runtime_latched_, max_runtime_alarm_);

    // 5. Safety interlock or hysteresis irrigation control.
    if (any_alarm_active()) {
        apply_valve_state(false);
    } else if (auto_mode_ && snap.soil_ok) {
        if (!valve_open_ && snap.soil_pct < SOIL_DRY_THRESHOLD_PCT) {
            apply_valve_state(true);
        } else if (valve_open_ && snap.soil_pct >= SOIL_WET_THRESHOLD_PCT) {
            apply_valve_state(false);
        }
    }

    actuators_.set_alarm_led(any_alarm_active());
}

} // namespace irrigation_node
} // namespace esphome
