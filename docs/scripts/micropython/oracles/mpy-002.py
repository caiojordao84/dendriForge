#!/usr/bin/env python3
"""Host deterministic oracle for MPY-002 (Incremental Encoder Binary Telemetry)."""

import ast
from pathlib import Path
import runpy
import tokenize
import re
import warnings

from mpy_shim import SimEnvironment, TICKS_MAX


SRC = (
    Path(__file__).resolve().parent.parent
    / "MPY-002"
    / "mpy-002-encoder-telemetry.py"
)
CORE = SRC.with_name("encoder_core.py")


def parse_strict(source: Path) -> ast.Module:
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        tree = ast.parse(source.read_bytes(), filename=str(source))
        compile(tree, str(source), "exec")
        return tree


def check_syntax_bases_and_clean_isr() -> None:
    adapter = parse_strict(SRC)
    core = parse_strict(CORE)
    with tokenize.open(CORE) as source:
        literals = [tok.string for tok in tokenize.generate_tokens(source.readline)
                    if tok.type == tokenize.NUMBER]
    for pattern in (r"0x[0-9a-fA-F]+_[0-9a-fA-F]+", r"0b[01]+_[01]+", r"0o[0-7]+_[0-7]+",
                    r"[0-9]+_[0-9]+"):
        assert any(re.fullmatch(pattern, literal) for literal in literals), pattern

    dispatch = next(node for node in adapter.body
                    if isinstance(node, ast.FunctionDef) and node.name == "on_encoder_edge")
    decode = next(node for node in ast.walk(core)
                  if isinstance(node, ast.FunctionDef) and node.name == "on_rising")
    calls = [node.func.id for node in ast.walk(dispatch)
             if isinstance(node, ast.Call) and isinstance(node.func, ast.Name)]
    assert calls == ["_count_edge", "_read_b"]
    # The hard IRQ delegates only to a cached pin read and small-integer arithmetic.
    for node in ast.walk(decode):
        assert not isinstance(node, (ast.Call, ast.List, ast.Dict, ast.Set, ast.Tuple,
                                     ast.ListComp, ast.SetComp, ast.DictComp, ast.GeneratorExp))


def pulse_rising(sim: SimEnvironment, pin_a: int, pin_b: int, b_level: int, count: int) -> None:
    sim.set_input_pin(pin_b, b_level)
    for _ in range(count):
        sim.set_input_pin(pin_a, 0)
        sim.set_input_pin(pin_a, 1)


def check_all_eight_scenarios() -> None:
    sim = SimEnvironment(start_ms=0)
    mod = sim.load_module(SRC, "mpy_002")
    mod.setup()
    pack = runpy.run_path(str(CORE))["pack_telemetry_frame"]

    def current_frame() -> bytes:
        pos, flags = mod.get_state()
        return pack(pos, flags)

    # Scenario 1: Initial idle -> pos=0, flags=0x00, AA 55 00 00 00 FF
    assert mod.get_state() == (0, 0x00)
    f1 = current_frame()
    assert len(f1) == 6 and f1 == bytes.fromhex("AA 55 00 00 00 FF"), f1.hex(" ")

    # Scenario 2: 3 rising edges on A with B=0 -> pos=3, flags=0x04, AA 55 00 03 04 F8
    pulse_rising(sim, mod.PIN_ENC_A, mod.PIN_ENC_B, 0, 3)
    assert mod.get_state() == (3, 0x04)
    f2 = current_frame()
    assert f2 == bytes.fromhex("AA 55 00 03 04 F8"), f2.hex(" ")

    # Scenario 3: 5 rising edges on A with B=1 -> pos=-2, flags=0x00, AA 55 FF FE 00 FE
    pulse_rising(sim, mod.PIN_ENC_A, mod.PIN_ENC_B, 1, 5)
    assert mod.get_state() == (-2, 0x00)
    f3 = current_frame()
    assert f3 == bytes.fromhex("AA 55 FF FE 00 FE"), f3.hex(" ")

    # Scenario 4: Drive to 10_000 and apply +1 rising edge with B=0 -> pos=10_000, flags=0x05
    pulse_rising(sim, mod.PIN_ENC_A, mod.PIN_ENC_B, 0, 10_002)
    assert mod.get_state() == (10_000, 0x04)
    pulse_rising(sim, mod.PIN_ENC_A, mod.PIN_ENC_B, 0, 1)
    assert mod.get_state() == (10_000, 0x05)
    f4 = current_frame()
    assert f4 == bytes.fromhex("AA 55 27 10 05 CD"), f4.hex(" ")

    # Scenario 5: Step back 1 rising edge with B=1 -> pos=9_999, flags=0x00
    pulse_rising(sim, mod.PIN_ENC_A, mod.PIN_ENC_B, 1, 1)
    assert mod.get_state() == (9_999, 0x00)
    f5 = current_frame()
    assert f5 == bytes.fromhex("AA 55 27 0F 00 D7"), f5.hex(" ")

    # Scenario 6: Drive to -10_000 and apply +1 rising edge with B=1 -> pos=-10_000, flags=0x02
    pulse_rising(sim, mod.PIN_ENC_A, mod.PIN_ENC_B, 1, 19_999)
    assert mod.get_state() == (-10_000, 0x00)
    pulse_rising(sim, mod.PIN_ENC_A, mod.PIN_ENC_B, 1, 1)
    assert mod.get_state() == (-10_000, 0x02)
    f6 = current_frame()
    assert f6 == bytes.fromhex("AA 55 D8 F0 02 D5"), f6.hex(" ")

    # Scenario 7: Falling edges 1 -> 0 without rising transitions leave state intact
    state_before = mod.get_state()
    sim.set_input_pin(mod.PIN_ENC_A, 1)  # noop (already 1)
    sim.set_input_pin(mod.PIN_ENC_A, 0)  # falling edge only
    sim.set_input_pin(mod.PIN_ENC_A, 0)  # noop
    assert mod.get_state() == state_before

    # Scenario 8: STATUS_MASK (0o07) limits flags byte 4 to [0x00..0x07]
    f8 = pack(0, 0xFF)
    assert f8[4] == 0x07, f8.hex(" ")
    assert f8 == bytes.fromhex("AA 55 00 00 07 F8"), f8.hex(" ")


