/**
 * @file cpp-019-arduino-elevator-interlock.cpp
 * @brief Arduino Uno variant of the CPP-019 industrial freight elevator.
 *
 * Mirrors the CallQueue FIFO, IElevatorController polymorphic dispatch,
 * IndustrialElevator final class, strict door/lock/brake interlocking,
 * obstruction reopening, forced-door alarm, and power-loss safe braking.
 * Safety and door sensors map to physical pins (INPUT_PULLUP, LOW = active);
 * cabin/landing call panel commands and shaft floor encoder arrive via Serial
 * (9600 bps, 8N1).
 */

#include <Arduino.h>
#include <stdint.h>

// -----------------------------------------------------------------------------
// Configuration Constants & Arduino Uno Pin Map
// -----------------------------------------------------------------------------
namespace cfg {

constexpr int8_t   MIN_FLOOR            = 0;
constexpr int8_t   MAX_FLOOR            = 5;
constexpr int8_t   MAIN_ENTRANCE_FLOOR  = 5;
constexpr uint8_t  QUEUE_CAPACITY       = 8U;
constexpr uint32_t DOOR_OPEN_HOLD_MS    = 1000UL;

// Physical safety & door sensor pins (INPUT_PULLUP, LOW = active)
constexpr uint8_t  PIN_EMERGENCY        = 2U;  // D2 (PD2), NC (LOW = OK)
constexpr uint8_t  PIN_MAINS_POWER      = 3U;  // D3 (PD3), NC (LOW = OK)
constexpr uint8_t  PIN_RESET_PB         = 4U;  // D4 (PD4), NA (LOW = pressed)
constexpr uint8_t  PIN_DOOR_CLOSED      = 5U;  // D5 (PD5), LOW = closed
constexpr uint8_t  PIN_DOOR_LOCKED      = 6U;  // D6 (PD6), LOW = locked
constexpr uint8_t  PIN_DOOR_OPEN        = 7U;  // D7 (PD7), LOW = open
constexpr uint8_t  PIN_DOOR_OBSTRUCT    = A0;  // PC0, LOW = obstructed
constexpr uint8_t  PIN_FLOOR_ALIGNED    = A4;  // PC4, LOW = aligned at floor

// Physical output pins (active HIGH)
constexpr uint8_t  PIN_MOTOR_UP         = 8U;  // D8 (PB0)
constexpr uint8_t  PIN_MOTOR_DOWN       = 9U;  // D9 (PB1)
constexpr uint8_t  PIN_SAFETY_BRAKE     = 10U; // D10 (PB2)
constexpr uint8_t  PIN_DOOR_OPEN_CMD    = 11U; // D11 (PB3)
constexpr uint8_t  PIN_DOOR_CLOSE_CMD   = 12U; // D12 (PB4)
constexpr uint8_t  PIN_DOOR_LOCK_CMD    = 13U; // D13 (PB5)
constexpr uint8_t  PIN_FORCED_DOOR_ALARM = A1; // PC1
constexpr uint8_t  PIN_POWER_FAIL_LIGHT = A2;  // PC2
constexpr uint8_t  PIN_FAULT_LIGHT      = A3;  // PC3

} // namespace cfg

namespace app {

enum class ElevatorState : uint8_t {
    Idle = 0U,
    DoorOpening,
    DoorOpen,
    DoorClosing,
    MovingUp,
    MovingDown,
    PowerLoss,
    Fault
};

enum class CallRejectReason : uint8_t {
    Accepted = 0U,
    InvalidFloor,
    RestrictedFloor0,
    DuplicateOrCurrent,
    QueueFull
};

struct ElevatorInputs {
    int8_t call_floor_req;
    bool   call_req_trigger;
    bool   call_from_cabin;
    bool   cabin_key_1;
    bool   cabin_key_2;
    bool   emergency_ok;
    bool   reset_pb;

    int8_t current_floor;
    bool   floor_aligned;
    bool   door_closed;
    bool   door_locked;
    bool   door_open;
    bool   door_obstruction;
    bool   mains_power_ok;
};

struct ElevatorOutputs {
    bool motor_up;
    bool motor_down;
    bool safety_brake;
    bool door_open_cmd;
    bool door_close_cmd;
    bool door_lock_cmd;
    bool forced_door_alarm;
    bool power_fail_light;
    bool fault_light;
};

} // namespace app

