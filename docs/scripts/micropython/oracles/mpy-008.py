#!/usr/bin/env python3
"""Host deterministic oracle for MPY-008 (SPI 8x8 LED Matrix & Bit Compression)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, SimPin, SimSPI, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-008"
CORE_SRC = CASE_DIR / "led_matrix_core.py"
BOARD_SRC = CASE_DIR / "mpy-008-spi-led-matrix.py"

EXPECTED_GLYPHS_HEX = (
    "3c 66 6e 76 66 66 3c 00",
    "18 38 18 18 18 18 7e 00",
    "3c 66 06 1c 30 60 7e 00",
    "3c 66 06 1c 06 66 3c 00",
    "0c 1c 3c 6c 7e 0c 0c 00",
    "7e 60 7c 06 06 66 3c 00",
    "3c 60 7c 66 66 66 3c 00",
    "7e 06 0c 18 30 30 30 00",
    "3c 66 66 3c 66 66 3c 00",
    "3c 66 66 3e 06 0c 38 00",
)


def check_syntax_and_ast() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    board_text = BOARD_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        board_tree = ast.parse(board_text, filename=str(BOARD_SRC))
        compile(board_tree, str(BOARD_SRC), "exec")

    compress_fn = next(
        n for n in core_tree.body if isinstance(n, ast.FunctionDef) and n.name == "compress_row"
    )
    aug_ops = {type(n.op) for n in ast.walk(compress_fn) if isinstance(n, ast.AugAssign)}
    assert ast.LShift in aug_ops and ast.BitOr in aug_ops, aug_ops
    assert "bytearray(" in core_text and "bytes(" in core_text
    assert ".write(" in board_text


def check_core_compression_and_glyphs() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import led_matrix_core as lmc
    finally:
        sys.path.pop(0)

    assert lmc.compress_row((1, 0, 1, 0, 0, 1, 0, 1)) == 0xA5
    assert lmc.compress_row((0, 0, 1, 1, 1, 1, 0, 0)) == 0x3C

    try:
        lmc.compress_row((1, 0, 1))
    except ValueError:
        pass
    else:
        raise AssertionError("compress_row must reject non-8-bit rows")

    assert len(lmc.FONT_GLYPHS) == 10
    for d in range(10):
        assert isinstance(lmc.FONT_GLYPHS[d], bytes)
        assert lmc.FONT_GLYPHS[d] == bytes.fromhex(EXPECTED_GLYPHS_HEX[d]), d


def check_spi_bus_cadence_and_all_digits() -> None:
    start = TICKS_MAX - 30
    sim = SimEnvironment(start_ms=start)
    mod = sim.load_module(BOARD_SRC, "mpy_008")
    mod.setup(initial_digit=0)

    # Verify SPI config (Mode 0, 1 MHz, MSB) and initial CS HIGH before transfers
    assert sim.get_pin_mode(mod.PIN_CS) == SimPin.OUT
    assert sim.pin_events[0] == (start, mod.PIN_CS, 1)
    assert sim.spi_config is not None
    spi_id, baud, pol, pha, bits, firstbit, _kw = sim.spi_config
    assert (spi_id, baud, pol, pha, bits, firstbit) == (0, 1_000_000, 0, 0, 8, SimSPI.MSB)

    # Verify 5 exact MAX7219 init pairs with CS LOW during each spi.write
    assert len(sim.spi_transfers) == 5
    expected_init = [
        bytes((0x0F, 0x00)),
        bytes((0x09, 0x00)),
        bytes((0x0B, 0x07)),
        bytes((0x0A, 0x04)),
        bytes((0x0C, 0x01)),
    ]
    for (t_ms, pkt, pins), exp in zip(sim.spi_transfers, expected_init):
        assert pkt == exp and pins[mod.PIN_CS] == 0, (t_ms, pkt, pins)
    assert sim.get_pin(mod.PIN_CS) == 1

    ctrl = mod.get_controller()
    fb_id = id(ctrl.fb)
    tx_id = id(ctrl.tx_buf)

    # Verify zero SPI traffic for 99 ms across 30-bit wrap-around
    for _ in range(99):
        sim.advance_ms(1)
        assert not mod.loop()
    assert len(sim.spi_transfers) == 5

    # Cycle through all 10 digits 0..9 and verify exact [row, mask] packets at 100 ms cadence
    for digit in range(10):
        if digit > 0:
            assert mod.set_digit(digit)
        sim.advance_ms(1 if digit == 0 else 100)
        prev_len = len(sim.spi_transfers)
        assert mod.loop()
        batch = sim.spi_transfers[prev_len:]
        assert len(batch) == 8
        expected_glyph = bytes.fromhex(EXPECTED_GLYPHS_HEX[digit])
        for row_idx, (t_ms, pkt, pins) in enumerate(batch):
            assert pins[mod.PIN_CS] == 0, (digit, row_idx, t_ms)
            assert pkt == bytes((0x01 + row_idx, expected_glyph[row_idx])), (digit, row_idx, pkt)
        assert sim.get_pin(mod.PIN_CS) == 1

    # Invalid digits (-1, 10) must be rejected without modifying framebuffer (still digit 9)
    assert not mod.set_digit(-1)
    assert not mod.set_digit(10)
    assert ctrl.digit == 9
    assert bytes(ctrl.fb) == bytes.fromhex(EXPECTED_GLYPHS_HEX[9])

    # Zero reallocation of bytearray buffers and zero blocking sleeps
    assert id(ctrl.fb) == fb_id and id(ctrl.tx_buf) == tx_id
    assert sim.sleep_calls == 0


def main() -> None:
    check_syntax_and_ast()
    check_core_compression_and_glyphs()
    check_spi_bus_cadence_and_all_digits()


if __name__ == "__main__":
    main()
