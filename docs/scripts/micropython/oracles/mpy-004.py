#!/usr/bin/env python3
"""Host deterministic oracle for MPY-004 (IEC TP/TON/TOF cyclic timers & 30-bit wrap)."""

from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, SimPin, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-004"
CORE_SRC = CASE_DIR / "timers_core.py"
BOARD_SRC = CASE_DIR / "mpy-004-paint-booth-timers.py"


def check_compile() -> None:
    for path in (CORE_SRC, BOARD_SRC):
        text = path.read_text(encoding="utf-8")
        with warnings.catch_warnings():
            warnings.simplefilter("error", SyntaxWarning)
            compile(text, str(path), "exec")


def check_tick_math_and_individual_timers() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import timers_core as tc
    finally:
        sys.path.pop(0)

    # 30-bit wrap helpers
    assert tc.TICKS_MAX == 0x3FFF_FFFF
    t0 = tc.TICKS_MAX - 1_000
    t1 = tc.ticks_add(t0, 2_500)
    assert t1 == 1_499
    assert tc.ticks_diff(t1, t0) == 2_500

    # Negative PT rejected
    try:
        tc.TON(-1)
    except ValueError:
        pass
    else:
        raise AssertionError("Negative PT must raise ValueError")

    # 1. TP (non-retriggerable, ignores IN drop, saturates ET)
    tp = tc.TP(2_000)
    assert tp.step(True, t0) and tp.Q and tp.ET == 0
    assert tp.step(False, tc.ticks_add(t0, 500)) and tp.Q and tp.ET == 500
    assert tp.step(True, tc.ticks_add(t0, 1_000)) and tp.Q and tp.ET == 1_000  # non-retriggerable
    assert tp.step(False, tc.ticks_add(t0, 1_999)) and tp.Q and tp.ET == 1_999
    assert not tp.step(False, tc.ticks_add(t0, 2_000)) and (not tp.Q) and tp.ET == 0

    # TP saturation when IN remains True well past PT and past 12.4-day TICKS_HALF
    assert tp.step(True, 100) and tp.Q
    assert not tp.step(True, 2_100) and (not tp.Q) and tp.ET == 2_000
    assert not tp.step(True, tc.ticks_add(2_100, 600_000_000)) and tp.ET == 2_000
    assert not tp.step(False, tc.ticks_add(2_100, 600_000_001)) and tp.ET == 0

    # 2. TON (cancel before PT, rise at PT, saturation past TICKS_HALF, instant drop)
    ton = tc.TON(3_000)
    assert not ton.step(True, t0) and (not ton.Q) and ton.ET == 0
    assert not ton.step(True, tc.ticks_add(t0, 2_999)) and (not ton.Q) and ton.ET == 2_999
    assert not ton.step(False, tc.ticks_add(t0, 3_000)) and (not ton.Q) and ton.ET == 0  # cancelled

    assert not ton.step(True, tc.ticks_add(t0, 3_500))
    assert not ton.step(True, tc.ticks_add(t0, 6_499)) and ton.ET == 2_999
    assert ton.step(True, tc.ticks_add(t0, 6_500)) and ton.Q and ton.ET == 3_000
    assert ton.step(True, tc.ticks_add(t0, 600_010_000)) and ton.Q and ton.ET == 3_000
    assert not ton.step(False, tc.ticks_add(t0, 600_010_010)) and (not ton.Q) and ton.ET == 0

    # 3. TOF (instant rise, cancel off-delay at 4999 ms, fall at 5000 ms, saturation)
    tof = tc.TOF(5_000)
    assert tof.step(True, 100) and tof.Q and tof.ET == 0
    assert tof.step(False, 200) and tof.Q and tof.ET == 0
    assert tof.step(False, 5_199) and tof.Q and tof.ET == 4_999
    assert tof.step(True, 5_200) and tof.Q and tof.ET == 0  # cancelled
    assert tof.step(False, t0) and tof.Q and tof.ET == 0
    assert tof.step(False, tc.ticks_add(t0, 4_999)) and tof.Q and tof.ET == 4_999
    assert not tof.step(False, tc.ticks_add(t0, 5_000)) and (not tof.Q) and tof.ET == 5_000
    assert not tof.step(False, tc.ticks_add(t0, 600_005_000)) and tc.TOF is not None and tof.ET == 5_000