// -----------------------------------------------------------------------------
// Arduino Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

static int8_t  g_panel_floor = cfg::MAIN_ENTRANCE_FLOOR;
static bool    g_panel_key_1 = false;
static bool    g_panel_key_2 = false;
static bool    g_panel_from_cabin = false;
static bool    g_wait_call_floor = false;
static uint8_t g_pending_call_cmd = 0U;

void gpio_write(uint8_t pin, bool level) { digitalWrite(pin, level ? HIGH : LOW); }
void gpio_set_output(uint8_t pin) { pinMode(pin, OUTPUT); }
uint32_t uptime_ms() { return millis(); }

static void init_panel() {
    g_panel_floor = cfg::MAIN_ENTRANCE_FLOOR;
    g_panel_key_1 = false;
    g_panel_key_2 = false;
    g_panel_from_cabin = false;
    g_wait_call_floor = false;
    g_pending_call_cmd = 0U;
}

app::ElevatorInputs read_inputs() {
    int8_t req_floor = -1;
    bool req_trigger = false;

    while (Serial.available() > 0 && !req_trigger) {
        const int raw = Serial.read();
        if (raw < 0) {
            break;
        }
        const uint8_t b = static_cast<uint8_t>(raw);
        if (g_wait_call_floor) {
            g_wait_call_floor = false;
            g_panel_from_cabin = (g_pending_call_cmd & 0x04U) != 0U;
            g_panel_key_2 = (g_pending_call_cmd & 0x02U) != 0U;
            g_panel_key_1 = (g_pending_call_cmd & 0x01U) != 0U;
            req_floor = static_cast<int8_t>(b);
            req_trigger = true;
            break;
        }
        if ((b & 0xF8U) == 0xC0U) {
            g_wait_call_floor = true;
            g_pending_call_cmd = b;
        } else if ((b & 0xFCU) == 0xA0U) {
            g_panel_key_1 = (b & 0x01U) != 0U;
            g_panel_key_2 = (b & 0x02U) != 0U;
        } else if ((b & 0xF0U) == 0xF0U) {
            g_panel_floor = static_cast<int8_t>(b & 0x0FU);
        }
    }

    app::ElevatorInputs in = {};
    in.call_floor_req   = req_floor;
    in.call_req_trigger = req_trigger;
    in.call_from_cabin  = g_panel_from_cabin;
    in.cabin_key_1      = g_panel_key_1;
    in.cabin_key_2      = g_panel_key_2;
    in.emergency_ok     = (digitalRead(cfg::PIN_EMERGENCY) == LOW);
    in.reset_pb         = (digitalRead(cfg::PIN_RESET_PB) == LOW);
    in.current_floor    = g_panel_floor;
    in.floor_aligned    = (digitalRead(cfg::PIN_FLOOR_ALIGNED) == LOW);
    in.door_closed      = (digitalRead(cfg::PIN_DOOR_CLOSED) == LOW);
    in.door_locked      = (digitalRead(cfg::PIN_DOOR_LOCKED) == LOW);
    in.door_open        = (digitalRead(cfg::PIN_DOOR_OPEN) == LOW);
    in.door_obstruction = (digitalRead(cfg::PIN_DOOR_OBSTRUCT) == LOW);
    in.mains_power_ok   = (digitalRead(cfg::PIN_MAINS_POWER) == LOW);
    return in;
}

} // namespace hal

// -----------------------------------------------------------------------------
// Call Queue, Abstract Interface & Industrial Elevator Controller
// -----------------------------------------------------------------------------
namespace app {

class CallQueue final {
public:
    CallQueue() : floors_{}, head_(0U), count_(0U) {}

    bool empty() const { return count_ == 0U; }
    bool full() const { return count_ >= cfg::QUEUE_CAPACITY; }
    uint8_t size() const { return count_; }

    void clear() {
        head_ = 0U;
        count_ = 0U;
    }

    bool contains(int8_t floor) const {
        for (uint8_t i = 0U; i < count_; ++i) {
            const uint8_t idx = static_cast<uint8_t>((head_ + i) % cfg::QUEUE_CAPACITY);
            if (floors_[idx] == floor) {
                return true;
            }
        }
        return false;
    }

