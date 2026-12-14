#!/usr/bin/env python3
"""Host deterministic oracle for MPY-017 (Grain Silo Level Control & Sensor Faults)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, SimPin


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-017"
CORE_SRC = CASE_DIR / "silo_core.py"
BOARD_SRC = CASE_DIR / "mpy-017-silo-level-control.py"


def check_syntax_annotations_and_defaults() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    board_text = BOARD_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        compile(ast.parse(board_text, filename=str(BOARD_SRC)), str(BOARD_SRC), "exec")

    top_funcs = {n.name: n for n in core_tree.body if isinstance(n, ast.FunctionDef)}
    for name in ("detect_sensor_fault", "compute_silo_outputs", "step_silo"):
        fn = top_funcs[name]
        assert fn.returns is not None, f"{name} missing return annotation"
        assert all(arg.annotation is not None for arg in fn.args.args), f"{name} missing param annotation"

    step_fn = top_funcs["step_silo"]
    defaults = [ast.literal_eval(d) for d in step_fn.args.defaults]
    assert defaults == [False, False, True], defaults


def check_truth_table_and_default_args() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import silo_core as sc
    finally:
        sys.path.pop(0)

    # All 8 physical sensor combinations
    valid = {
        (False, False, False),
        (True, False, False),
        (True, True, False),
        (True, True, True),
    }
    for low in (False, True):
        for high in (False, True):
            for crit in (False, True):
                expected_fault = (low, high, crit) not in valid
                assert sc.detect_sensor_fault(low, high, crit) is expected_fault, (low, high, crit)

    # Call module-level step_silo using default arguments
    sc.reset_default_silo()
    assert sc.step_silo(False, False, False) == (sc.STATE_FILLING, True, False, False, False)
    assert sc.step_silo(True, False, False) == (sc.STATE_FILLING, True, False, False, False)
    assert sc.step_silo(True, True, False) == (sc.STATE_IDLE, False, False, False, False)


def assert_never_feed_and_purge_simultaneously(sim: SimEnvironment, mod) -> None:
    levels = {mod.PIN_FEED_CONVEYOR: 0, mod.PIN_PURGE_GATE: 0}
    for idx, (t_ms, pid, lvl) in enumerate(sim.pin_events):
        if pid in levels:
            levels[pid] = lvl
            assert not (levels[mod.PIN_FEED_CONVEYOR] and levels[mod.PIN_PURGE_GATE]), (idx, t_ms, levels)


def check_hysteresis_purge_mute_and_latched_faults() -> None:
    import silo_core as sc

    sim = SimEnvironment(start_ms=0)
    mod = sim.load_module(BOARD_SRC, "mpy_017")
    mod.setup()

    assert sim.get_pin_mode(mod.PIN_L_LOW) == SimPin.IN
    assert sim.get_pin_mode(mod.PIN_FEED_CONVEYOR) == SimPin.OUT

    def step(
        low: bool,
        high: bool,
        crit: bool,
        *,
        mute: bool = False,
        reset: bool = False,
        enable_purge: bool = True,
    ):
        sim.set_input_pin(mod.PIN_L_LOW, 0 if low else 1)
        sim.set_input_pin(mod.PIN_L_HIGH, 0 if high else 1)
        sim.set_input_pin(mod.PIN_L_CRIT, 0 if crit else 1)
        sim.set_input_pin(mod.PIN_MUTE_PB, 0 if mute else 1)
        sim.set_input_pin(mod.PIN_RESET_PB, 0 if reset else 1)
        return mod.loop(enable_purge=enable_purge)

    # 1. Hysteresis band retention (FILLING vs IDLE)
    assert step(False, False, False) == (sc.STATE_FILLING, True, False, False, False)
    assert sim.get_pin(mod.PIN_FEED_CONVEYOR) == 1
    assert step(True, False, False) == (sc.STATE_FILLING, True, False, False, False)
    assert step(True, True, False) == (sc.STATE_IDLE, False, False, False, False)
    assert sim.get_pin(mod.PIN_FEED_CONVEYOR) == 0
    assert step(True, False, False) == (sc.STATE_IDLE, False, False, False, False)

    # 2. SAFETY_PURGE triggers on L_CRIT and stays active until below L_HIGH
    assert step(True, True, True) == (sc.STATE_SAFETY_PURGE, False, True, True, True)
    assert (sim.get_pin(mod.PIN_PURGE_GATE), sim.get_pin(mod.PIN_ALARM_HORN), sim.get_pin(mod.PIN_ALARM_LIGHT)) == (1, 1, 1)

    # Mute_PB silences horn while keeping light ON and purge open
    assert step(True, True, True, mute=True) == (sc.STATE_SAFETY_PURGE, False, True, False, True)
    assert step(True, True, False, mute=False) == (sc.STATE_SAFETY_PURGE, False, True, False, True)

    # Drops below L_HIGH -> returns to IDLE & clears mute state
    assert step(True, False, False) == (sc.STATE_IDLE, False, False, False, False)

    # Next L_CRIT sounds horn again (mute did not stick!)
    assert step(True, True, True) == (sc.STATE_SAFETY_PURGE, False, True, True, True)

    # 3. Contradictory buoy overrides SAFETY_PURGE immediately & cuts Purge_Gate
    assert step(False, True, False) == (sc.STATE_SENSOR_FAULT, False, False, True, True)
    assert (sim.get_pin(mod.PIN_FEED_CONVEYOR), sim.get_pin(mod.PIN_PURGE_GATE)) == (0, 0)

    # Valid sensors without Reset_PB keep SENSOR_FAULT latched; Mute_PB still silences horn
    assert step(True, False, False) == (sc.STATE_SENSOR_FAULT, False, False, True, True)
    assert step(True, False, False, mute=True) == (sc.STATE_SENSOR_FAULT, False, False, False, True)

    # Reset_PB while sensors STILL contradictory cannot clear fault (mute stays for active fault)
    assert step(True, False, True, reset=True) == (sc.STATE_SENSOR_FAULT, False, False, False, True)

    # Reset_PB with valid sensors clears SENSOR_FAULT -> IDLE, and future fault re-sounds horn
    assert step(True, False, False, reset=True) == (sc.STATE_IDLE, False, False, False, False)
    assert step(False, True, False) == (sc.STATE_SENSOR_FAULT, False, False, True, True)
    assert step(True, False, False, reset=True) == (sc.STATE_IDLE, False, False, False, False)

    # Default parameter override: enable_purge=False keeps Purge_Gate closed while raising critical alarm
    assert step(True, True, True, enable_purge=False) == (sc.STATE_IDLE, False, False, True, True)

    assert_never_feed_and_purge_simultaneously(sim, mod)
    assert sim.sleep_calls == 0


def run() -> None:
    check_syntax_annotations_and_defaults()
    check_truth_table_and_default_args()
    check_hysteresis_purge_mute_and_latched_faults()


if __name__ == "__main__":
    run()
