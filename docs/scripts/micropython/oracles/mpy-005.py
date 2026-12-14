#!/usr/bin/env python3
"""Host deterministic oracle for MPY-005 (Button Debounce & uint16 Inspection Counter)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, SimPin, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-005"
CORE_SRC = CASE_DIR / "debounce_core.py"
BOARD_SRC = CASE_DIR / "mpy-005-button-debounce.py"


def check_ast_contracts() -> None:
    aug_ops = set()
    for path in (CORE_SRC, BOARD_SRC):
        text = path.read_text(encoding="utf-8")
        with warnings.catch_warnings():
            warnings.simplefilter("error", SyntaxWarning)
            tree = ast.parse(text, filename=str(path))
            compile(tree, str(path), "exec")

        for node in ast.walk(tree):
            assert not isinstance(node, ast.Global), f"Forbidden 'global' in {path.name}"
            if isinstance(node, ast.AugAssign):
                aug_ops.add(type(node.op))

    assert ast.Add in aug_ops and ast.Sub in aug_ops and ast.BitAnd in aug_ops, aug_ops
    assert "Pin.PULL_UP" in BOARD_SRC.read_text(encoding="utf-8")


def check_core_debounce_and_uint16() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import debounce_core as dc
    finally:
        sys.path.pop(0)

    btn_add = dc.ButtonState(dc.DEBOUNCE_MS, now_ms=0)
    btn_undo = dc.ButtonState(dc.DEBOUNCE_MS, now_ms=0)
    counter = dc.CounterState()

    # 1. Mechanical bounce chatter (5..30 ms) produces 0 clicks
    for t, raw in ((10, True), (18, False), (25, True), (32, False), (40, True)):
        assert not dc.debounce_update(btn_add, raw, t)

    # 2. Must be stable for full 50 ms (last change was t=40 -> 89 ms False, 90 ms True)
    assert not dc.debounce_update(btn_add, True, 89)
    assert dc.debounce_update(btn_add, True, 90)
    dc.update_counter(counter, True, False)
    assert (counter.count, counter.total_clicks, counter.undo_clicks) == (1, 1, 0)

    # 3. Long hold (5 s and even +600_000_000 ms > TICKS_HALF) emits 0 extra clicks
    assert not dc.debounce_update(btn_add, True, 5_000)
    t_long = (5_000 + 600_000_000) & dc.TICKS_MAX
    assert not dc.debounce_update(btn_add, True, t_long)

    # 4. Release chatter + stable 50 ms release arms button for 2nd click
    for t, raw in ((t_long + 10, False), (t_long + 20, True), (t_long + 30, False)):
        assert not dc.debounce_update(btn_add, raw, t & dc.TICKS_MAX)
    assert not dc.debounce_update(btn_add, False, (t_long + 79) & dc.TICKS_MAX)
    assert not dc.debounce_update(btn_add, False, (t_long + 80) & dc.TICKS_MAX)

    assert not dc.debounce_update(btn_add, True, (t_long + 90) & dc.TICKS_MAX)
    assert dc.debounce_update(btn_add, True, (t_long + 140) & dc.TICKS_MAX)
    dc.update_counter(counter, True, False)
    assert counter.count == 2 and counter.total_clicks == 2

    # 5. UNDO underflow guard and uint16 0xFFFF mask
    dc.update_counter(counter, False, True)
    assert (counter.count, counter.undo_clicks) == (1, 1)
    dc.update_counter(counter, False, True)
    dc.update_counter(counter, False, True)
    assert counter.count == 0 and counter.undo_clicks == 3

    counter.count = 65_535
    dc.update_counter(counter, True, False)
    assert counter.count == 0  # Masked by &= 0xFFFF cleanly

    # 6. 30-bit rollover on UNDO button reference
    start = TICKS_MAX - 20
    btn_undo.reset(start)
    assert not dc.debounce_update(btn_undo, True, start)
    assert not dc.debounce_update(btn_undo, True, (start + 49) & dc.TICKS_MAX)
    assert dc.debounce_update(btn_undo, True, (start + 50) & dc.TICKS_MAX)


def check_board_adapter_rollover() -> None:
    start = TICKS_MAX - 20
    sim = SimEnvironment(start_ms=start)
    mod = sim.load_module(BOARD_SRC, "mpy_005")

    # Idle pull-up HIGH (released = 1)
    sim.set_input_pin(mod.PIN_ADD, 1)
    sim.set_input_pin(mod.PIN_UNDO, 1)
    mod.setup()

    assert sim.get_pin_mode(mod.PIN_ADD) == SimPin.IN
    assert sim.get_pin_mode(mod.PIN_UNDO) == SimPin.IN

    # Bounce storm on ADD (ACTIVE-LOW -> 0 = pressed, 1 = released)
    for dt, lvl in ((5, 0), (12, 1), (18, 0)):
        sim.advance_ms(dt - (sim.now_ms - start))
        sim.set_input_pin(mod.PIN_ADD, lvl)
        assert mod.loop() == (False, False, 0)

    # Hold stable LOW across 30-bit rollover (changed at dt=18 -> triggers at dt=68)
    sim.advance_ms(49)  # dt = 67
    assert mod.loop() == (False, False, 0)
    sim.advance_ms(1)   # dt = 68 -> confirmed 1st click!
    assert mod.loop() == (True, False, 1)

    # Holding LOW generates no further clicks
    sim.advance_ms(500)
    assert mod.loop() == (False, False, 1)

    # Stable release + 2nd clean click
    sim.set_input_pin(mod.PIN_ADD, 1)
    assert mod.loop() == (False, False, 1)
    sim.advance_ms(50)
    assert mod.loop() == (False, False, 1)

    sim.set_input_pin(mod.PIN_ADD, 0)
    assert mod.loop() == (False, False, 1)
    sim.advance_ms(50)
    assert mod.loop() == (True, False, 2)
    sim.set_input_pin(mod.PIN_ADD, 1)
    sim.advance_ms(50)
    mod.loop()

    # UNDO bounce + clean press decrements 2 -> 1, then 1 -> 0, then stays at 0
    for expected_cnt in (1, 0, 0):
        sim.set_input_pin(mod.PIN_UNDO, 0)
        sim.advance_ms(10)
        mod.loop()
        sim.set_input_pin(mod.PIN_UNDO, 1)
        sim.advance_ms(8)
        mod.loop()
        sim.set_input_pin(mod.PIN_UNDO, 0)
        mod.loop()
        sim.advance_ms(50)
        add_c, undo_c, cnt = mod.loop()
        assert (add_c, undo_c, cnt) == (False, True, expected_cnt)
        sim.set_input_pin(mod.PIN_UNDO, 1)
        mod.loop()
        sim.advance_ms(50)
        mod.loop()

    assert mod.get_state() == (0, 2, 3)
    assert sim.sleep_calls == 0


def main() -> None:
    check_ast_contracts()
    check_core_debounce_and_uint16()
    check_board_adapter_rollover()


if __name__ == "__main__":
    main()
