#!/usr/bin/env python3
"""Host deterministic oracle for MPY-015 (Multi-Sequence Pneumatic Station)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, SimPin, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-015"
CORE_SRC = CASE_DIR / "pneumatic_core.py"
BOARD_SRC = CASE_DIR / "mpy-015-pneumatic-station.py"


def check_syntax_and_ast() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    board_text = BOARD_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        board_tree = ast.parse(board_text, filename=str(BOARD_SRC))
        compile(board_tree, str(BOARD_SRC), "exec")

    class_names = {n.name for n in core_tree.body if isinstance(n, ast.ClassDef)}
    assert {
        "SequenceMode",
        "FaultCode",
        "ValveCmd",
        "StepSpec",
        "StationState",
        "PneumaticStation",
    }.issubset(class_names), class_names

    station_cls = next(
        n for n in core_tree.body if isinstance(n, ast.ClassDef) and n.name == "PneumaticStation"
    )
    run_cycle_fn = next(
        n for n in station_cls.body if isinstance(n, ast.FunctionDef) and n.name == "run_cycle"
    )
    assert any(isinstance(n, ast.While) for n in ast.walk(run_cycle_fn))
    step_fn = next(n for n in station_cls.body if isinstance(n, ast.FunctionDef) and n.name == "step")
    assert not any(isinstance(n, ast.While) for n in ast.walk(step_fn))

    # Ensure only _hw_write_coils writes to valve Pin keys in board adapter
    valve_keys = {"v_a_ext", "v_a_ret", "v_b_ext", "v_b_ret"}
    for fn in (n for n in board_tree.body if isinstance(n, ast.FunctionDef)):
        if fn.name in ("_hw_write_coils", "setup"):
            continue
        for node in ast.walk(fn):
            if (
                isinstance(node, ast.Subscript)
                and isinstance(node.value, ast.Name)
                and node.value.id == "_hw"
                and isinstance(node.slice, ast.Constant)
                and node.slice.value in valve_keys
            ):
                raise AssertionError(f"Direct valve pin access outside _hw_write_coils in {fn.name}")


def assert_no_valve_interlock_in_events(sim: SimEnvironment, mod) -> None:
    """Replays every single GPIO write event to enforce coil mutual exclusion."""
    levels = {
        mod.PIN_VALVE_A_EXT: 0,
        mod.PIN_VALVE_A_RET: 0,
        mod.PIN_VALVE_B_EXT: 0,
        mod.PIN_VALVE_B_RET: 0,
    }
    for idx, (t_ms, pid, lvl) in enumerate(sim.pin_events):
        if pid in levels:
            levels[pid] = lvl
            assert not (levels[mod.PIN_VALVE_A_EXT] and levels[mod.PIN_VALVE_A_RET]), (idx, t_ms, levels)
            assert not (levels[mod.PIN_VALVE_B_EXT] and levels[mod.PIN_VALVE_B_RET]), (idx, t_ms, levels)


def _set_home_wiring(sim: SimEnvironment, mod) -> None:
    # Limit switches NA (LOW = active): A0 and B0 active, A1 and B1 inactive
    sim.set_input_pin(mod.PIN_SENSOR_A0, 0)
    sim.set_input_pin(mod.PIN_SENSOR_A1, 1)
    sim.set_input_pin(mod.PIN_SENSOR_B0, 0)
    sim.set_input_pin(mod.PIN_SENSOR_B1, 1)
    # Operator switches: Start/Reset NA released (1), Stop/Emergency NC safe (0)
    sim.set_input_pin(mod.PIN_START_PB, 1)
    sim.set_input_pin(mod.PIN_RESET_PB, 1)
    sim.set_input_pin(mod.PIN_STOP_PB, 0)
    sim.set_input_pin(mod.PIN_EMERGENCY, 0)
    sim.set_input_pin(mod.PIN_MODE_BIT0, 1)
    sim.set_input_pin(mod.PIN_MODE_BIT1, 1)


def _make_cylinder_physics_hook(sim: SimEnvironment, mod, stroke_ticks: int = 3, step_ms: int = 50):
    """Deterministic cylinder model reacting to active coils over multiple polls."""
    progress = {"a": 0, "b": 0, "a_ticks": 0, "b_ticks": 0}

    def poll_hook() -> None:
        sim.advance_ms(step_ms)
        a_ext = sim.get_pin(mod.PIN_VALVE_A_EXT) == 1
        a_ret = sim.get_pin(mod.PIN_VALVE_A_RET) == 1
        b_ext = sim.get_pin(mod.PIN_VALVE_B_EXT) == 1
        b_ret = sim.get_pin(mod.PIN_VALVE_B_RET) == 1

        if a_ext and progress["a"] < 1:
            progress["a_ticks"] += 1
            if progress["a_ticks"] >= stroke_ticks:
                progress["a"] = 1
                progress["a_ticks"] = 0
        elif a_ret and progress["a"] > 0:
            progress["a_ticks"] += 1
            if progress["a_ticks"] >= stroke_ticks:
                progress["a"] = 0
                progress["a_ticks"] = 0

        if b_ext and progress["b"] < 1:
            progress["b_ticks"] += 1
            if progress["b_ticks"] >= stroke_ticks:
                progress["b"] = 1
                progress["b_ticks"] = 0
        elif b_ret and progress["b"] > 0:
            progress["b_ticks"] += 1
            if progress["b_ticks"] >= stroke_ticks:
                progress["b"] = 0
                progress["b_ticks"] = 0

        sim.set_input_pin(mod.PIN_SENSOR_A0, 0 if progress["a"] == 0 else 1)
        sim.set_input_pin(mod.PIN_SENSOR_A1, 0 if progress["a"] == 1 else 1)
        sim.set_input_pin(mod.PIN_SENSOR_B0, 0 if progress["b"] == 0 else 1)
        sim.set_input_pin(mod.PIN_SENSOR_B1, 0 if progress["b"] == 1 else 1)

    return poll_hook


def check_all_four_sequences() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import pneumatic_core as pc
    finally:
        sys.path.pop(0)

    assert pc.SequenceMode.CROSS == 0
    assert pc.SequenceMode.CLAMP_PRESS == 1
    assert pc.SequenceMode.DUAL_CLAMP == 2
    assert pc.SequenceMode.OVERLAP == 3

    expected_step_counts = {
        pc.SequenceMode.CROSS: 4,
        pc.SequenceMode.CLAMP_PRESS: 4,
        pc.SequenceMode.DUAL_CLAMP: 3,
        pc.SequenceMode.OVERLAP: 3,
    }

    for mode, exp_steps in expected_step_counts.items():
        sim = SimEnvironment(start_ms=0)
        mod = sim.load_module(BOARD_SRC, f"mpy_015_seq_{int(mode)}")
        mod.setup()
        _set_home_wiring(sim, mod)

        # Select sequence via physical 2-bit selector + Start_PB
        sim.set_input_pin(mod.PIN_MODE_BIT0, 0 if (int(mode) & 1) else 1)
        sim.set_input_pin(mod.PIN_MODE_BIT1, 0 if (int(mode) & 2) else 1)
        assert mod.read_mode_selector() == int(mode)

        station = mod.get_station()
        seen_steps = []
        orig_write = station.write_valves

        def spy_write(cmd, orig=orig_write, log=seen_steps):
            if cmd != pc.VALVES_OFF:
                log.append((cmd.a_ext, cmd.a_ret, cmd.b_ext, cmd.b_ret))
            return orig(cmd)

        station.write_valves = spy_write
        sim.set_input_pin(mod.PIN_START_PB, 0)
        hook = _make_cylinder_physics_hook(sim, mod)
        assert mod.loop(poll_hook=hook) is False
        assert station.state.running
        for _ in range(32):
            if mod.loop(poll_hook=hook):
                break
        else:
            raise AssertionError("cycle did not finish")
        assert not mod.loop(poll_hook=hook)
        assert not station.state.running  # Start is still held.
        assert station.state.fault == pc.FaultCode.NONE
        assert station.state.cycles_completed == 1
        assert len(seen_steps) == exp_steps
        assert seen_steps == [
            (s.cmd.a_ext, s.cmd.a_ret, s.cmd.b_ext, s.cmd.b_ret) for s in pc.RECIPES[mode]
        ]

        # Valves must be OFF after cycle completion
        for vp in (mod.PIN_VALVE_A_EXT, mod.PIN_VALVE_A_RET, mod.PIN_VALVE_B_EXT, mod.PIN_VALVE_B_RET):
            assert sim.get_pin(vp) == 0
        assert sim.get_pin(mod.PIN_RUN_LIGHT) == 0
        assert_no_valve_interlock_in_events(sim, mod)
        assert sim.sleep_calls == 0


def check_interlock_timeout_conflicts_and_emergency() -> None:
    import pneumatic_core as pc

    # 1. Home-only guard: refuse start if A1 active
    sim = SimEnvironment(start_ms=0)
    mod = sim.load_module(BOARD_SRC, "mpy_015_faults")
    mod.setup()
    _set_home_wiring(sim, mod)
    sim.set_input_pin(mod.PIN_SENSOR_A0, 1)
    sim.set_input_pin(mod.PIN_SENSOR_A1, 0)
    station = mod.get_station()
    assert mod.run_selected_cycle(pc.SequenceMode.CROSS) is False
    assert station.state.fault == pc.FaultCode.NONE and station.state.running is False

    # 2. Centralized valve interlock error (both coils on A or B)
    _set_home_wiring(sim, mod)
    assert station.write_valves(pc.ValveCmd(a_ext=True, a_ret=True)) is False
    assert station.state.fault == pc.FaultCode.INTERLOCK_ERROR
    assert sim.get_pin(mod.PIN_FAULT_LIGHT) == 1
    assert station.reset_fault(True, True, False, True, False) is True
    assert station.write_valves(pc.ValveCmd(b_ext=True, b_ret=True)) is False
    assert station.state.fault == pc.FaultCode.INTERLOCK_ERROR
    assert station.reset_fault(True, True, False, True, False) is True

    # 3. Step timeout (3000 ms) across 30-bit ticks_ms() rollover
    sim_t = SimEnvironment(start_ms=TICKS_MAX - 1000)
    mod_t = sim_t.load_module(BOARD_SRC, "mpy_015_timeout")
    mod_t.setup()
    _set_home_wiring(sim_t, mod_t)
    st_t = mod_t.get_station()
    ticks_seen = [0]

    def stall_hook() -> None:
        # Advance 1000 ms on first poll, 1999 ms on second (2999 ms -> not timed out),
        # then +1 ms (3000 ms -> LIMIT_SWITCH_TIMEOUT!)
        if ticks_seen[0] == 0:
            sim_t.advance_ms(0)
        elif ticks_seen[0] == 1:
            sim_t.advance_ms(2999)
        else:
            sim_t.advance_ms(1)
        ticks_seen[0] += 1

    assert mod_t.run_selected_cycle(pc.SequenceMode.CROSS, poll_hook=stall_hook) is False
    assert st_t.state.fault == pc.FaultCode.LIMIT_SWITCH_TIMEOUT
    assert sim_t.get_pin(mod_t.PIN_TIMEOUT_LIGHT) == 1
    assert sim_t.get_pin(mod_t.PIN_FAULT_LIGHT) == 1
    assert sim_t.get_pin(mod_t.PIN_VALVE_A_EXT) == 0
    assert_no_valve_interlock_in_events(sim_t, mod_t)

    # 4. Sensor conflict (A0 & A1 both active)
    sim_c = SimEnvironment(start_ms=0)
    mod_c = sim_c.load_module(BOARD_SRC, "mpy_015_conflict")
    mod_c.setup()
    _set_home_wiring(sim_c, mod_c)
    sim_c.set_input_pin(mod_c.PIN_SENSOR_A0, 0)
    sim_c.set_input_pin(mod_c.PIN_SENSOR_A1, 0)
    assert mod_c.run_selected_cycle(pc.SequenceMode.CROSS) is False
    assert mod_c.get_station().state.fault == pc.FaultCode.SENSOR_CONFLICT

    # 5. Emergency Stop during cycle -> FaultCode.EMERGENCY_STOP -> Reset requires NC restored
    sim_e = SimEnvironment(start_ms=0)
    mod_e = sim_e.load_module(BOARD_SRC, "mpy_015_estop")
    mod_e.setup()
    _set_home_wiring(sim_e, mod_e)
    st_e = mod_e.get_station()
    step_cnt = [0]

    def estop_hook() -> None:
        sim_e.advance_ms(50)
        step_cnt[0] += 1
        if step_cnt[0] >= 2:
            sim_e.set_input_pin(mod_e.PIN_EMERGENCY, 1)  # NC opened -> Emergency triggered

    assert mod_e.run_selected_cycle(pc.SequenceMode.CROSS, poll_hook=estop_hook) is False
    assert st_e.state.fault == pc.FaultCode.EMERGENCY_STOP
    assert sim_e.get_pin(mod_e.PIN_VALVE_A_EXT) == 0 and sim_e.get_pin(mod_e.PIN_FAULT_LIGHT) == 1

    # Reset while Emergency is still open keeps fault
    sim_e.set_input_pin(mod_e.PIN_RESET_PB, 0)
    mod_e.loop()
    assert st_e.state.fault == pc.FaultCode.EMERGENCY_STOP

    # A rejected reset requires a new press after Emergency is restored.
    sim_e.set_input_pin(mod_e.PIN_EMERGENCY, 0)
    mod_e.loop()
    assert st_e.state.fault == pc.FaultCode.EMERGENCY_STOP
    sim_e.set_input_pin(mod_e.PIN_RESET_PB, 1)
    mod_e.loop()
    sim_e.set_input_pin(mod_e.PIN_RESET_PB, 0)
    mod_e.loop()
    assert st_e.state.fault == pc.FaultCode.NONE and sim_e.get_pin(mod_e.PIN_FAULT_LIGHT) == 0

    # 6. Invalid mode
    assert mod_e.run_selected_cycle(7) is False
    assert st_e.state.fault == pc.FaultCode.INVALID_MODE
    assert_no_valve_interlock_in_events(sim_e, mod_e)
    assert sim.sleep_calls == 0 and sim_t.sleep_calls == 0 and sim_e.sleep_calls == 0


def run() -> None:
    check_syntax_and_ast()
    check_all_four_sequences()
    check_interlock_timeout_conflicts_and_emergency()


if __name__ == "__main__":
    run()
