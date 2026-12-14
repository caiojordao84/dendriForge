#include "../CPP-019/cpp-019-elevator-interlock.cpp"

#include <cassert>
#include <cstdint>
#include <limits>

namespace {

uint32_t g_clock_ms = 0UL;
app::ElevatorInputs g_in = {};
bool g_out_cfg[9] = {};
bool g_out_high[9] = {};

void reset_hal(uint32_t now_ms = 0UL) {
    g_clock_ms = now_ms;
    g_in = app::ElevatorInputs{
        -1,     // call_floor_req
        false,  // call_req_trigger
        false,  // call_from_cabin
        false,  // cabin_key_1
        false,  // cabin_key_2
        true,   // emergency_ok (NC)
        false,  // reset_pb
        5,      // current_floor (Floor 5)
        true,   // floor_aligned
        true,   // door_closed
        true,   // door_locked
        false,  // door_open
        false,  // door_obstruction
        true    // mains_power_ok
    };
    for (bool& cfg_flag : g_out_cfg) cfg_flag = false;
    for (bool& lvl : g_out_high) lvl = false;
    setup();
    loop();
}

void step_after(uint32_t delta_ms) {
    g_clock_ms += delta_ms;
    loop();
    if (g_out_high[cfg::PIN_MOTOR_UP] || g_out_high[cfg::PIN_MOTOR_DOWN]) {
        assert(!g_out_high[cfg::PIN_SAFETY_BRAKE]);
        assert(g_in.door_closed && g_in.door_locked && !g_in.door_obstruction);
        assert(g_in.mains_power_ok && g_in.emergency_ok);
    }
}

void trigger_call(int8_t floor, bool from_cabin, bool key1, bool key2) {
    g_in.call_floor_req = floor;
    g_in.call_from_cabin = from_cabin;
    g_in.cabin_key_1 = key1;
    g_in.cabin_key_2 = key2;
    g_in.call_req_trigger = true;
    step_after(10UL);
    g_in.call_req_trigger = false;
    g_in.call_floor_req = -1;
}

void pulse_reset() {
    g_in.reset_pb = true;
    step_after(10UL);
    g_in.reset_pb = false;
    step_after(10UL);
}

void complete_door_cycle_with_obstruction() {
    using app::ElevatorState;
    app::IElevatorController* ctrl = app::g_controller;
    assert(ctrl->state() == ElevatorState::DoorOpening);
    assert(g_out_high[cfg::PIN_DOOR_OPEN_CMD] == true);
    assert(g_out_high[cfg::PIN_DOOR_LOCK_CMD] == false);

    // Door unlocks and opens fully.
    g_in.door_locked = false;
    g_in.door_closed = false;
    g_in.door_open = true;
    step_after(100UL);
    assert(ctrl->state() == ElevatorState::DoorOpen);

    // Hold duration of 1000 ms across DoorOpen before closing.
    step_after(cfg::DOOR_OPEN_HOLD_MS - 1UL);
    assert(ctrl->state() == ElevatorState::DoorOpen);
    step_after(1UL);
    assert(ctrl->state() == ElevatorState::DoorClosing);
    assert(g_out_high[cfg::PIN_DOOR_CLOSE_CMD] == true);

    // Obstruction during DoorClosing immediately reopens door and keeps traction blocked.
    g_in.door_open = false;
    g_in.door_obstruction = true;
    step_after(50UL);
    assert(ctrl->state() == ElevatorState::DoorOpening);
    assert(g_out_high[cfg::PIN_DOOR_OPEN_CMD] == true);
    assert(g_out_high[cfg::PIN_MOTOR_UP] == false);
    assert(g_out_high[cfg::PIN_MOTOR_DOWN] == false);
    assert(g_out_high[cfg::PIN_SAFETY_BRAKE] == true);

    // Clear obstruction, reach DoorOpen, hold, close and lock cleanly.
    g_in.door_open = true;
    step_after(50UL);
    assert(ctrl->state() == ElevatorState::DoorOpen);
    // While obstructed in DoorOpen, hold timer resets and does not close.
    step_after(cfg::DOOR_OPEN_HOLD_MS + 100UL);
    assert(ctrl->state() == ElevatorState::DoorOpen);

    g_in.door_obstruction = false;
    step_after(cfg::DOOR_OPEN_HOLD_MS);
    assert(ctrl->state() == ElevatorState::DoorClosing);

    g_in.door_open = false;
    g_in.door_closed = true;
    g_in.door_locked = true;
    step_after(50UL);
}

} // namespace

