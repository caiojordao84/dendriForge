#!/usr/bin/env python3
"""Host deterministic oracle for MPY-009 (I2C 2x16 Instrumentation LCD)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-009"
CORE_SRC = CASE_DIR / "lcd_core.py"
BOARD_SRC = CASE_DIR / "mpy-009-lcd-i2c.py"


def check_syntax_and_ast() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    board_text = BOARD_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        board_tree = ast.parse(board_text, filename=str(BOARD_SRC))
        compile(board_tree, str(BOARD_SRC), "exec")

    slices = [n for n in ast.walk(core_tree) if isinstance(n, ast.Slice)]
    assert slices, "Expected string slicing in lcd_core.py"
    assert '"VOLTAGE" "  mV"' in core_text
    assert "\\t" in core_text and "\\r" in core_text and "\\n" in core_text and "\\x20" in core_text
    assert ".writeto(" in board_text


def check_core_formatting_and_truncation() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import lcd_core as lc
    finally:
        sys.path.pop(0)

    assert lc.HEADER_VOLTAGE == "VOLTAGE  mV"
    assert lc.HEADER_CURRENT == "CURRENT  mA"
    assert lc.READOUT_SAMPLE == "CH1=1234 CH2=567"

    # Left / Center / Right alignment & 16-col truncation
    assert lc.format_aligned_line("VOLT", lc.ALIGN_LEFT) == "VOLT            "
    assert lc.format_aligned_line("VOLTAGE  mV", lc.ALIGN_CENTER) == "  VOLTAGE  mV   "
    assert lc.format_aligned_line("CH1=99", lc.ALIGN_RIGHT) == "          CH1=99"
    assert lc.fit_text("ABCDEFGHIJKLMNOPQRST", 16) == "ABCDEFGHIJKLMNOP"
    assert len(lc.fit_text("ABC", 16)) == 16
    assert lc.sanitize_lcd_text("A\tB\rC\nD\\E") == "A B C D E"
    assert lc.sanitize_lcd_text("café\x00") == "caf??"

    # Cursor wrap from row 0 col 15 -> row 1 col 0
    ctrl = lc.LcdController(0)
    ctrl.init_packets(0)
    ctrl.set_cursor(12, 0)
    pkts = ctrl.write_packets("ABCDEF")  # truncated to capacity 4 ("ABCD")
    assert len(pkts) == 5
    assert pkts[0] == bytes((0x08, 0x8C))
    assert ctrl.lines[0] == "            ABCD"
    assert (ctrl.col, ctrl.row) == (0, 1)


def check_i2c_sequence_and_toggle() -> None:
    import lcd_core as lc

    start = TICKS_MAX - 200
    sim = SimEnvironment(start_ms=start)
    mod = sim.load_module(BOARD_SRC, "mpy_009")
    mod.setup()

    assert sim.i2c_config == (0, 100_000, mod.PIN_SCL, mod.PIN_SDA, {})
    ctrl = mod.get_controller()
    assert ctrl.lines == ["  VOLTAGE  mV   ", "CH1=1234 CH2=567"]

    def decode(records):
        decoded = []
        for _, address, pkt, stop in records:
            assert address == 0x27 and stop and len(pkt) == 6
            high, high_en, high_off, low, low_en, low_off = pkt
            assert high == high_off and low == low_off
            assert high ^ high_en == low ^ low_en == 0x04
            assert high & 0x0F == low & 0x0F in (0x08, 0x09)
            decoded.append((high & 1, (high & 0xF0) | (low >> 4)))
        return decoded

    assert [pkt for _, _, pkt, _ in sim.i2c_transfers[:4]] == [
        b"\x38\x3c\x38", b"\x38\x3c\x38", b"\x38\x3c\x38", b"\x28\x2c\x28",
    ]
    expected = [(0, cmd) for cmd in (0x28, 0x08, 0x01, 0x06, 0x0C, 0x80)]
    expected += [(1, code) for code in b"  VOLTAGE  mV   "]
    expected += [(0, 0xC0)] + [(1, code) for code in b"CH1=1234 CH2=567"]
    assert decode(sim.i2c_transfers[4:]) == expected
    assert sim.sleep_calls == 6  # Power-up, four settle intervals, and clear.

    sim.i2c_transfers.clear()
    mod.clear()
    assert decode(sim.i2c_transfers) == [(0, 0x01)]
    sleeps_before_loop = sim.sleep_calls
    mod.write_line(0, "0123456789ABCDEFXYZ", lc.ALIGN_LEFT)
    assert ctrl.lines[0] == "0123456789ABCDEF"
    assert (ctrl.col, ctrl.row) == (0, 1)

    # No toggle at +999 ms, toggles at +1000 ms across 30-bit rollover
    sim.advance_ms(999)
    assert mod.loop() is False
    sim.advance_ms(1)
    assert mod.loop() is True
    assert ctrl.lines[0] == "  CURRENT  mA   "
    assert ctrl.lines[1] == "CH1=1234 CH2=567"
    assert sim.sleep_calls == sleeps_before_loop


def run() -> None:
    check_syntax_and_ast()
    check_core_formatting_and_truncation()
    check_i2c_sequence_and_toggle()


if __name__ == "__main__":
    run()