    bool push(int8_t floor) {
        if (full()) {
            return false;
        }
        const uint8_t tail = static_cast<uint8_t>((head_ + count_) % cfg::QUEUE_CAPACITY);
        floors_[tail] = floor;
        ++count_;
        return true;
    }

    bool pop(int8_t& out_floor) {
        if (empty()) {
            return false;
        }
        out_floor = floors_[head_];
        head_ = static_cast<uint8_t>((head_ + 1U) % cfg::QUEUE_CAPACITY);
        --count_;
        return true;
    }

private:
    int8_t  floors_[cfg::QUEUE_CAPACITY];
    uint8_t head_;
    uint8_t count_;
};

class IElevatorController {
public:
    virtual CallRejectReason enqueue_call(int8_t floor, bool from_cabin, bool key1, bool key2) = 0;
    virtual void             step(const ElevatorInputs& in, uint32_t now_ms) = 0;
    virtual ElevatorOutputs  compute_outputs() const = 0;
    virtual void             apply_outputs(const ElevatorOutputs& out) const = 0;

    virtual ElevatorState    state() const = 0;
    virtual int8_t           current_floor() const = 0;
    virtual int8_t           target_floor() const = 0;
    virtual uint8_t          queue_size() const = 0;

protected:
    ~IElevatorController() = default;
};

class IndustrialElevator final : public IElevatorController {
public:
    explicit IndustrialElevator(int8_t initial_floor = cfg::MAIN_ENTRANCE_FLOOR)
        : queue_(),
          state_(ElevatorState::Idle),
          current_floor_(initial_floor),
          target_floor_(-1),
          door_open_since_ms_(0UL),
          forced_door_alarm_(false),
          power_fail_latched_(false),
          invalid_req_latched_(false),
          call_trigger_prev_(false),
          reset_prev_(false),
          traction_interlock_ok_(false),
          door_closed_last_(true),
          invalid_requests_(0UL),
          restricted_rejects_(0UL) {}

    CallRejectReason enqueue_call(int8_t floor,
                                  bool from_cabin,
                                  bool key1,
                                  bool key2) override {
        if (floor < cfg::MIN_FLOOR || floor > cfg::MAX_FLOOR) {
            ++invalid_requests_;
            invalid_req_latched_ = true;
            return CallRejectReason::InvalidFloor;
        }

        if (floor == 0 && !(from_cabin && key1 && key2)) {
            ++restricted_rejects_;
            invalid_req_latched_ = true;
            return CallRejectReason::RestrictedFloor0;
        }

        const bool cabin_stopped =
            (state_ == ElevatorState::Idle ||
             state_ == ElevatorState::DoorOpening ||
             state_ == ElevatorState::DoorOpen ||
             state_ == ElevatorState::DoorClosing);

        if (floor == target_floor_ ||
            queue_.contains(floor) ||
            (cabin_stopped && floor == current_floor_)) {
            return CallRejectReason::DuplicateOrCurrent;
        }

        if (!queue_.push(floor)) {
            return CallRejectReason::QueueFull;
        }
        return CallRejectReason::Accepted;
    }

