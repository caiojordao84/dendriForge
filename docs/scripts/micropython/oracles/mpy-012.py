#!/usr/bin/env python3
"""Host deterministic oracle for MPY-012 (Conveyor Belt & Piece Counting)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, SimPin, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-012"
CORE_SRC = CASE_DIR / "conveyor_core.py"
BOARD_SRC = CASE_DIR / "mpy-012-conveyor-belt.py"


def check_syntax_and_ast() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    board_text = BOARD_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        compile(ast.parse(board_text, filename=str(BOARD_SRC)), str(BOARD_SRC), "exec")

    ifs = [n for n in ast.walk(core_tree) if isinstance(n, ast.If)]
    elifs = [n for n in ifs if n.orelse and isinstance(n.orelse[0], ast.If)]
    dicts = [n for n in ast.walk(core_tree) if isinstance(n, ast.Dict)]
    assert ifs and elifs and dicts, "Expected if/elif/else and state-dispatch Dict"


def check_conveyor_transitions_and_batch_lockout() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import conveyor_core as cc
    finally:
        sys.path.pop(0)

    start = TICKS_MAX - 60
    sim = SimEnvironment(start_ms=start)
    mod = sim.load_module(BOARD_SRC, "mpy_012")
    mod.setup()
    ctrl = mod.get_controller()

    # Verify PULL_UP modes and safe initial Idle outputs
    assert sim.get_pin_mode(mod.PIN_SENSOR_IN) == SimPin.IN
    assert sim.get_pin_mode(mod.PIN_MOTOR_1) == SimPin.OUT
    assert (sim.get_pin(mod.PIN_MOTOR_1), sim.get_pin(mod.PIN_MOTOR_2)) == (0, 0)
    assert (sim.get_pin(mod.PIN_LIGHT_GREEN), sim.get_pin(mod.PIN_LIGHT_RED), sim.get_pin(mod.PIN_LIGHT_ALARM)) == (0, 1, 0)

    # Set idle field wiring: NA pins HIGH (1), NF pins Stop/Emergency LOW (0 = safe)
    for pin in (mod.PIN_SENSOR_IN, mod.PIN_SENSOR_OUT, mod.PIN_START_PB, mod.PIN_RESET_PB):
        sim.set_input_pin(pin, 1)
    sim.set_input_pin(mod.PIN_STOP_PB, 0)
    sim.set_input_pin(mod.PIN_EMERGENCY, 0)

    def scan(dt_ms: int = 20):
        sim.advance_ms(dt_ms)
        return mod.loop()

    # Initial scan at +0 (allowed once) -> Idle
    st, cnt, _outs, upd = mod.loop()
    assert upd is True and st == cc.STATE_IDLE and cnt == 0

    # Gate blocks scan before 20 ms
    sim.set_input_pin(mod.PIN_START_PB, 0)  # assert Start (LOW)
    st, cnt, _outs, upd = scan(10)
    assert upd is False and st == cc.STATE_IDLE

    # After +20 ms total -> Idle -> Running (Motor 1 ON, Motor 2 OFF while empty)
    st, cnt, _outs, upd = scan(10)
    sim.set_input_pin(mod.PIN_START_PB, 1)
    assert upd is True and st == cc.STATE_RUNNING
    assert (sim.get_pin(mod.PIN_MOTOR_1), sim.get_pin(mod.PIN_MOTOR_2)) == (1, 0)
    assert (sim.get_pin(mod.PIN_LIGHT_GREEN), sim.get_pin(mod.PIN_LIGHT_RED)) == (1, 0)

    # Prolonged pulse on SENSOR_IN across 5 scans -> counts EXACTLY once!
    sim.set_input_pin(mod.PIN_SENSOR_IN, 0)
    for _ in range(5):
        st, cnt, _outs, upd = scan(20)
        assert upd is True and cnt == 1
    assert sim.get_pin(mod.PIN_MOTOR_2) == 1  # conveyor 2 now running because piece_count > 0
    sim.set_input_pin(mod.PIN_SENSOR_IN, 1)
    scan(20)
    assert ctrl.piece_count == 1

    # Exit sensor decrements count back to 0 -> Motor 2 stops
    sim.set_input_pin(mod.PIN_SENSOR_OUT, 0)
    scan(20)
    sim.set_input_pin(mod.PIN_SENSOR_OUT, 1)
    scan(20)
    assert ctrl.piece_count == 0 and sim.get_pin(mod.PIN_MOTOR_2) == 0

    # Fill to STORAGE_MAX (15) across 30-bit rollover -> enters BatchFull (Motor1=0, Motor2=1, Alarm=1)
    for i in range(cc.STORAGE_MAX):
        sim.set_input_pin(mod.PIN_SENSOR_IN, 0)
        scan(20)
        sim.set_input_pin(mod.PIN_SENSOR_IN, 1)
        scan(20)
    assert ctrl.piece_count == 15 and ctrl.state == cc.STATE_BATCH_FULL
    assert (sim.get_pin(mod.PIN_MOTOR_1), sim.get_pin(mod.PIN_MOTOR_2), sim.get_pin(mod.PIN_LIGHT_ALARM)) == (0, 1, 1)

    # Extra entry pulse in BatchFull is ignored; exit pulse drops to 14 and resumes Running
    sim.set_input_pin(mod.PIN_SENSOR_IN, 0)
    scan(20)
    assert ctrl.piece_count == 15 and ctrl.state == cc.STATE_BATCH_FULL
    sim.set_input_pin(mod.PIN_SENSOR_IN, 1)
    sim.set_input_pin(mod.PIN_SENSOR_OUT, 0)
    scan(20)
    assert ctrl.piece_count == 14 and ctrl.state == cc.STATE_RUNNING
    sim.set_input_pin(mod.PIN_SENSOR_OUT, 1)
    scan(20)

    # Stop PB (NF -> HIGH) returns Running -> Idle
    sim.set_input_pin(mod.PIN_START_PB, 0)
    sim.set_input_pin(mod.PIN_STOP_PB, 1)
    scan(1)
    assert ctrl.state == cc.STATE_IDLE
    sim.set_input_pin(mod.PIN_STOP_PB, 0)
    scan(20)
    assert ctrl.state == cc.STATE_IDLE
    sim.set_input_pin(mod.PIN_START_PB, 1)

    # Emergency Stop (NF -> HIGH) triggers Fault -> Reset requires Emergency OK + Reset PB
    sim.set_input_pin(mod.PIN_EMERGENCY, 1)
    scan(1)
    assert ctrl.state == cc.STATE_FAULT
    assert (sim.get_pin(mod.PIN_MOTOR_1), sim.get_pin(mod.PIN_LIGHT_RED), sim.get_pin(mod.PIN_LIGHT_ALARM)) == (0, 1, 1)

    # Releasing Emergency with Reset held does not clear the fault or count.
    sim.set_input_pin(mod.PIN_RESET_PB, 0)
    scan(20)
    assert ctrl.state == cc.STATE_FAULT and ctrl.piece_count == 14
    sim.set_input_pin(mod.PIN_EMERGENCY, 0)
    scan(20)
    assert ctrl.state == cc.STATE_FAULT
    sim.set_input_pin(mod.PIN_RESET_PB, 1)
    scan(20)
    sim.set_input_pin(mod.PIN_RESET_PB, 0)
    scan(20)
    assert ctrl.state == cc.STATE_IDLE and ctrl.piece_count == 0
    sim.set_input_pin(mod.PIN_RESET_PB, 1)

    # Unexpected state fallback -> Fault
    ctrl.state = 99
    scan(20)
    assert ctrl.state == cc.STATE_FAULT
    assert cc.compute_outputs(99, 0) == (False, False, False, True, True)
    assert sim.sleep_calls == 0


def run() -> None:
    check_syntax_and_ast()
    check_conveyor_transitions_and_batch_lockout()


if __name__ == "__main__":
    run()