app::ElevatorInputs hal::read_inputs() {
    return g_in;
}

void hal::gpio_write(uint8_t pin, bool level) {
    assert(pin <= cfg::PIN_FAULT_LIGHT);
    assert(g_out_cfg[pin] || !level);
    g_out_high[pin] = level;

    // Mutual exclusion and brake/interlock invariants on every GPIO write.
    assert(!(g_out_high[cfg::PIN_MOTOR_UP] && g_out_high[cfg::PIN_MOTOR_DOWN]));
    assert(!(g_out_high[cfg::PIN_DOOR_OPEN_CMD] && g_out_high[cfg::PIN_DOOR_CLOSE_CMD]));
    assert(!((g_out_high[cfg::PIN_MOTOR_UP] || g_out_high[cfg::PIN_MOTOR_DOWN]) &&
             g_out_high[cfg::PIN_SAFETY_BRAKE]));
    if ((pin == cfg::PIN_MOTOR_UP || pin == cfg::PIN_MOTOR_DOWN) && level) {
        assert(g_in.door_closed && g_in.door_locked && !g_in.door_obstruction);
        assert(g_in.mains_power_ok && g_in.emergency_ok);
    }
}

void hal::gpio_set_output(uint8_t pin) {
    assert(pin <= cfg::PIN_FAULT_LIGHT);
    assert(!g_out_high[pin]);
    g_out_cfg[pin] = true;
}

uint32_t hal::uptime_ms() {
    return g_clock_ms;
}