    void step(const ElevatorInputs& in, uint32_t now_ms) override {
        const bool call_edge = in.call_req_trigger && !call_trigger_prev_;
        const bool reset_edge = in.reset_pb && !reset_prev_;
        call_trigger_prev_ = in.call_req_trigger;
        reset_prev_ = in.reset_pb;

        if (in.current_floor >= cfg::MIN_FLOOR && in.current_floor <= cfg::MAX_FLOOR) {
            current_floor_ = in.current_floor;
        }
        door_closed_last_ = in.door_closed;

        const bool door_secured = in.door_closed && in.door_locked && !in.door_obstruction;
        traction_interlock_ok_ =
            in.mains_power_ok && in.emergency_ok && door_secured;

        if (!in.mains_power_ok) {
            state_ = ElevatorState::PowerLoss;
            target_floor_ = -1;
            queue_.clear();
            power_fail_latched_ = true;
            return;
        }

        if (state_ == ElevatorState::PowerLoss) {
            if (reset_edge && in.emergency_ok && door_secured) {
                power_fail_latched_ = false;
                forced_door_alarm_ = false;
                invalid_req_latched_ = false;
                state_ = ElevatorState::Idle;
            }
            return;
        }

        if (!in.emergency_ok) {
            state_ = ElevatorState::Fault;
            target_floor_ = -1;
            queue_.clear();
            return;
        }

        const bool door_cycle_active =
            (state_ == ElevatorState::DoorOpening ||
             state_ == ElevatorState::DoorOpen ||
             state_ == ElevatorState::DoorClosing);
        if ((!door_cycle_active || !in.floor_aligned) &&
            (!in.door_closed || !in.door_locked) &&
            state_ != ElevatorState::Fault) {
            forced_door_alarm_ = true;
            state_ = ElevatorState::Fault;
            target_floor_ = -1;
            queue_.clear();
            return;
        }

        if (state_ == ElevatorState::Fault) {
            if (reset_edge && in.emergency_ok && door_secured) {
                forced_door_alarm_ = false;
                invalid_req_latched_ = false;
                state_ = ElevatorState::Idle;
            }
            return;
        }

        if (reset_edge) {
            invalid_req_latched_ = false;
        }

        if (call_edge) {
            enqueue_call(in.call_floor_req, in.call_from_cabin, in.cabin_key_1, in.cabin_key_2);
        }

        switch (state_) {
            case ElevatorState::Idle: {
                if (target_floor_ < 0 && !queue_.empty()) {
                    queue_.pop(target_floor_);
                }
                if (target_floor_ >= 0) {
                    if (target_floor_ == 0 && !(in.cabin_key_1 && in.cabin_key_2)) {
                        target_floor_ = -1;
                        ++restricted_rejects_;
                        invalid_req_latched_ = true;
                    } else if (target_floor_ == current_floor_ && in.floor_aligned) {
                        target_floor_ = -1;
                        state_ = ElevatorState::DoorOpening;
                    } else if (traction_interlock_ok_ && in.floor_aligned) {
                        state_ = (target_floor_ > current_floor_)
                            ? ElevatorState::MovingUp
                            : ElevatorState::MovingDown;
                    }
                }
                break;
            }

            case ElevatorState::MovingUp:
            case ElevatorState::MovingDown:
                if (in.floor_aligned && current_floor_ == target_floor_) {
                    target_floor_ = -1;
                    state_ = ElevatorState::DoorOpening;
                }
                break;

            case ElevatorState::DoorOpening:
                if (in.door_open) {
                    state_ = ElevatorState::DoorOpen;
                    door_open_since_ms_ = now_ms;
                }
                break;

            case ElevatorState::DoorOpen:
                if (in.door_obstruction) {
                    door_open_since_ms_ = now_ms;
                } else if ((now_ms - door_open_since_ms_) >= cfg::DOOR_OPEN_HOLD_MS) {
                    state_ = ElevatorState::DoorClosing;
                }
                break;

            case ElevatorState::DoorClosing:
                if (in.door_obstruction) {
                    state_ = ElevatorState::DoorOpening;
                } else if (in.door_closed && in.door_locked) {
                    state_ = ElevatorState::Idle;
                }
                break;

            case ElevatorState::PowerLoss:
            case ElevatorState::Fault:
            default:
                break;
        }
    }

    ElevatorOutputs compute_outputs() const override final {
        ElevatorOutputs out = {};
        const bool moving_state =
            (state_ == ElevatorState::MovingUp || state_ == ElevatorState::MovingDown);
        const bool allow_traction = moving_state && traction_interlock_ok_;

        out.safety_brake = !allow_traction;
        out.motor_up = !out.safety_brake && (state_ == ElevatorState::MovingUp);
        out.motor_down = !out.safety_brake && (state_ == ElevatorState::MovingDown);

        if (state_ == ElevatorState::DoorOpening) {
            out.door_open_cmd = true;
        } else if (state_ == ElevatorState::DoorClosing) {
            out.door_close_cmd = true;
            out.door_lock_cmd = door_closed_last_;
        } else if (state_ != ElevatorState::DoorOpen) {
            out.door_lock_cmd = true;
        }

        out.forced_door_alarm = forced_door_alarm_;
        out.power_fail_light = power_fail_latched_;
        out.fault_light =
            (state_ == ElevatorState::Fault) ||
            forced_door_alarm_ ||
            invalid_req_latched_;
        return out;
    }

