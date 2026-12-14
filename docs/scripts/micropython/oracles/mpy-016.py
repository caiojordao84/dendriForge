#!/usr/bin/env python3
"""Host deterministic oracle for MPY-016 (Modbus RTU VFD Slave over UART)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-016"
CORE_SRC = CASE_DIR / "modbus_vfd_core.py"
BOARD_SRC = CASE_DIR / "mpy-016-vfd-modbus-rtu.py"


def check_syntax_and_ast() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    board_text = BOARD_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        compile(ast.parse(board_text, filename=str(BOARD_SRC)), str(BOARD_SRC), "exec")

    assert "bytearray(" in core_text and "memoryview(" in core_text
    assert "0xA001" in core_text
    assert "<< 8" in core_text and ">> 8" in core_text and "& 0xFF" in core_text
    assert ".any()" in board_text and ".readinto(" in board_text and ".write(" in board_text


def check_all_eleven_scenarios_and_overflow() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import modbus_vfd_core as mvc
    finally:
        sys.path.pop(0)

    start = TICKS_MAX - 2000
    sim = SimEnvironment(start_ms=start)
    mod = sim.load_module(BOARD_SRC, "mpy_016")
    mod.setup()

    uid, baud, kw = sim.uart_settings
    assert (uid, baud, kw["bits"], kw["parity"], kw["stop"]) == (0, 9600, 8, None, 1)
    assert (kw["timeout"], kw["timeout_char"]) == (0, 0)
    assert kw["tx"].pin_id == mod.PIN_UART_TX and kw["rx"].pin_id == mod.PIN_UART_RX

    vfd = mod.get_slave()
    rx_id = id(vfd.rx_buf)
    tx_id = id(vfd.tx_buf)
    assert (vfd.control_word, vfd.freq_ref, vfd.status_word, vfd.actual_freq) == (0, 0, 0, 0)

    def send_and_poll(frame_hex: str) -> bytes:
        sim.uart_tx_frames.clear()
        sim.uart_tx_bytes.clear()
        sim.feed_uart_rx(bytes.fromhex(frame_hex))
        assert mod.loop() == 0  # Bytes received at t, waiting 10 ms silence
        sim.advance_ms(9)
        assert mod.loop() == 0  # Still < 10 ms silence
        sim.advance_ms(1)
        mod.loop()
        return bytes(sim.uart_tx_bytes)

    def with_crc(payload_hex: str) -> str:
        raw = bytearray(bytes.fromhex(payload_hex) + b"\x00\x00")
        mvc.append_crc_le(raw, len(raw) - 2)
        return raw.hex()

    # Scenario 1: 0x06 Write FREQ_REF = 250 (25.0 Hz)
    resp = send_and_poll("01 06 00 01 00 FA 58 49")
    assert resp == bytes.fromhex("01 06 00 01 00 FA 58 49")
    assert (vfd.freq_ref, vfd.actual_freq, vfd.status_word) == (250, 0, 0)

    # Scenario 2: 0x06 Write CONTROL_WORD = 1 (RUN)
    resp = send_and_poll("01 06 00 00 00 01 48 0A")
    assert resp == bytes.fromhex("01 06 00 00 00 01 48 0A")
    assert (vfd.control_word, vfd.status_word, vfd.actual_freq) == (1, 0x0001, 250)

    # Scenario 3: 0x03 Read all 4 Holding Registers (0x0000..0x0003) -> 13 exact bytes
    resp = send_and_poll("01 03 00 00 00 04 44 09")
    assert len(resp) == 13
    expected_read = bytes.fromhex(with_crc("01 03 08 00 01 00 FA 00 01 00 FA"))
    assert resp == expected_read

    # Scenario 4: Bad CRC -> total bus silence, watchdog timestamp untouched
    saved_wdt_ms = vfd.last_valid_frame_ms
    resp = send_and_poll("01 03 00 00 00 04 FF FF")
    assert resp == b"" and vfd.last_valid_frame_ms == saved_wdt_ms

    # Scenario 5: Different Slave ID (0x02) and short frame (< 4 bytes) -> silence & watchdog untouched
    resp = send_and_poll(with_crc("02 03 00 00 00 04"))
    assert resp == b"" and vfd.last_valid_frame_ms == saved_wdt_ms
    resp = send_and_poll("01 03 00")
    assert resp == b"" and vfd.last_valid_frame_ms == saved_wdt_ms
    for malformed in ("01 03 00", "01 06 00"):
        resp = send_and_poll(with_crc(malformed))
        assert resp == b"" and vfd.last_valid_frame_ms == saved_wdt_ms

    # Scenario 6: Illegal Function (0x05) -> 01 85 01 83 50 AND resets watchdog
    sim.advance_ms(100)
    resp = send_and_poll(with_crc("01 05 00 00 FF 00"))
    assert resp == bytes.fromhex("01 85 01 83 50")
    assert vfd.last_valid_frame_ms != saved_wdt_ms

    # Scenario 7: Illegal Data Address (write 0x0002 -> 01 86 02 C3 A1; read 5 regs -> 01 83 02 C0 F1)
    assert send_and_poll(with_crc("01 06 00 02 00 01")) == bytes.fromhex("01 86 02 C3 A1")
    assert send_and_poll(with_crc("01 03 00 00 00 05")) == bytes.fromhex("01 83 02 C0 F1")

    # Scenario 8: Illegal Data Value (FREQ_REF = 600 -> 01 86 03 02 61; 0x03 qty=0 -> 01 83 03 ...)
    assert send_and_poll(with_crc("01 06 00 01 02 58")) == bytes.fromhex("01 86 03 02 61")
    assert vfd.freq_ref == 250
    assert send_and_poll(with_crc("01 03 00 00 00 00")) == bytes.fromhex(with_crc("01 83 03"))

    # Scenario 9: Frame silence timeout (10 ms) splits stale bytes from next frame
    sim.uart_tx_bytes.clear()
    sim.feed_uart_rx(bytes.fromhex("01 03 00 00"))
    assert mod.loop() == 0
    sim.advance_ms(15)
    assert mod.loop() == 0
    assert vfd.rx_len == 0 and bytes(sim.uart_tx_bytes) == b""

    # A fresh RUN command still receives the expected reply.
    assert send_and_poll("01 06 00 00 00 01 48 0A") == bytes.fromhex("01 06 00 00 00 01 48 0A")

    # Scenario 10: Communication Watchdog (5000 ms) across 30-bit rollover -> safe stop + fault 0x0002
    assert (vfd.status_word, vfd.actual_freq) == (0x0001, 250)
    elapsed_since_valid = mvc.ticks_diff_30(sim.now_ms & TICKS_MAX, vfd.last_valid_frame_ms)
    sim.advance_ms(mvc.WATCHDOG_TIMEOUT_MS - elapsed_since_valid - 1)
    assert mod.loop() == 0
    assert (vfd.status_word, vfd.actual_freq) == (0x0001, 250)
    sim.advance_ms(1)
    assert mod.loop() == 0
    assert (vfd.control_word, vfd.actual_freq, vfd.status_word) == (0, 0, 0x0002)

    # RUN is blocked while COMM_WATCHDOG_FAULT is latched
    resp = send_and_poll("01 06 00 00 00 01 48 0A")
    assert (vfd.status_word, vfd.actual_freq) == (0x0002, 0)

    # Scenario 11: FAULT_RESET (CONTROL_WORD = 2) clears fault, keeps stopped until new RUN
    resp = send_and_poll(with_crc("01 06 00 00 00 02"))
    assert resp == bytes.fromhex(with_crc("01 06 00 00 00 02"))
    assert (vfd.control_word, vfd.status_word, vfd.actual_freq) == (0, 0x0000, 0)
    assert send_and_poll("01 06 00 00 00 01 48 0A") == bytes.fromhex("01 06 00 00 00 01 48 0A")
    assert (vfd.status_word, vfd.actual_freq) == (0x0001, 250)

    # Buffer overflow protection (> 64 bytes noise) -> no IndexError, total silence
    sim.uart_tx_bytes.clear()
    sim.feed_uart_rx(b"\xAA" * 100)
    assert mod.loop() == 0
    sim.advance_ms(10)
    assert mod.loop() == 0 and bytes(sim.uart_tx_bytes) == b"" and vfd.rx_len == 0

    # A second frame arrives after silence while the first reply is still pending.
    stop = bytes.fromhex(with_crc("01 06 00 00 00 00"))
    run = bytes.fromhex(with_crc("01 06 00 00 00 01"))
    sim.feed_uart_rx(stop)
    assert mod.loop() == 0
    sim.advance_ms(10)
    sim.feed_uart_rx(run)
    sim.uart_write_results[:] = [2, None, 0, len(stop) - 2]
    assert mod.loop() == 2 and vfd.control_word == 0
    assert mod.loop() == 0 and mod.loop() == 0
    assert mod.loop() == len(stop) - 2
    assert bytes(sim.uart_tx_bytes) == stop
    assert mod.loop() == 0
    sim.advance_ms(10)
    assert mod.loop() == len(run) and vfd.control_word == 1
    assert bytes(sim.uart_tx_bytes) == stop + run

    # Zero buffer reallocation & zero blocking sleeps
    assert id(vfd.rx_buf) == rx_id and id(vfd.tx_buf) == tx_id
    assert sim.sleep_calls == 0


def run() -> None:
    check_syntax_and_ast()
    check_all_eleven_scenarios_and_overflow()


if __name__ == "__main__":
    run()
