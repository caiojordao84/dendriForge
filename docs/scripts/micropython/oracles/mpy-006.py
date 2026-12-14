#!/usr/bin/env python3
"""Host deterministic oracle for MPY-006 (Multiplexed 7-Segment Display)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, SimPin, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-006"
CORE_SRC = CASE_DIR / "seven_seg_core.py"
BOARD_SRC = CASE_DIR / "mpy-006-multiplexed-7seg.py"

EXPECTED_CC = (0x3F, 0x06, 0x5B, 0x4F, 0x66, 0x6D, 0x7D, 0x07, 0x7F, 0x6F)


def check_syntax_and_bitwise_ast() -> None:
    bin_ops = set()
    un_ops = set()
    has_tuple = False
    for path in (CORE_SRC, BOARD_SRC):
        text = path.read_text(encoding="utf-8")
        with warnings.catch_warnings():
            warnings.simplefilter("error", SyntaxWarning)
            tree = ast.parse(text, filename=str(path))
            compile(tree, str(path), "exec")

        for node in ast.walk(tree):
            if isinstance(node, ast.BinOp):
                bin_ops.add(type(node.op))
            elif isinstance(node, ast.AugAssign):
                bin_ops.add(type(node.op))
            elif isinstance(node, ast.UnaryOp):
                un_ops.add(type(node.op))
            elif isinstance(node, ast.Tuple):
                has_tuple = True

    for op in (ast.LShift, ast.RShift, ast.BitAnd, ast.BitOr, ast.BitXor):
        assert op in bin_ops, f"Missing bitwise operator {op}"
    assert ast.Invert in un_ops, "Missing bitwise NOT (~)"
    assert has_tuple


def check_core_masks_and_splitting() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import seven_seg_core as ssc
    finally:
        sys.path.pop(0)

    assert len(ssc.DIGIT_MASKS) == 10
    assert ssc.clamp_value(-10) == 0
    assert ssc.clamp_value(0) == 0
    assert ssc.clamp_value(9999) == 9999
    assert ssc.clamp_value(12345) == 9999

    assert ssc.split_digits(-5) == (0, 0, 0, 0)
    assert ssc.split_digits(42) == (0, 0, 4, 2)
    assert ssc.split_digits(9876) == (9, 8, 7, 6)
    assert ssc.split_digits(15000) == (9, 9, 9, 9)

    for d in range(10):
        cc = ssc.build_segment_mask(d, show_dp=False, toggle_dp=False, common_anode=False)
        ca = ssc.build_segment_mask(d, show_dp=False, toggle_dp=False, common_anode=True)
        assert cc == EXPECTED_CC[d], (d, hex(cc))
        assert ca == ((~EXPECTED_CC[d]) & 0xFF), (d, hex(ca))

        # OR sets DP, XOR flips DP back off when both show_dp and toggle_dp are True
        dp_on = ssc.build_segment_mask(d, show_dp=True, toggle_dp=False, common_anode=False)
        assert dp_on == (EXPECTED_CC[d] | 0x80)
        dp_xor_cancel = ssc.build_segment_mask(d, show_dp=True, toggle_dp=True, common_anode=False)
        assert dp_xor_cancel == EXPECTED_CC[d]
        dp_toggle_ca = ssc.build_segment_mask(d, show_dp=False, toggle_dp=True, common_anode=True)
        assert dp_toggle_ca == ((~(EXPECTED_CC[d] ^ 0x80)) & 0xFF)

    for bad_digit in (-1, 10):
        try:
            ssc.build_segment_mask(bad_digit)
        except ValueError:
            pass
        else:
            raise AssertionError(f"Expected ValueError for digit {bad_digit}")


def assert_anti_ghosting_and_captures(
    sim: SimEnvironment,
    seg_pins: tuple,
    digit_pins: tuple,
    digit_active_high: bool,
) -> list[tuple[int, int, tuple[int, ...]]]:
    """Replay every GPIO write and return (time_ms, active_digit_idx, seg_bits_8) captures."""
    digit_on = 1 if digit_active_high else 0
    digit_off = 0 if digit_active_high else 1
    levels: dict[int, int] = {}
    captures: list[tuple[int, int, tuple[int, ...]]] = []

    for time_ms, pin, lvl in sim.pin_events:
        prev = levels.get(pin)
        levels[pin] = lvl

        # Rule 1: Whenever a segment pin is written, all initialized digits must be OFF.
        if pin in seg_pins:
            for dpin in digit_pins:
                assert levels.get(dpin, digit_off) == digit_off, (
                    f"Ghosting at t={time_ms}: seg pin {pin} written while digit {dpin} ON"
                )

        # Rule 2: Never more than 1 digit active simultaneously.
        active = [idx for idx, dpin in enumerate(digit_pins) if levels.get(dpin) == digit_on]
        assert len(active) <= 1, f"Multiple digits ON at t={time_ms}: {active}"

        # Rule 3: Record exact latched segment tuple when a digit turns ON.
        if pin in digit_pins and lvl == digit_on and prev != digit_on:
            idx = digit_pins.index(pin)
            seg_bits = tuple(levels[sp] for sp in seg_pins)
            captures.append((time_ms, idx, seg_bits))

    return captures


def check_board_polarity(common_anode: bool, digit_active_high: bool) -> None:
    start = TICKS_MAX - 2
    sim = SimEnvironment(start_ms=start)
    mod = sim.load_module(BOARD_SRC, f"mpy_006_ca_{int(common_anode)}")
    mod.setup(
        common_anode=common_anode,
        digit_active_high=digit_active_high,
        initial_value=123,
        dp_digit=1,
    )

    for p in mod.SEG_PIN_NUMS + mod.DIGIT_PIN_NUMS:
        assert sim.get_pin_mode(p) == SimPin.OUT

    # Scan digits 0..9 across three 4-digit values: 0123, 4567, 8901
    observed_frames = []
    # First 4 scans at 4, 8, 12, 16 ms across 30-bit rollover (TICKS_MAX-2 -> +4..+16)
    for ms in range(1, 17):
        sim.advance_ms(1)
        frame = mod.loop()
        assert (frame is not None) == (ms % 4 == 0), (ms, frame)
        if frame is not None:
            observed_frames.append((ms, frame))

    mod.set_value(4567, dp_digit=-1)
    for ms in range(17, 33):
        sim.advance_ms(1)
        frame = mod.loop()
        if frame is not None:
            observed_frames.append((ms, frame))

    mod.set_value(8901, dp_digit=-1)
    for ms in range(33, 49):
        sim.advance_ms(1)
        frame = mod.loop()
        if frame is not None:
            observed_frames.append((ms, frame))

    # Continue scanning to verify DP heartbeat toggle ON at 500 ms and OFF at 1000 ms
    hb_on_d3 = None
    hb_off_d3 = None
    for ms in range(49, 1020):
        sim.advance_ms(1)
        frame = mod.loop()
        if frame is not None and frame[0] == 3:
            if ms >= 500 and hb_on_d3 is None:
                hb_on_d3 = frame
            elif ms >= 1000 and hb_off_d3 is None:
                hb_off_d3 = frame

    expected_digits_seq = [
        (0, 0), (1, 1), (2, 2), (3, 3),
        (0, 4), (1, 5), (2, 6), (3, 7),
        (0, 8), (1, 9), (2, 0), (3, 1),
    ]
    assert len(observed_frames) == 12
    for (ms, (idx, dval, out_mask)), (exp_idx, exp_d) in zip(observed_frames, expected_digits_seq):
        assert idx == exp_idx and dval == exp_d, (ms, idx, dval, exp_idx, exp_d)
        raw_exp = EXPECTED_CC[exp_d] | (0x80 if (ms <= 16 and idx == 1) else 0)
        exp_mask = ((~raw_exp) & 0xFF) if common_anode else raw_exp
        assert out_mask == exp_mask, (ms, idx, dval, hex(out_mask), hex(exp_mask))

    # Heartbeat at t >= 500 ms must invert DP bit on digit D3, and revert at t >= 1000 ms
    assert hb_on_d3 is not None and hb_off_d3 is not None
    base_d1 = ((~EXPECTED_CC[1]) & 0xFF) if common_anode else EXPECTED_CC[1]
    assert hb_on_d3[2] == (base_d1 ^ 0x80)
    assert hb_off_d3[2] == base_d1

    captures = assert_anti_ghosting_and_captures(
        sim, mod.SEG_PIN_NUMS, mod.DIGIT_PIN_NUMS, digit_active_high
    )
    assert len(captures) >= 12
    for (t_ms, idx, seg_bits), (_, (_, dval, exp_mask)) in zip(captures[:12], observed_frames):
        expected_bits = tuple((exp_mask >> i) & 0x01 for i in range(8))
        assert seg_bits == expected_bits, (t_ms, idx, dval, seg_bits, expected_bits)

    assert sim.sleep_calls == 0


def main() -> None:
    check_syntax_and_bitwise_ast()
    check_core_masks_and_splitting()
    check_board_polarity(common_anode=False, digit_active_high=True)
    check_board_polarity(common_anode=True, digit_active_high=False)


if __name__ == "__main__":
    main()
