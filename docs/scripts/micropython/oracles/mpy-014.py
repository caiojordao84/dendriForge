#!/usr/bin/env python3
"""Host deterministic oracle for MPY-014 (Desk Companion, 5x5 Matrix & Deep Sleep)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, SimPin, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-014"
CORE_SRC = CASE_DIR / "companion_core.py"
BOARD_SRC = CASE_DIR / "mpy-014-desk-companion.py"


def check_syntax_and_ast() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    board_text = BOARD_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        compile(ast.parse(board_text, filename=str(BOARD_SRC)), str(BOARD_SRC), "exec")

    # Confirm nested for loops and negative indexing (-1, -2)
    nested_for = any(
        isinstance(n, ast.For) and any(isinstance(c, ast.For) for c in ast.walk(n) if c is not n)
        for n in ast.walk(core_tree)
    )
    neg_indices = {
        -n.slice.operand.value
        for n in ast.walk(core_tree)
        if isinstance(n, ast.Subscript)
        and isinstance(n.slice, ast.UnaryOp)
        and isinstance(n.slice.op, ast.USub)
        and isinstance(n.slice.operand, ast.Constant)
    }
    assert nested_for, "Expected nested for loops for 5x5 matrix iteration"
    assert {-1, -2}.issubset(neg_indices), neg_indices
    assert "list[list[int]]" in core_text and "list[str]" in core_text


def check_core_matrices_and_negative_indices() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import companion_core as cc
    finally:
        sys.path.pop(0)

    assert cc.CHECKIN_INTERVAL_MS == 3_600_000
    assert cc.WARN_TIMEOUT_MS == 30_000

    for anim in (cc.IDLE_FRAMES, cc.REACT_FRAMES, cc.WARN_FRAMES, cc.SLEEP_FRAMES):
        assert len(anim) >= 2
        for frame in anim:
            assert len(frame) == 5 and all(len(r) == 5 for r in frame)
            assert all(px in (0, 1) for r in frame for px in r)

    assert cc.count_lit_pixels(cc.FRAME_IDLE_0) == 9
    assert cc.render_frame_ascii(cc.FRAME_IDLE_0) == ".#.#.\n.#.#.\n.....\n#...#\n.###."
    assert cc.corner_status_active(cc.IDLE_FRAMES[0]) is False
    assert cc.corner_status_active(cc.SLEEP_FRAMES[0]) is True


def check_companion_lifecycle_warnings_and_unlock() -> None:
    import companion_core as cc

    start = TICKS_MAX - 100
    sim = SimEnvironment(start_ms=start)
    mod = sim.load_module(BOARD_SRC, "mpy_014")
    mod.setup()
    ctrl = mod.get_controller()

    assert sim.get_pin_mode(mod.PIN_BTN) == SimPin.IN
    assert sim.get_pin_mode(mod.PIN_BUZZER) == SimPin.OUT
    assert sim.get_pin(mod.PIN_BUZZER) == 0

    # 1. Idle cyclic animation: 0 -> 1 -> 2 -> 0 at 400 ms cadence across 30-bit rollover
    st, idx, frame, buz, wcnt = mod.loop()
    assert (st, idx, buz, wcnt) == (cc.STATE_IDLE, 0, False, 0)
    assert frame == cc.FRAME_IDLE_0

    for exp_idx in (1, 2, 0):
        sim.advance_ms(399)
        _, i_mid, _, _, _ = mod.loop()
        assert i_mid != exp_idx
        sim.advance_ms(1)
        st, i_now, _, buz, _ = mod.loop()
        assert (st, i_now, buz) == (cc.STATE_IDLE, exp_idx, False)

    # 2. Press & hold button -> REACT once (0 -> 1 at 250 ms -> IDLE at 500 ms), no re-trigger while held
    sim.set_input_pin(mod.PIN_BTN, 0)  # active LOW
    st, idx, _, buz, _ = mod.loop()
    assert (st, idx, buz) == (cc.STATE_REACT, 0, False)
    assert ctrl.last_event() == "BTN_REACT" and ctrl.previous_event() == "BOOT_IDLE"

    sim.advance_ms(250)
    st, idx, frame, buz, _ = mod.loop()
    assert (st, idx, buz) == (cc.STATE_REACT, 1, False)
    assert frame == cc.REACT_FRAMES[-1]

    sim.advance_ms(250)
    st, idx, _, buz, _ = mod.loop()
    assert (st, idx, buz) == (cc.STATE_IDLE, 0, False)
    assert ctrl.last_event() == "REACT_DONE" and ctrl.previous_event() == "BTN_REACT"

    # Holding button continuously in IDLE must NOT re-trigger REACT
    sim.advance_ms(400)
    st, idx, _, _, _ = mod.loop()
    assert (st, idx) == (cc.STATE_IDLE, 1)
    sim.set_input_pin(mod.PIN_BTN, 1)  # release button
    mod.loop()

    # 3. 1-hour check-in timeout (3_600_000 ms) -> WARN_1 -> ack with button -> REACT
    # Advance near timeout from last REACT completion (last_checkin_ms)
    elapsed_since_checkin = cc.ticks_diff_30(sim.now_ms & TICKS_MAX, ctrl.last_checkin_ms)
    sim.advance_ms(cc.CHECKIN_INTERVAL_MS - elapsed_since_checkin - 1)
    st, _, _, buz, wcnt = mod.loop()
    assert st == cc.STATE_IDLE and wcnt == 0 and buz is False

    sim.advance_ms(1)
    st, idx, frame, buz, wcnt = mod.loop()
    assert (st, idx, buz, wcnt) == (cc.STATE_WARN, 0, True, 1)
    assert sim.get_pin(mod.PIN_BUZZER) == 1
    assert ctrl.last_event() == "WARN_1"

    # Intermittent buzzer in WARN every 300 ms
    sim.advance_ms(300)
    st, idx, _, buz, _ = mod.loop()
    assert (st, idx, buz) == (cc.STATE_WARN, 1, False) and sim.get_pin(mod.PIN_BUZZER) == 0
    sim.advance_ms(300)
    st, idx, _, buz, _ = mod.loop()
    assert (st, idx, buz) == (cc.STATE_WARN, 0, True) and sim.get_pin(mod.PIN_BUZZER) == 1

    # Acknowledge WARN by button -> cancels warning & resets warning_count
    sim.set_input_pin(mod.PIN_BTN, 0)
    st, idx, _, buz, wcnt = mod.loop()
    assert (st, idx, buz, wcnt) == (cc.STATE_REACT, 0, False, 0)
    assert sim.get_pin(mod.PIN_BUZZER) == 0 and ctrl.last_event() == "WARN_ACK_REACT"
    sim.set_input_pin(mod.PIN_BTN, 1)
    sim.advance_ms(250)
    mod.loop()
    sim.advance_ms(250)
    mod.loop()
    assert ctrl.state == cc.STATE_IDLE

    # 4. Escalate 3 consecutive unacknowledged warnings -> DEEP_SLEEP
    sim.advance_ms(cc.CHECKIN_INTERVAL_MS)
    st, _, _, buz, wcnt = mod.loop()
    assert (st, wcnt, buz) == (cc.STATE_WARN, 1, True)

    sim.advance_ms(cc.WARN_TIMEOUT_MS)
    st, _, _, buz, wcnt = mod.loop()
    assert (st, wcnt, buz) == (cc.STATE_WARN, 2, True)

    sim.advance_ms(cc.WARN_TIMEOUT_MS)
    st, _, _, buz, wcnt = mod.loop()
    assert (st, wcnt, buz) == (cc.STATE_WARN, 3, True)

    sim.advance_ms(cc.WARN_TIMEOUT_MS)
    st, idx, frame, buz, wcnt = mod.loop()
    assert (st, idx, buz, wcnt) == (cc.STATE_DEEP_SLEEP, 0, False, 3)
    assert ctrl.time_paused is True
    assert cc.corner_status_active(frame) is True
    assert sim.get_pin(mod.PIN_BUZZER) == 0
    assert ctrl.last_event() == "ENTER_DEEP_SLEEP" and ctrl.previous_event() == "WARN_3"

    # 5. Deep sleep frame cadence (800 ms), button ignored, clock paused, wrong vs right password
    sim.advance_ms(800)
    sim.set_input_pin(mod.PIN_BTN, 0)
    st, idx, frame, buz, wcnt = mod.loop()
    assert (st, idx, buz, wcnt) == (cc.STATE_DEEP_SLEEP, 1, False, 3)
    sim.set_input_pin(mod.PIN_BTN, 1)

    sim.advance_ms(5_000_000)
    st, _, _, buz, wcnt = mod.loop()
    assert (st, buz, wcnt) == (cc.STATE_DEEP_SLEEP, False, 3)

    assert mod.unlock("WRONG-PASS") is False
    assert ctrl.state == cc.STATE_DEEP_SLEEP and ctrl.last_event() == "UNLOCK_FAIL"

    assert mod.unlock("TECH-2026") is True
    assert ctrl.state == cc.STATE_IDLE
    assert ctrl.warning_count == 0 and ctrl.time_paused is False
    assert ctrl.last_event() == "UNLOCK_OK" and ctrl.previous_event() == "UNLOCK_FAIL"

    # 6. Optional hardware machine.deepsleep() trigger on transition
    sim_hw = SimEnvironment(start_ms=0)
    mod_hw = sim_hw.load_module(BOARD_SRC, "mpy_014_hw")
    mod_hw.setup(checkin_interval_ms=100, warn_timeout_ms=20, enable_hw_deepsleep=True)
    sim_hw.advance_ms(100)
    mod_hw.loop()  # WARN_1
    for _ in range(3):
        sim_hw.advance_ms(20)
        mod_hw.loop()  # WARN_2 -> WARN_3 -> DEEP_SLEEP
    assert mod_hw.get_controller().state == cc.STATE_DEEP_SLEEP
    assert sim_hw.deepsleep_calls == 1
    assert sim.sleep_calls == 0 and sim_hw.sleep_calls == 0


def run() -> None:
    check_syntax_and_ast()
    check_core_matrices_and_negative_indices()
    check_companion_lifecycle_warnings_and_unlock()


if __name__ == "__main__":
    run()