def check_paint_booth_and_board_rollover() -> None:
    start = TICKS_MAX - 1_000
    sim = SimEnvironment(start_ms=start)
    mod = sim.load_module(BOARD_SRC, "mpy_004")

    # Normal E-Stop (LOW), Start released (HIGH)
    sim.set_input_pin(mod.PIN_START_CMD, 1)
    sim.set_input_pin(mod.PIN_ESTOP_NC, 0)
    mod.setup()

    assert sim.get_pin_mode(mod.PIN_WARNING_HORN) == SimPin.OUT
    assert sim.get_pin_mode(mod.PIN_SPRAY_PUMP) == SimPin.OUT
    assert sim.get_pin_mode(mod.PIN_EXHAUST_FAN) == SimPin.OUT
    assert sim.pin_events == [
        (start, mod.PIN_WARNING_HORN, 0),
        (start, mod.PIN_SPRAY_PUMP, 0),
        (start, mod.PIN_EXHAUST_FAN, 0),
    ]

    # Assert Start_Cmd at elapsed=0 (across 30-bit rollover at +1000 ms)
    sim.set_input_pin(mod.PIN_START_CMD, 0)
    assert mod.loop() == (True, False, False)  # t=+0: Horn ON immediately

    sim.advance_ms(1_999)
    assert mod.loop() == (True, False, False)
    sim.advance_ms(1)  # t=+2000 (past 2^30 wrap): Horn OFF, Pump still OFF
    assert mod.loop() == (False, False, False)

    sim.advance_ms(999)
    assert mod.loop() == (False, False, False)
    sim.advance_ms(1)  # t=+3000: Pump ON -> Fan ON immediately
    assert mod.loop() == (False, True, True)

    # Release Start_Cmd at t=+4500 -> Pump OFF, Fan stays ON for 5000 ms (until +9500)
    sim.advance_ms(1_500)
    sim.set_input_pin(mod.PIN_START_CMD, 1)
    assert mod.loop() == (False, False, True)

    sim.advance_ms(4_999)
    assert mod.loop() == (False, False, True)
    sim.advance_ms(1)  # t=+9500: Fan OFF
    assert mod.loop() == (False, False, False)

    assert sim.pin_events == [
        (start, mod.PIN_WARNING_HORN, 0),
        (start, mod.PIN_SPRAY_PUMP, 0),
        (start, mod.PIN_EXHAUST_FAN, 0),
        (start, mod.PIN_WARNING_HORN, 1),
        (start + 2_000, mod.PIN_WARNING_HORN, 0),
        (start + 3_000, mod.PIN_SPRAY_PUMP, 1),
        (start + 3_000, mod.PIN_EXHAUST_FAN, 1),
        (start + 4_500, mod.PIN_SPRAY_PUMP, 0),
        (start + 9_500, mod.PIN_EXHAUST_FAN, 0),
    ]

    # Emergency_Stop precedence test: restart cycle and break NC E-Stop while Horn & Pump active
    sim.advance_ms(500)  # t = +10_000
    sim.set_input_pin(mod.PIN_START_CMD, 0)
    assert mod.loop() == (True, False, False)  # Horn ON

    sim.advance_ms(3_500)  # +13_500: Pump ON, Fan ON, Horn OFF
    assert mod.loop() == (False, True, True)

    # Pulse Start to re-arm Horn not needed; cut E-Stop while Pump & Fan ON -> Pump cuts immediately, Fan completes 5000 ms TOF
    sim.advance_ms(200)  # +13_700
    sim.set_input_pin(mod.PIN_ESTOP_NC, 1)  # E-Stop opened
    assert mod.loop() == (False, False, True)

    # Attempting Start_Cmd while E-Stop open cannot start Horn or Pump
    sim.set_input_pin(mod.PIN_START_CMD, 1)
    sim.advance_ms(10)
    sim.set_input_pin(mod.PIN_START_CMD, 0)
    assert mod.loop() == (False, False, True)

    sim.advance_ms(4_990)  # total 5000 ms since +13_700 -> Fan OFF
    assert mod.loop() == (False, False, False)
    assert sim.sleep_calls == 0


def main() -> None:
    check_compile()
    check_tick_math_and_individual_timers()
    check_paint_booth_and_board_rollover()


if __name__ == "__main__":
    main()