static void check_constructor_and_queue_fifo() {
    using app::CallQueue;
    using app::CallRejectReason;
    using app::ElevatorState;
    using app::IElevatorController;

    reset_hal(100UL);
    IElevatorController* ctrl = app::g_controller;
    assert(ctrl->state() == ElevatorState::Idle);
    assert(ctrl->current_floor() == 5);
    assert(ctrl->target_floor() == -1);
    assert(ctrl->queue_size() == 0U);
    assert(g_out_high[cfg::PIN_SAFETY_BRAKE] == true);
    assert(g_out_high[cfg::PIN_MOTOR_UP] == false);
    assert(g_out_high[cfg::PIN_MOTOR_DOWN] == false);

    // Direct FIFO CallQueue verification (stores explicit floor numbers, capacity = 8).
    CallQueue q;
    assert(q.empty() && !q.full());
    for (int8_t i = 0; i < 8; ++i) {
        assert(q.push(static_cast<int8_t>(i % 6)));
    }
    assert(q.full() && !q.push(1));
    int8_t popped = -1;
    assert(q.pop(popped) && popped == 0);
    assert(q.pop(popped) && popped == 1);
    assert(q.size() == 6U);

    // Invalid floors rejected without queuing and light Fault_Light.
    assert(ctrl->enqueue_call(-2, true, true, true) == CallRejectReason::InvalidFloor);
    assert(ctrl->enqueue_call(6, false, false, false) == CallRejectReason::InvalidFloor);
    assert(ctrl->enqueue_call(99, true, true, true) == CallRejectReason::InvalidFloor);
    assert(app::g_elevator.invalid_requests() == 3UL);
    ctrl->apply_outputs(ctrl->compute_outputs());
    assert(g_out_high[cfg::PIN_FAULT_LIGHT] == true);
    pulse_reset();
    assert(g_out_high[cfg::PIN_FAULT_LIGHT] == false);

    // Current floor while stopped and consecutive duplicates are ignored.
    assert(ctrl->enqueue_call(5, true, false, false) == CallRejectReason::DuplicateOrCurrent);
    assert(ctrl->enqueue_call(3, false, false, false) == CallRejectReason::Accepted);
    assert(ctrl->enqueue_call(3, true, false, false) == CallRejectReason::DuplicateOrCurrent);
    assert(ctrl->enqueue_call(1, false, false, false) == CallRejectReason::Accepted);
    assert(ctrl->enqueue_call(4, true, false, false) == CallRejectReason::Accepted);
    assert(ctrl->queue_size() == 3U);

    // Step dispatches FIFO order: first 3, then 1, then 4.
    step_after(10UL);
    assert(ctrl->target_floor() == 3 && ctrl->state() == ElevatorState::MovingDown);
    assert(g_out_high[cfg::PIN_MOTOR_DOWN] == true && g_out_high[cfg::PIN_SAFETY_BRAKE] == false);
    assert(ctrl->queue_size() == 2U);

    // Arrives at Floor 3 across uint32_t rollover during DoorOpen hold.
    g_in.floor_aligned = false;
    step_after(100UL);
    g_in.current_floor = 3;
    g_in.floor_aligned = true;
    g_clock_ms = std::numeric_limits<uint32_t>::max() - 200UL;
    loop();
    complete_door_cycle_with_obstruction();
    // Door cycle finished -> Idle, then next step pops Floor 1.
    assert(ctrl->state() == ElevatorState::Idle);
    step_after(10UL);
    assert(ctrl->target_floor() == 1 && ctrl->state() == ElevatorState::MovingDown);

    // Arrive Floor 1, complete door without obstruction, then dispatch Floor 4 (MovingUp).
    g_in.current_floor = 1;
    step_after(100UL);
    assert(ctrl->state() == ElevatorState::DoorOpening);
    g_in.door_locked = false;
    g_in.door_closed = false;
    g_in.door_open = true;
    step_after(50UL);
    step_after(cfg::DOOR_OPEN_HOLD_MS);
    g_in.door_open = false;
    g_in.door_closed = true;
    g_in.door_locked = true;
    step_after(50UL);
    assert(ctrl->state() == ElevatorState::Idle);

    step_after(10UL);
    assert(ctrl->target_floor() == 4 && ctrl->state() == ElevatorState::MovingUp);
    assert(g_out_high[cfg::PIN_MOTOR_UP] == true && g_out_high[cfg::PIN_SAFETY_BRAKE] == false);
}

static void check_restricted_floor_zero() {
    using app::CallRejectReason;
    using app::ElevatorState;
    app::IElevatorController* ctrl = app::g_controller;

    reset_hal(500UL);
    g_in.current_floor = 2;
    step_after(10UL);

    // Landing call or missing either cabin key must reject Floor 0.
    assert(ctrl->enqueue_call(0, false, true, true) == CallRejectReason::RestrictedFloor0);
    assert(ctrl->enqueue_call(0, true, true, false) == CallRejectReason::RestrictedFloor0);
    assert(ctrl->enqueue_call(0, true, false, true) == CallRejectReason::RestrictedFloor0);
    assert(ctrl->queue_size() == 0U);

    // Enqueue Floor 0 with both keys, then remove Key 2 before Idle dispatch starts movement.
    assert(ctrl->enqueue_call(0, true, true, true) == CallRejectReason::Accepted);
    g_in.cabin_key_1 = true;
    g_in.cabin_key_2 = false;
    step_after(10UL);
    assert(ctrl->state() == ElevatorState::Idle);
    assert(ctrl->target_floor() == -1);
    assert(g_out_high[cfg::PIN_MOTOR_DOWN] == false);

    // Valid cabin call with both keys moves to Floor 0.
    trigger_call(0, true, true, true);
    step_after(10UL);
    assert(ctrl->state() == ElevatorState::MovingDown && ctrl->target_floor() == 0);
    assert(g_out_high[cfg::PIN_MOTOR_DOWN] == true);
}

