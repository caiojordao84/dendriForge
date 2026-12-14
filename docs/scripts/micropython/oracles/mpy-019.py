#!/usr/bin/env python3
"""Deterministic oracle for the MPY-019 freight elevator fixture."""

from pathlib import Path
import sys

from mpy_shim import SimEnvironment, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-019"
BOARD_SRC = CASE_DIR / "mpy-019-elevator-interlock.py"
sys.path.insert(0, str(CASE_DIR))
import elevator_core as core


def expect_error(error_type, operation, *args):
    try:
        operation(*args)
    except core.ElevatorError as error:
        assert isinstance(error, error_type)
    else:
        raise AssertionError(f"Expected {error_type.__name__}")


def check_fifo_and_access() -> None:
    fifo = core.FloorQueue()
    floors = (3, 1, 4, 2, 0, 5, 3, 2)
    assert len(floors) == core.QUEUE_CAPACITY
    for floor in floors:
        fifo.append(floor)
    expect_error(core.QueueFullError, fifo.append, 1)
    assert fifo.snapshot() == floors
    assert tuple(fifo.popleft() for _ in floors) == floors

    ctrl: core.ElevatorControllerProtocol = core.IndustrialElevator()
    assert ctrl.state == core.IDLE and ctrl.current_floor == 5
    assert ctrl.get_outputs().safety_brake
    for floor in (-1, 6, 99, True, 3.0):
        expect_error(core.InvalidFloorError, ctrl.enqueue_call, floor, True, True, True)
    for from_cabin, key_1, key_2 in ((False, True, True), (True, False, True), (True, True, False)):
        expect_error(core.AccessDeniedError, ctrl.enqueue_call, 0, from_cabin, key_1, key_2)
    assert not ctrl.pending_floors()

    assert not ctrl.enqueue_call(5, False, False, False)
    assert ctrl.enqueue_call(0, True, True, True)
    assert not ctrl.enqueue_call(0, True, True, True)
    assert ctrl.enqueue_call(3, False, False, False)
    assert ctrl.pending_floors() == (0, 3)
    # Revocation before departure removes Floor 0 and leaves the other call in order.
    inputs = core.ElevatorInputs(cabin_key_1=True, cabin_key_2=False)
    assert ctrl.step(inputs, 0) == core.MOVING_DOWN and ctrl.target_floor == 3
    assert not ctrl.enqueue_call(3, False, False, False)
    assert ctrl.pending_floors() == ()

    ctrl = core.IndustrialElevator()
    assert ctrl.enqueue_call(0, True, True, True)
    inputs.cabin_key_2 = True
    assert ctrl.step(inputs, 0) == core.MOVING_DOWN and ctrl.target_floor == 0
    inputs.cabin_key_2 = False
    inputs.floor_aligned = False
    assert ctrl.step(inputs, 1) == core.MOVING_DOWN and ctrl.target_floor == 0
    inputs.current_floor = 0
    inputs.floor_aligned = True
    assert ctrl.step(inputs, 2) == core.DOOR_OPENING


