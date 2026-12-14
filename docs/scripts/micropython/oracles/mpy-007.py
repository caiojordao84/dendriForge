#!/usr/bin/env python3
"""Host deterministic oracle for MPY-007 (Two-Road Traffic Light & Pedestrian Logic)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, SimPin, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-007"
CORE_SRC = CASE_DIR / "traffic_core.py"
BOARD_SRC = CASE_DIR / "mpy-007-traffic-light-pedestrian.py"


def check_syntax_and_ast() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    board_text = BOARD_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        board_tree = ast.parse(board_text, filename=str(BOARD_SRC))
        compile(board_tree, str(BOARD_SRC), "exec")

    bool_ops = {type(n.op) for n in ast.walk(core_tree) if isinstance(n, ast.BoolOp)}
    unary_ops = {type(n.op) for n in ast.walk(core_tree) if isinstance(n, ast.UnaryOp)}
    bool_consts = {
        n.value
        for n in ast.walk(core_tree)
        if isinstance(n, ast.Constant) and isinstance(n.value, bool)
    }
    chained_compares = [
        n for n in ast.walk(core_tree) if isinstance(n, ast.Compare) and len(n.ops) >= 2
    ]
    explicit_and_compares = [
        n
        for n in ast.walk(core_tree)
        if isinstance(n, ast.BoolOp)
        and isinstance(n.op, ast.And)
        and any(isinstance(v, ast.Compare) for v in n.values)
    ]

    assert ast.And in bool_ops and ast.Or in bool_ops, bool_ops
    assert ast.Not in unary_ops, unary_ops
    assert bool_consts == {True, False}, bool_consts
    assert chained_compares, "Expected chained comparison in traffic_core.py"
    assert explicit_and_compares, "Expected explicit 'and' comparison in traffic_core.py"


def check_core_logic_primitives() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import traffic_core as tc
    finally:
        sys.path.pop(0)

    # Chained comparison == explicit comparison across boundaries
    for elapsed, dur in (
        (0, 1000),
        (999, 2000),
        (1000, 2000),
        (1500, 2000),
        (1999, 2000),
        (2000, 2000),
        (2500, 2000),
    ):
        assert tc.in_shortenable_window_chained(elapsed, dur) == tc.in_shortenable_window_explicit(
            elapsed, dur
        ), (elapsed, dur)

    assert tc.scale_u16(-5, 4000) == 0
    assert tc.scale_u16(0, 4000) == 0
    assert tc.scale_u16(65535, 4000) == 4000
    assert tc.scale_u16(70000, 4000) == 4000
    assert tc.green_duration_from_adc(32768) == 3000

    # Short-circuit prevents ZeroDivisionError when duration_ms == 0
    assert tc.modulated_on(0, 0, 0) is True
    assert tc.modulated_on(5, 0, 0) is False
    assert [tc.modulated_on(2, 1000, t) for t in (0, 249, 250, 499, 500, 749, 750)] == [
        True,
        True,
        False,
        False,
        True,
        True,
        False,
    ]

    # Safety conflict matrix
    assert tc.has_conflict(tc.M_ALL_RED) is False
    assert tc.has_conflict(tc.M_R1_GREEN | tc.M_PED2_GREEN) is False
    assert tc.has_conflict(tc.M_R2_GREEN | tc.M_PED1_GREEN) is False
    assert tc.has_conflict(tc.M_R1_GREEN | tc.M_R2_GREEN) is True
    assert tc.has_conflict(tc.M_R1_YELLOW | tc.M_R2_RED | tc.M_R2_GREEN) is True
    assert tc.has_conflict(tc.M_PED1_GREEN | tc.M_PED2_GREEN) is True
    assert tc.has_conflict(tc.M_R1_GREEN | tc.M_PED1_GREEN) is True
    assert tc.has_conflict(tc.M_R2_YELLOW | tc.M_PED2_GREEN) is True


def assert_no_conflict_in_pin_events(sim: SimEnvironment, led_pin_nums: tuple, has_conflict_fn) -> None:
    """Replays every single GPIO write sequentially to enforce break-before-make."""
    pin_to_bit = {pin_id: idx for idx, pin_id in enumerate(led_pin_nums)}
    mask = 0
    for idx, (t_ms, pin_id, lvl) in enumerate(sim.pin_events):
        bit = pin_to_bit.get(pin_id)
        if bit is None:
            continue
        if lvl:
            mask |= 1 << bit
        else:
            mask &= ~(1 << bit)
        assert not has_conflict_fn(mask), (
            f"Conflicting LED mask {mask:#05x} at event #{idx} (t={t_ms} ms, pin={pin_id}={lvl})"
        )


def _setup_nominal_adc(sim: SimEnvironment, mod, green_raw=32768, yellow_raw=0, buzzer_raw=0) -> None:
    sim.set_adc_u16(mod.PIN_ADC_GREEN, green_raw)
    sim.set_adc_u16(mod.PIN_ADC_YELLOW, yellow_raw)
    sim.set_adc_u16(mod.PIN_ADC_BUZZER, buzzer_raw)


def _step_until(sim: SimEnvironment, mod, target_ms: int, step_ms: int = 10) -> tuple:
    res = None
    while sim.now_ms < target_ms:
        dt = min(step_ms, target_ms - sim.now_ms)
        sim.advance_ms(dt)
        res = mod.loop()
    return res if res is not None else mod.loop()


def check_nominal_cycle() -> None:
    import traffic_core as tc

    sim = SimEnvironment(start_ms=0)
    mod = sim.load_module(BOARD_SRC, "mpy_007_nom")
    _setup_nominal_adc(sim, mod, green_raw=32768, yellow_raw=0, buzzer_raw=0)

    mask, buzzer, fault = mod.setup()
    ctrl = mod.get_controller()
    assert not fault and buzzer == tc.CROSS_NONE
    assert mask == tc.M_ALL_RED
    assert ctrl.phase == tc.PHASE_ALL_RED_TO_R1

    assert sim.get_pin_mode(mod.PIN_BTN_PED1) == SimPin.IN
    assert sim.get_pin_mode(mod.PIN_BTN_PED2) == SimPin.IN

    # Still all-red at 249 ms, enters R1Green at 250 ms
    _step_until(sim, mod, 249, step_ms=1)
    assert ctrl.phase == tc.PHASE_ALL_RED_TO_R1
    sim.advance_ms(1)
    mask, buzzer, _ = mod.loop()
    assert ctrl.phase == tc.PHASE_R1_GREEN
    assert mask == (tc.M_R1_GREEN | tc.M_R2_RED | tc.M_PED1_RED | tc.M_PED2_RED)
    assert buzzer == tc.CROSS_NONE

    # Yellow after 3000 ms (at t = 3250), lasts green // 2 = 1500 ms (until 4750)
    _step_until(sim, mod, 3249, step_ms=250)
    assert ctrl.phase == tc.PHASE_R1_GREEN
    sim.advance_ms(1)
    mask, _, _ = mod.loop()
    assert ctrl.phase == tc.PHASE_R1_YELLOW
    assert ctrl.phase_duration_ms == 1500
    assert mask == (tc.M_R1_YELLOW | tc.M_R2_RED | tc.M_PED1_RED | tc.M_PED2_RED)

    _step_until(sim, mod, 4750, step_ms=250)
    assert ctrl.phase == tc.PHASE_ALL_RED_TO_R2
    assert ctrl.current_mask == tc.M_ALL_RED

    _step_until(sim, mod, 5000, step_ms=50)
    assert ctrl.phase == tc.PHASE_R2_GREEN
    assert ctrl.current_mask == (tc.M_R1_RED | tc.M_R2_GREEN | tc.M_PED1_RED | tc.M_PED2_RED)

    _step_until(sim, mod, 8000, step_ms=250)
    assert ctrl.phase == tc.PHASE_R2_YELLOW
    assert ctrl.current_mask == (tc.M_R1_RED | tc.M_R2_YELLOW | tc.M_PED1_RED | tc.M_PED2_RED)

    _step_until(sim, mod, 9500, step_ms=250)
    assert ctrl.phase == tc.PHASE_ALL_RED_TO_R1
    _step_until(sim, mod, 9750, step_ms=50)
    assert ctrl.phase == tc.PHASE_R1_GREEN

    assert_no_conflict_in_pin_events(sim, mod.LED_PIN_NUMS, tc.has_conflict)
    assert sim.sleep_calls == 0


def check_pedestrian_latching_shortening_and_modulation() -> None:
    import traffic_core as tc

    sim = SimEnvironment(start_ms=0)
    mod = sim.load_module(BOARD_SRC, "mpy_007_ped")
    # green = 3000 ms, yellow_blinks = 2, buzzer_beeps = 2
    _setup_nominal_adc(sim, mod, green_raw=32768, yellow_raw=13107, buzzer_raw=13107)

    mod.setup()
    ctrl = mod.get_controller()
    _step_until(sim, mod, 250, step_ms=50)
    assert ctrl.phase == tc.PHASE_R1_GREEN  # started at t=250 ms

    # Latch Ped1 request via brief press & release at t=350..360 ms
    sim.advance_ms(100)
    sim.set_input_pin(mod.PIN_BTN_PED1, 0)
    mod.loop()
    assert ctrl.ped1_requested is True
    sim.advance_ms(10)
    sim.set_input_pin(mod.PIN_BTN_PED1, 1)
    mod.loop()
    assert ctrl.ped1_requested is True

    # Minimum green (1000 ms -> t=1250) must be respected despite request
    _step_until(sim, mod, 1249, step_ms=50)
    assert ctrl.phase == tc.PHASE_R1_GREEN
    sim.advance_ms(1)
    mod.loop()
    assert ctrl.phase == tc.PHASE_R1_YELLOW
    assert ctrl.phase_duration_ms == 1500  # yellow keeps full green_ms // 2
    assert ctrl.yellow_blinks == 2

    # Check yellow blink modulation ON/OFF inside 1500 ms yellow (half-cycle = 375 ms)
    assert (ctrl.current_mask & tc.M_R1_YELLOW) != 0
    _step_until(sim, mod, 1250 + 375, step_ms=25)
    assert (ctrl.current_mask & tc.M_R1_YELLOW) == 0
    _step_until(sim, mod, 1250 + 750, step_ms=25)
    assert (ctrl.current_mask & tc.M_R1_YELLOW) != 0

    # Advance through AllRedToR2 -> R2Green (Ped1 opens!)
    _step_until(sim, mod, 1250 + 1500 + 250, step_ms=50)
    assert ctrl.phase == tc.PHASE_R2_GREEN
    assert ctrl.active_crossing == tc.CROSS_PED1
    assert ctrl.ped1_requested is False
    assert (ctrl.current_mask & tc.M_PED1_GREEN) != 0
    assert sim.get_pwm_freq(mod.PIN_BUZZER_PED1) == 1000
    assert sim.get_pwm_duty(mod.PIN_BUZZER_PED1) == 32768
    assert sim.get_pwm_duty(mod.PIN_BUZZER_PED2) == 0

    r2_start = sim.now_ms
    # Press Ped2 while Ped1 is actively walking -> must NOT shorten R2Green at 1000 ms
    sim.advance_ms(100)
    sim.set_input_pin(mod.PIN_BTN_PED2, 0)
    mod.loop()
    sim.advance_ms(10)
    sim.set_input_pin(mod.PIN_BTN_PED2, 1)
    mod.loop()
    assert ctrl.ped2_requested is True

    # Buzzer modulation slots (count=2, duration=3000 -> slot=750 ms)
    _step_until(sim, mod, r2_start + 750, step_ms=10)
    assert sim.get_pwm_duty(mod.PIN_BUZZER_PED1) == 0
    _step_until(sim, mod, r2_start + 1050, step_ms=50)
    assert ctrl.phase == tc.PHASE_R2_GREEN  # NOT shortened because Ped1 is walking!
    _step_until(sim, mod, r2_start + 1500, step_ms=50)
    assert sim.get_pwm_duty(mod.PIN_BUZZER_PED1) == 32768

    # Finish R2Green -> R2Yellow -> AllRedToR1 -> R1Green (now Ped2 opens!)
    _step_until(sim, mod, r2_start + 3000 + 1500 + 250, step_ms=50)
    assert ctrl.phase == tc.PHASE_R1_GREEN
    assert ctrl.active_crossing == tc.CROSS_PED2
    assert ctrl.ped2_requested is False
    assert (ctrl.current_mask & tc.M_PED2_GREEN) != 0
    assert sim.get_pwm_freq(mod.PIN_BUZZER_PED2) == 1200
    assert sim.get_pwm_duty(mod.PIN_BUZZER_PED2) == 32768
    assert sim.get_pwm_duty(mod.PIN_BUZZER_PED1) == 0

    # Holding Ped2 button during Ped2's own walk must NOT re-latch a second request
    sim.set_input_pin(mod.PIN_BTN_PED2, 0)
    for _ in range(5):
        sim.advance_ms(20)
        mod.loop()
    assert ctrl.ped2_requested is False

    assert_no_conflict_in_pin_events(sim, mod.LED_PIN_NUMS, tc.has_conflict)
    assert sim.sleep_calls == 0


def check_conflict_fault_and_rollover() -> None:
    import traffic_core as tc

    # 1. Conflict latching & fault recovery only on setup()
    sim = SimEnvironment(start_ms=0)
    mod = sim.load_module(BOARD_SRC, "mpy_007_flt")
    _setup_nominal_adc(sim, mod, green_raw=32768, yellow_raw=0, buzzer_raw=0)
    mod.setup()
    _step_until(sim, mod, 250, step_ms=50)

    ctrl = mod.get_controller()
    mask, _f, _r, buzzer, fault = ctrl.inject_mask(tc.M_R1_GREEN | tc.M_R2_GREEN)
    assert fault is True and mask == tc.M_ALL_RED and buzzer == tc.CROSS_NONE
    mask, buzzer, fault = mod.loop()
    assert fault is True and mask == tc.M_ALL_RED and buzzer == tc.CROSS_NONE
    assert sim.get_pwm_duty(mod.PIN_BUZZER_PED1) == 0
    assert sim.get_pwm_duty(mod.PIN_BUZZER_PED2) == 0
    assert_no_conflict_in_pin_events(sim, mod.LED_PIN_NUMS, tc.has_conflict)

    # 2. 30-bit ticks_ms rollover across TICKS_MAX -> 0
    sim_roll = SimEnvironment(start_ms=TICKS_MAX - 100)
    mod_roll = sim_roll.load_module(BOARD_SRC, "mpy_007_roll")
    _setup_nominal_adc(sim_roll, mod_roll, green_raw=0, yellow_raw=0, buzzer_raw=0)
    mod_roll.setup()
    ctrl_r = mod_roll.get_controller()

    _step_until(sim_roll, mod_roll, (TICKS_MAX - 100) + 250, step_ms=25)
    assert ctrl_r.phase == tc.PHASE_R1_GREEN
    _step_until(sim_roll, mod_roll, (TICKS_MAX - 100) + 1250, step_ms=50)
    assert ctrl_r.phase == tc.PHASE_R1_YELLOW

    assert_no_conflict_in_pin_events(sim_roll, mod_roll.LED_PIN_NUMS, tc.has_conflict)
    assert sim_roll.sleep_calls == 0


def run() -> None:
    check_syntax_and_ast()
    check_core_logic_primitives()
    check_nominal_cycle()
    check_pedestrian_latching_shortening_and_modulation()
    check_conflict_fault_and_rollover()


if __name__ == "__main__":
    run()