def check_uart_periodic_and_wrap() -> None:
    start = TICKS_MAX - 10
    sim = SimEnvironment(start_ms=start)
    mod = sim.load_module(SRC, "mpy_002_uart")
    mod.setup()
    assert sim.hard_irq_pins == {14}
    uart_id, baudrate, options = sim.uart_settings
    assert (uart_id, baudrate, options["tx"].pin_id, options["rx"].pin_id) == (0, 115_200, 0, 1)
    assert options["timeout"] == options["timeout_char"] == 0

    assert mod.loop() is None
    sim.advance_ms(49)
    assert mod.loop() is None
    sim.advance_ms(1)  # crossed 2^30 -> 0 cleanly at elapsed = 50 ms
    tx1 = mod.loop()
    assert tx1 == bytes.fromhex("AA 55 00 00 00 FF")

    pulse_rising(sim, mod.PIN_ENC_A, mod.PIN_ENC_B, 0, 3)
    sim.advance_ms(50)
    tx2 = mod.loop()
    assert tx2 == bytes.fromhex("AA 55 00 03 04 F8")

    assert sim.uart_tx_frames == [tx1, tx2]
    assert sim.sleep_calls == 0


def check_agnostic_snapshot() -> None:
    EncoderTelemetry = runpy.run_path(str(CORE))["EncoderTelemetry"]
    encoder = EncoderTelemetry(100)
    assert encoder.get_state() == (0, 0)
    encoder.on_rising(1)
    assert encoder.get_state() == (-1, 0)
    encoder.on_rising(0)
    assert encoder.get_state() == (0, 4)
    assert encoder.next_frame(149, int.__sub__) is None
    assert encoder.next_frame(150, int.__sub__) == bytes.fromhex("AA 55 00 00 04 FB")
    assert encoder.next_frame(150, int.__sub__) is None


def check_short_uart_writes() -> None:
    sim = SimEnvironment()
    mod = sim.load_module(SRC, "mpy_002_short_uart")
    assert mod.loop() is None
    mod.setup()
    sim.uart_write_results[:] = [2, None, 0, 1]

    sim.advance_ms(50)
    assert mod.loop() is None
    assert sim.uart_tx_bytes == bytes.fromhex("AA 55")

    pulse_rising(sim, mod.PIN_ENC_A, mod.PIN_ENC_B, 1, 2)
    sim.advance_ms(70)  # A newer sample is due while the first frame is still pending.
    for _ in range(3):
        assert mod.loop() is None
    first = bytes.fromhex("AA 55 00 00 00 FF")
    second = bytes.fromhex("AA 55 FF FE 00 FE")
    assert mod.loop() == first
    assert mod.loop() == second
    assert mod.loop() is None
    assert sim.uart_tx_bytes == first + second

    mod.setup()
    assert mod.get_state() == (0, 0)
    pulse_rising(sim, mod.PIN_ENC_A, mod.PIN_ENC_B, 0, 1)
    assert mod.get_state() == (1, 4)


def main() -> None:
    check_syntax_bases_and_clean_isr()
    check_all_eight_scenarios()
    check_uart_periodic_and_wrap()
    check_agnostic_snapshot()
    check_short_uart_writes()


if __name__ == "__main__":
    main()