def check_fault_latches() -> None:
    for moving in (False, True):
        ctrl = core.IndustrialElevator()
        inputs = core.ElevatorInputs()
        if moving:
            assert ctrl.enqueue_call(2, False, False, False)
            assert ctrl.step(inputs, 0) == core.MOVING_DOWN
        inputs.floor_aligned = not moving
        inputs.door_closed = not moving
        inputs.door_locked = moving
        assert ctrl.step(inputs, 1) == core.FAULT
        out = ctrl.get_outputs()
        assert out.safety_brake and out.forced_door_alarm and out.fault_light
        assert not out.motor_up and not out.motor_down and not out.door_open_cmd
        inputs.reset_pb = True
        assert ctrl.step(inputs, 2) == core.FAULT
        inputs.door_closed = True
        inputs.door_locked = True
        inputs.floor_aligned = True
        assert ctrl.step(inputs, 3) == core.FAULT  # Holding reset cannot clear the alarm.
        inputs.reset_pb = False
        assert ctrl.step(inputs, 4) == core.FAULT
        inputs.reset_pb = True
        assert ctrl.step(inputs, 5) == core.IDLE
        assert not ctrl.get_outputs().forced_door_alarm
        assert ctrl.get_outputs().safety_brake and ctrl.target_floor is None

    ctrl = core.IndustrialElevator()
    inputs = core.ElevatorInputs()
    assert ctrl.enqueue_call(4, False, False, False)
    assert ctrl.enqueue_call(2, False, False, False)
    assert ctrl.step(inputs, 0) == core.MOVING_DOWN
    inputs.mains_power_ok = False
    inputs.reset_pb = True
    assert ctrl.step(inputs, 1) == core.POWER_LOSS
    out = ctrl.get_outputs()
    assert out.power_fail_light and out.safety_brake
    assert not (out.motor_up or out.motor_down or out.door_open_cmd or out.door_close_cmd or out.door_lock_cmd)
    assert not ctrl.pending_floors() and ctrl.target_floor is None
    expect_error(core.ElevatorError, ctrl.enqueue_call, 2, False, False, False)
    inputs.mains_power_ok = True
    assert ctrl.step(inputs, 2) == core.POWER_LOSS
    inputs.reset_pb = False
    assert ctrl.step(inputs, 3) == core.POWER_LOSS
    inputs.reset_pb = True
    assert ctrl.step(inputs, 4) == core.IDLE
    assert ctrl.step(inputs, 5) == core.IDLE and not ctrl.get_outputs().power_fail_light

    assert ctrl.enqueue_call(4, False, False, False)
    assert ctrl.step(inputs, 6) == core.MOVING_DOWN
    inputs.door_obstruction = True
    expect_error(core.DoorInterlockError, ctrl._require_traction, inputs)
    assert ctrl.step(inputs, 7) == core.FAULT
    assert ctrl.get_outputs().safety_brake and not ctrl.get_outputs().motor_down