    void apply_outputs(const ElevatorOutputs& out) const override final {
        if (!out.motor_up) {
            hal::gpio_write(cfg::PIN_MOTOR_UP, false);
        }
        if (!out.motor_down) {
            hal::gpio_write(cfg::PIN_MOTOR_DOWN, false);
        }
        if (out.safety_brake) {
            hal::gpio_write(cfg::PIN_SAFETY_BRAKE, true);
        } else {
            hal::gpio_write(cfg::PIN_SAFETY_BRAKE, false);
        }

        if (!out.safety_brake && out.motor_up && !out.motor_down) {
            hal::gpio_write(cfg::PIN_MOTOR_UP, true);
        }
        if (!out.safety_brake && out.motor_down && !out.motor_up) {
            hal::gpio_write(cfg::PIN_MOTOR_DOWN, true);
        }

        if (!out.door_open_cmd) {
            hal::gpio_write(cfg::PIN_DOOR_OPEN_CMD, false);
        }
        if (!out.door_close_cmd) {
            hal::gpio_write(cfg::PIN_DOOR_CLOSE_CMD, false);
        }
        if (out.door_open_cmd && !out.door_close_cmd) {
            hal::gpio_write(cfg::PIN_DOOR_OPEN_CMD, true);
        }
        if (out.door_close_cmd && !out.door_open_cmd) {
            hal::gpio_write(cfg::PIN_DOOR_CLOSE_CMD, true);
        }

        hal::gpio_write(cfg::PIN_DOOR_LOCK_CMD, out.door_lock_cmd);
        hal::gpio_write(cfg::PIN_FORCED_DOOR_ALARM, out.forced_door_alarm);
        hal::gpio_write(cfg::PIN_POWER_FAIL_LIGHT, out.power_fail_light);
        hal::gpio_write(cfg::PIN_FAULT_LIGHT, out.fault_light);
    }

    ElevatorState state() const override { return state_; }
    int8_t current_floor() const override { return current_floor_; }
    int8_t target_floor() const override { return target_floor_; }
    uint8_t queue_size() const override { return queue_.size(); }

private:
    CallQueue     queue_;
    ElevatorState state_;
    int8_t        current_floor_;
    int8_t        target_floor_;
    uint32_t      door_open_since_ms_;
    bool          forced_door_alarm_;
    bool          power_fail_latched_;
    bool          invalid_req_latched_;
    bool          call_trigger_prev_;
    bool          reset_prev_;
    bool          traction_interlock_ok_;
    bool          door_closed_last_;
    uint32_t      invalid_requests_;
    uint32_t      restricted_rejects_;
};

static IndustrialElevator g_elevator(cfg::MAIN_ENTRANCE_FLOOR);
static IElevatorController* g_controller = &g_elevator;

static void elevator_init() {
    constexpr uint8_t input_pins[] = {
        cfg::PIN_EMERGENCY, cfg::PIN_MAINS_POWER, cfg::PIN_RESET_PB,
        cfg::PIN_DOOR_CLOSED, cfg::PIN_DOOR_LOCKED, cfg::PIN_DOOR_OPEN,
        cfg::PIN_DOOR_OBSTRUCT, cfg::PIN_FLOOR_ALIGNED,
    };
    constexpr uint8_t output_pins[] = {
        cfg::PIN_MOTOR_UP, cfg::PIN_MOTOR_DOWN, cfg::PIN_SAFETY_BRAKE,
        cfg::PIN_DOOR_OPEN_CMD, cfg::PIN_DOOR_CLOSE_CMD, cfg::PIN_DOOR_LOCK_CMD,
        cfg::PIN_FORCED_DOOR_ALARM, cfg::PIN_POWER_FAIL_LIGHT, cfg::PIN_FAULT_LIGHT,
    };

    for (const uint8_t pin : output_pins) {
        hal::gpio_write(pin, false);
        hal::gpio_set_output(pin);
    }
    for (const uint8_t pin : input_pins) {
        pinMode(pin, INPUT_PULLUP);
    }

    hal::init_panel();
    g_elevator = IndustrialElevator(cfg::MAIN_ENTRANCE_FLOOR);
    g_controller = &g_elevator;
    g_controller->apply_outputs(g_controller->compute_outputs());
}

static void elevator_step() {
    const app::ElevatorInputs in = hal::read_inputs();
    g_controller->step(in, hal::uptime_ms());
    g_controller->apply_outputs(g_controller->compute_outputs());
}

} // namespace app

void setup() {
    Serial.begin(9600UL);
    app::elevator_init();
}

void loop() {
    app::elevator_step();
}