static void check_forced_door_power_loss_and_emergency() {
    using app::ElevatorState;
    app::IElevatorController* ctrl = app::g_controller;

    // 1. Forced door opening while moving down -> Fault + Forced_Door_Alarm + Safety_Brake.
    reset_hal(1000UL);
    trigger_call(2, false, false, false);
    step_after(10UL);
    assert(ctrl->state() == ElevatorState::MovingDown);
    assert(g_out_high[cfg::PIN_MOTOR_DOWN] == true);

    g_in.floor_aligned = false;
    g_in.door_locked = false;
    step_after(10UL);
    assert(ctrl->state() == ElevatorState::Fault);
    assert(g_out_high[cfg::PIN_MOTOR_DOWN] == false);
    assert(g_out_high[cfg::PIN_SAFETY_BRAKE] == true);
    assert(g_out_high[cfg::PIN_FORCED_DOOR_ALARM] == true);
    assert(g_out_high[cfg::PIN_FAULT_LIGHT] == true);

    // Reset cannot clear while door remains unlocked; succeeds once closed and locked.
    pulse_reset();
    assert(ctrl->state() == ElevatorState::Fault);
    g_in.floor_aligned = true;
    g_in.door_locked = true;
    pulse_reset();
    assert(ctrl->state() == ElevatorState::Idle);
    assert(g_out_high[cfg::PIN_FORCED_DOOR_ALARM] == false);

    // 2. Mains power failure during movement -> cuts traction & door cmds, applies brake, PowerLoss.
    g_in.current_floor = 4;
    trigger_call(1, false, false, false);
    step_after(10UL);
    assert(ctrl->state() == ElevatorState::MovingDown);

    g_in.mains_power_ok = false;
    step_after(10UL);
    assert(ctrl->state() == ElevatorState::PowerLoss);
    assert(g_out_high[cfg::PIN_MOTOR_UP] == false);
    assert(g_out_high[cfg::PIN_MOTOR_DOWN] == false);
    assert(g_out_high[cfg::PIN_DOOR_OPEN_CMD] == false);
    assert(g_out_high[cfg::PIN_DOOR_CLOSE_CMD] == false);
    assert(g_out_high[cfg::PIN_SAFETY_BRAKE] == true);
    assert(g_out_high[cfg::PIN_POWER_FAIL_LIGHT] == true);

    // Power restored: must NOT auto-resume movement until Reset_PB.
    g_in.mains_power_ok = true;
    step_after(100UL);
    assert(ctrl->state() == ElevatorState::PowerLoss);
    assert(g_out_high[cfg::PIN_SAFETY_BRAKE] == true);
    assert(g_out_high[cfg::PIN_POWER_FAIL_LIGHT] == true);

    pulse_reset();
    assert(ctrl->state() == ElevatorState::Idle);
    assert(g_out_high[cfg::PIN_POWER_FAIL_LIGHT] == false);

    // 3. Emergency stop NC opened -> immediate brake & Fault until closed + Reset_PB.
    trigger_call(5, false, false, false);
    step_after(10UL);
    assert(ctrl->state() == ElevatorState::MovingUp);
    g_in.emergency_ok = false;
    step_after(10UL);
    assert(ctrl->state() == ElevatorState::Fault);
    assert(g_out_high[cfg::PIN_MOTOR_UP] == false);
    assert(g_out_high[cfg::PIN_SAFETY_BRAKE] == true);
    pulse_reset();
    assert(ctrl->state() == ElevatorState::Fault);
    g_in.emergency_ok = true;
    pulse_reset();
    assert(ctrl->state() == ElevatorState::Idle);
}

int main() {
    check_constructor_and_queue_fifo();
    check_restricted_floor_zero();
    check_forced_door_power_loss_and_emergency();
    return 0;
}