def check_board_and_door_cycle() -> None:
    sim = SimEnvironment(start_ms=TICKS_MAX - 100)
    mod = sim.load_module(BOARD_SRC, "mpy_019")
    mod.setup()
    ctrl = mod.get_controller()
    uart_id, baud, uart_config = sim.uart_settings
    assert (uart_id, baud, uart_config["timeout"], uart_config["timeout_char"]) == (0, 9600, 0, 0)
    pins = (
        mod.PIN_MOTOR_UP, mod.PIN_MOTOR_DOWN, mod.PIN_BRAKE, mod.PIN_OPEN_CMD,
        mod.PIN_CLOSE_CMD, mod.PIN_LOCK_CMD,
    )
    up, down, brake, open_cmd, close_cmd, lock_cmd = pins
    assert tuple(sim.get_pin(pin) for pin in pins) == (0, 0, 1, 0, 0, 0)

    def set_active(pin, active):
        sim.set_input_pin(pin, 0 if active else 1)

    def set_position(floor, aligned=True):
        set_active(mod.PIN_FLOOR_ALIGNED, aligned)
        for bit, pin in enumerate(mod.FLOOR_PINS):
            set_active(pin, floor & (1 << bit))

    def set_door(closed, locked, opened, obstructed=False):
        set_active(mod.PIN_DOOR_CLOSED, closed)
        set_active(mod.PIN_DOOR_LOCKED, locked)
        set_active(mod.PIN_DOOR_OPEN, opened)
        set_active(mod.PIN_DOOR_OBSTRUCTION, obstructed)

    def scan(expected, delta_ms=1):
        sim.advance_ms(delta_ms)
        state = {pin: sim.get_pin(pin) for pin in pins}
        sim.pin_events.clear()
        assert mod.loop() == expected
        for _, pin, value in sim.pin_events:
            if pin not in state:
                continue
            state[pin] = value
            assert not (state[up] and state[down])
            assert not (state[open_cmd] and state[close_cmd])
            if state[up] or state[down]:
                assert not (state[brake] or state[open_cmd] or state[close_cmd])
            if pin in (up, down) and value:
                assert not sim.get_pin(mod.PIN_DOOR_CLOSED)
                assert not sim.get_pin(mod.PIN_DOOR_LOCKED)
                assert sim.get_pin(mod.PIN_DOOR_OBSTRUCTION)

    set_active(mod.PIN_EMERGENCY, True)
    set_active(mod.PIN_MAINS_POWER, True)
    set_position(5)
    set_door(True, True, False)
    scan(core.IDLE)

    # An expired header cannot turn a later byte into a floor request.
    sim.feed_uart_rx(bytes((mod.CALL_CABIN,)))
    scan(core.IDLE)
    sim.feed_uart_rx(b"\x00")
    scan(core.IDLE, mod.CALL_FRAME_TIMEOUT_MS)
    assert not ctrl.pending_floors() and mod.get_last_call_error() is None

    sim.feed_uart_rx(bytes((mod.CALL_CABIN, 0)))
    scan(core.IDLE)
    assert isinstance(mod.get_last_call_error(), core.AccessDeniedError)
    assert sim.get_pin(mod.PIN_FAULT_LIGHT) == 0
    sim.feed_uart_rx(bytes((mod.CALL_LANDING, 255)))
    scan(core.IDLE)
    assert isinstance(mod.get_last_call_error(), core.InvalidFloorError)

    set_active(mod.PIN_KEY_1, True)
    set_active(mod.PIN_KEY_2, True)
    sim.feed_uart_rx(bytes((mod.CALL_CABIN, 0)))
    scan(core.IDLE)
    assert ctrl.pending_floors() == (0,)
    set_active(mod.PIN_KEY_2, False)
    scan(core.IDLE)
    assert not ctrl.pending_floors() and sim.get_pin(brake)

    # A complete request survives a split across two scans; duplicate calls are ignored.
    sim.feed_uart_rx(bytes((mod.CALL_LANDING,)))
    scan(core.IDLE)
    sim.feed_uart_rx(bytes((3, mod.CALL_LANDING, 1, mod.CALL_LANDING, 3, mod.CALL_LANDING, 4)))
    scan(core.IDLE)
    assert ctrl.pending_floors() == (3, 1, 4) and mod.get_last_call_error() is None
    scan(core.MOVING_DOWN)
    set_position(4)
    scan(core.MOVING_DOWN)
    set_position(3, aligned=False)
    scan(core.MOVING_DOWN)
    set_position(3)
    scan(core.DOOR_OPENING)
    assert sim.get_pin(open_cmd) and sim.get_pin(brake) and not sim.get_pin(down)

    set_door(False, False, True)
    scan(core.DOOR_OPEN)
    scan(core.DOOR_OPEN, core.DOOR_OPEN_HOLD_MS - 1)
    scan(core.DOOR_CLOSING)
    assert sim.now_ms > TICKS_MAX
    assert sim.get_pin(close_cmd)
    set_door(False, False, False, obstructed=True)
    scan(core.DOOR_OPENING)
    assert sim.get_pin(open_cmd) and not sim.get_pin(close_cmd)
    set_door(False, False, True)
    scan(core.DOOR_OPEN)
    scan(core.DOOR_CLOSING, core.DOOR_OPEN_HOLD_MS)
    set_door(True, False, False)
    scan(core.DOOR_CLOSING)
    assert sim.get_pin(lock_cmd) and sim.get_pin(brake) and not sim.get_pin(down)
    set_door(True, True, False)
    scan(core.IDLE)
    scan(core.MOVING_DOWN)
    assert ctrl.target_floor == 1 and ctrl.pending_floors() == (4,)

    set_position(1)
    scan(core.DOOR_OPENING)
    set_door(False, False, True)
    scan(core.DOOR_OPEN)
    scan(core.DOOR_CLOSING, core.DOOR_OPEN_HOLD_MS)
    set_door(True, True, False)
    scan(core.IDLE)
    scan(core.MOVING_UP)
    assert ctrl.target_floor == 4 and sim.get_pin(up)
    set_active(mod.PIN_MAINS_POWER, False)
    scan(core.POWER_LOSS)
    assert tuple(sim.get_pin(pin) for pin in pins) == (0, 0, 1, 0, 0, 0)
    assert sim.get_pin(mod.PIN_POWER_FAIL_LIGHT)
    set_active(mod.PIN_MAINS_POWER, True)
    scan(core.POWER_LOSS)
    set_active(mod.PIN_RESET, True)
    scan(core.IDLE)
    set_active(mod.PIN_RESET, False)
    assert not sim.get_pin(mod.PIN_POWER_FAIL_LIGHT)
    sim.feed_uart_rx(bytes((mod.CALL_LANDING, 4)))
    scan(core.IDLE)
    scan(core.MOVING_UP)
    set_active(mod.PIN_EMERGENCY, False)
    scan(core.FAULT)
    assert sim.get_pin(brake) and not sim.get_pin(up)
    assert sim.get_pin(mod.PIN_FAULT_LIGHT) and not sim.get_pin(mod.PIN_FORCED_DOOR_ALARM)
    assert sim.sleep_calls == 0


if __name__ == "__main__":
    check_fifo_and_access()
    check_fault_latches()
    check_board_and_door_cycle()
