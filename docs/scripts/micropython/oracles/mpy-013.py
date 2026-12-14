#!/usr/bin/env python3
"""Host deterministic oracle for MPY-013 (Greenhouse Irrigation by RTC & Priorities)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-013"
CORE_SRC = CASE_DIR / "greenhouse_core.py"
BOARD_SRC = CASE_DIR / "mpy-013-greenhouse-irrigation.py"


def check_syntax_and_ast() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    board_text = BOARD_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        compile(ast.parse(board_text, filename=str(BOARD_SRC)), str(BOARD_SRC), "exec")

    fors = [n for n in ast.walk(core_tree) if isinstance(n, ast.For)]
    whiles = [n for n in ast.walk(core_tree) if isinstance(n, ast.While)]
    breaks = [n for n in ast.walk(core_tree) if isinstance(n, ast.Break)]
    continues = [n for n in ast.walk(core_tree) if isinstance(n, ast.Continue)]
    assert fors and whiles and breaks and continues, (fors, whiles, breaks, continues)


def check_all_ten_greenhouse_scenarios() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import greenhouse_core as gc
    finally:
        sys.path.pop(0)

    sim = SimEnvironment(start_ms=0)
    mod = sim.load_module(BOARD_SRC, "mpy_013")
    mod.setup()
    ctrl = mod.get_controller()

    def set_inputs(
        *,
        month: int,
        day: int,
        hour: int,
        minute: int,
        emergency_ok: bool = True,
        tank_low: bool = False,
        cancel_pb: bool = False,
        rain: bool = False,
        frost: bool = False,
        maint: tuple = (False, False, False, False),
    ):
        sim.set_rtc_datetime(2026, month, day, hour, minute)
        sim.set_input_pin(mod.PIN_EMERGENCY, 0 if emergency_ok else 1)  # NF
        sim.set_input_pin(mod.PIN_TANK_LOW, 0 if tank_low else 1)
        sim.set_input_pin(mod.PIN_CANCEL_PB, 0 if cancel_pb else 1)
        sim.set_input_pin(mod.PIN_RAIN, 0 if rain else 1)
        sim.set_input_pin(mod.PIN_FROST, 0 if frost else 1)
        for p, m in zip(mod.MAINT_PIN_NUMS, maint):
            sim.set_input_pin(p, 0 if m else 1)
        return mod.loop()

    def hw_valves():
        return tuple(sim.get_pin(p) for p in mod.ZONE_VALVE_PIN_NUMS)

    # 1. Outside window (Spring 06:20, window starts at 06:30)
    pump, valves, alarm, blocked, end_ts = set_inputs(month=4, day=10, hour=6, minute=20)
    assert pump is False and valves == (False, False, False, False) and not alarm and not blocked
    assert end_ts == (4, 10, 7, 50)
    assert sim.get_pin(mod.PIN_MAIN_PUMP) == 0 and hw_valves() == (0, 0, 0, 0)

    # 2. Nominal zone progression in Spring (20 min/zone: 06:30..07:50)
    for slot_idx, (hr, mn) in enumerate(((6, 35), (6, 55), (7, 15), (7, 35))):
        sim.pin_events.clear()
        pump, valves, alarm, blocked, _ts = set_inputs(month=4, day=10, hour=hr, minute=mn)
        expected = tuple(i == slot_idx for i in range(4))
        assert pump is True and valves == expected and not alarm and not blocked, slot_idx
        assert sim.get_pin(mod.PIN_MAIN_PUMP) == 1
        assert hw_valves() == tuple(1 if v else 0 for v in expected)
        if slot_idx > 0:
            outgoing = mod.ZONE_VALVE_PIN_NUMS[slot_idx - 1]
            incoming = mod.ZONE_VALVE_PIN_NUMS[slot_idx]
            watched = {mod.PIN_MAIN_PUMP, outgoing, incoming}
            events = [(pin, level) for _, pin, level in sim.pin_events if pin in watched]
            assert events == [(mod.PIN_MAIN_PUMP, 0), (outgoing, 0), (incoming, 1), (mod.PIN_MAIN_PUMP, 1)]

    # 3. Summer midnight wrap (23:40..00:40, 15 min/zone)
    pump, valves, _a, _b, end_ts = set_inputs(month=7, day=15, hour=23, minute=50)
    assert ctrl.in_window is True and ctrl.slot_index == 0 and valves == (True, False, False, False)
    assert end_ts == (7, 16, 0, 40)
    # After midnight at 00:20 -> slot 2 (40 min elapsed / 15 = 2), end day stays 16
    pump, valves, _a, _b, end_ts = set_inputs(month=7, day=16, hour=0, minute=20)
    assert ctrl.in_window is True and ctrl.slot_index == 2 and valves == (False, False, True, False)
    assert end_ts == (7, 16, 0, 40)

    # 4. Month-end wrap (Jun 30 -> Jul 1, Jul 31 -> Aug 1) + year-end wrap (Dec 31 -> Jan 1)
    _p, _v, _a, _b, end_jun = set_inputs(month=6, day=30, hour=23, minute=45)
    assert end_jun == (7, 1, 0, 40)
    _p, _v, _a, _b, end_jul = set_inputs(month=7, day=31, hour=23, minute=45)
    assert end_jul == (8, 1, 0, 40)
    ctrl_wrap = gc.GreenhouseController()
    ctrl_wrap.start_min = 23 * 60 + 40
    ctrl_wrap.zone_duration = 15
    ctrl_wrap.month_days = gc.days_in_month(12)
    ctrl_wrap.compute_window(23, 45)
    assert ctrl_wrap.compute_end_timestamp(12, 31) == (1, 1, 0, 40)

    # A summer window remains the same window on September 1.
    pump, valves, _, _, end_ts = set_inputs(month=8, day=31, hour=23, minute=50)
    assert pump and valves == (True, False, False, False) and end_ts == (9, 1, 0, 40)
    pump, valves, _, _, end_ts = set_inputs(month=9, day=1, hour=0, minute=25)
    assert pump and valves == (False, False, False, True) and end_ts == (9, 1, 0, 40)
    assert not set_inputs(month=9, day=1, hour=0, minute=40)[0]

    # 5. P4: Individual zone maintenance (skip only zone under maintenance)
    pump, valves, alarm, blocked, _ = set_inputs(
        month=4, day=10, hour=6, minute=35, maint=(True, False, False, False)
    )
    assert pump is False and valves == (False, False, False, False) and not alarm and not blocked
    pump, valves, alarm, blocked, _ = set_inputs(
        month=4, day=10, hour=6, minute=55, maint=(True, False, False, False)
    )
    assert pump is True and valves == (False, True, False, False)

    # 6. P3b: Rain skips outdoor zones 2 & 3 only, indoor zones 0 & 1 still water
    pump, valves, alarm, blocked, _ = set_inputs(month=4, day=10, hour=6, minute=35, rain=True)
    assert pump is True and valves == (True, False, False, False) and blocked is True and not alarm
    pump, valves, alarm, blocked, _ = set_inputs(month=4, day=10, hour=7, minute=15, rain=True)
    assert pump is False and valves == (False, False, False, False) and blocked is True and not alarm

    # 7. P3a: Frost aborts all zones (indoor included)
    pump, valves, alarm, blocked, _ = set_inputs(month=4, day=10, hour=6, minute=35, frost=True)
    assert pump is False and valves == (False, False, False, False) and blocked is True and not alarm

    # 8. P2: Manual cancel latches inside window, resets outside window
    pump, valves, alarm, blocked, _ = set_inputs(month=4, day=10, hour=6, minute=35, cancel_pb=True)
    assert pump is False and ctrl.window_cancelled is True and blocked is True
    pump, valves, alarm, blocked, _ = set_inputs(month=4, day=10, hour=6, minute=55, cancel_pb=False)
    assert pump is False and ctrl.window_cancelled is True and blocked is True
    # Leaves window -> cancellation latch clears automatically
    set_inputs(month=4, day=10, hour=8, minute=0, cancel_pb=False)
    assert ctrl.window_cancelled is False

    set_inputs(month=4, day=10, hour=6, minute=35, cancel_pb=True)
    pump, valves, _, _, _ = set_inputs(month=4, day=11, hour=6, minute=35)
    assert pump and valves[0] and not ctrl.window_cancelled

    # 9. P1: Critical fault (Emergency Stop & Tank Low) sets Alarm_Light, clears Blocked_Light
    pump, valves, alarm, blocked, _ = set_inputs(month=4, day=10, hour=6, minute=35, emergency_ok=False)
    assert pump is False and alarm is True and blocked is False
    pump, valves, alarm, blocked, _ = set_inputs(month=4, day=10, hour=6, minute=35, tank_low=True)
    assert pump is False and alarm is True and blocked is False

    # 10. Combined hierarchy (P1 beats P2/P3/P4: alarm=True, blocked=False)
    pump, valves, alarm, blocked, _ = set_inputs(
        month=4,
        day=10,
        hour=6,
        minute=35,
        emergency_ok=False,
        cancel_pb=True,
        frost=True,
        rain=True,
        maint=(True, True, True, True),
    )
    assert pump is False and alarm is True and blocked is False
    assert sim.sleep_calls == 0


def run() -> None:
    check_syntax_and_ast()
    check_all_ten_greenhouse_scenarios()


if __name__ == "__main__":
    run()
