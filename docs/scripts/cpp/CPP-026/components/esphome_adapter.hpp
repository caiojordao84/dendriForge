#pragma once

/**
 * @file esphome_adapter.hpp
 * @brief Lightweight ESPHome C++ API compatibility layer (CPP-026).
 *
 * When compiled inside an ESPHome build (-DUSE_ESPHOME), includes the native
 * ESPHome component headers. Otherwise provides the exact entity, callback,
 * and PollingComponent contracts for deterministic host & Arduino builds.
 */

#ifdef USE_ESPHOME

#include "esphome/core/component.h"
#include "esphome/core/helpers.h"
#include "esphome/components/sensor/sensor.h"
#include "esphome/components/binary_sensor/binary_sensor.h"
#include "esphome/components/switch/switch.h"

#else

#include <stdint.h>
#include <functional>
#include <utility>
#include <vector>

namespace esphome {

template <typename T>
class CallbackManager;

template <typename... Args>
class CallbackManager<void(Args...)> {
public:
    void add(std::function<void(Args...)>&& cb) {
        callbacks_.push_back(std::move(cb));
    }

    void call(Args... args) {
        for (const auto& cb : callbacks_) {
            if (cb) {
                cb(args...);
            }
        }
    }

private:
    std::vector<std::function<void(Args...)>> callbacks_;
};

class Component {
public:
    virtual ~Component() = default;
    virtual void setup() {}
    virtual void loop() {}
};

class PollingComponent : public Component {
public:
    explicit PollingComponent(uint32_t update_interval_ms = 1000UL)
        : update_interval_ms_(update_interval_ms) {}

    virtual void update() = 0;

    uint32_t get_update_interval() const { return update_interval_ms_; }
    void set_update_interval(uint32_t ms) { update_interval_ms_ = ms; }

private:
    uint32_t update_interval_ms_;
};

namespace sensor {

class Sensor {
public:
    void publish_state(float state) {
        state_ = state;
        has_state_ = true;
        callbacks_.call(state_);
    }

    bool has_state() const { return has_state_; }
    float get_state() const { return state_; }

    void add_on_state_callback(std::function<void(float)>&& cb) {
        callbacks_.add(std::move(cb));
    }

private:
    float state_ = 0.0f;
    bool has_state_ = false;
    CallbackManager<void(float)> callbacks_;
};

} // namespace sensor

namespace binary_sensor {

class BinarySensor {
public:
    void publish_state(bool state) {
        if (has_state_ && state_ == state) {
            return;
        }
        state_ = state;
        has_state_ = true;
        callbacks_.call(state_);
    }

    bool has_state() const { return has_state_; }

    void add_on_state_callback(std::function<void(bool)>&& cb) {
        callbacks_.add(std::move(cb));
    }

    bool get_state() const { return state_; }

private:
    bool state_ = false;
    bool has_state_ = false;
    CallbackManager<void(bool)> callbacks_;
};

} // namespace binary_sensor

namespace switch_ {

class Switch {
public:
    virtual ~Switch() = default;

    void turn_on() { write_state(true); }
    void turn_off() { write_state(false); }

    void publish_state(bool state) {
        if (has_state_ && state_ == state) {
            return;
        }
        state_ = state;
        has_state_ = true;
        callbacks_.call(state_);
    }

    bool has_state() const { return has_state_; }
    bool get_state() const { return state_; }

    void add_on_state_callback(std::function<void(bool)>&& cb) {
        callbacks_.add(std::move(cb));
    }

protected:
    virtual void write_state(bool state) = 0;

private:
    bool state_ = false;
    bool has_state_ = false;
    CallbackManager<void(bool)> callbacks_;
};

} // namespace switch_

} // namespace esphome

#endif
