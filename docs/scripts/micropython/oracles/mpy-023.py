#!/usr/bin/env python3
"""Verify exact UART replies on CPython and MicroPython 1.29.0."""

import sys

if sys.implementation.name == "cpython":
    from pathlib import Path

    from mpy_shim import SimEnvironment

    CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-023"
    BOARD_SRC = CASE_DIR / "mpy-023-uart-diag-console.py"
    sys.path.insert(0, str(CASE_DIR))

import uart_diag_core as core


HELP = (
    b"DIAG v1.0\r\n"
    b"\x09CMDS: HELP|INFO|RAW|UTF8|ESC|ENC|BIN|SET <mV>|CLR\r\n"
    b"PATH=C:\\diag\\log \"ok\" '1'\r\n"
)
RAW = b'A\\nB|C\\tD|E\\"F\r\n'
UTF8 = b"caf\xc3\xa9 25\xc2\xb0C 10\xce\xa9\r\n"
ESC = b"\x1b[0m\x07\x08\x0c\x0b\x09?\x5c\x22\x27\x1b\x0d\x0a"
ENC = b"ENC:41,00B0,000003A9,005A\r\n"
BIN = b"\xaa\x00\xff\x80\x00\x55"
UNKNOWN = b"ERR:UNKNOWN\r\n"
OVERFLOW = b"ERR:OVERFLOW\r\n"


def exchange(console, received):
    sent = bytearray()
    for byte in received:
        reply = console.feed_byte(byte)
        if reply is not None:
            sent.extend(reply)
    return bytes(sent)


def check_wire_commands() -> None:
    console = core.DiagnosticConsole()
    for command, expected in (
        (b"HELP", HELP), (b"RAW", RAW), (b"UTF8", UTF8), (b"ESC", ESC),
        (b"ENC", ENC), (b"BIN", BIN),
    ):
        assert exchange(console, command + b"\r\n") == expected, command
    assert console.error_code == core.ERR_NONE
    assert exchange(console, b"INFO\n") == b"V=3300mV ERR=0 MODE=1 OFF=12\r\n"
    assert exchange(console, b"SET 4950\r\n") == b"OK:V=4950mV\r\n"
    for bad in (
        b"SET", b"SET ", b"SET 5001", b"SET 123456", b"SET 12A", b"SET \xff",
        b"SET +12", b"SET -1", b"SET  12", b"SET 12 ", b"SET 1_2",
    ):
        assert exchange(console, bad + b"\n") == b"ERR:ARG\r\n", bad
        assert console.voltage_mv == 4950 and console.error_code == core.ERR_ARG
    assert exchange(console, b"HELP\nINFO\n") == HELP + b"V=4950mV ERR=3 MODE=1 OFF=12\r\n"
    assert exchange(console, b"SET 00000\r") == b"OK:V=0mV\r\n"
    assert exchange(console, b"SET 5000\n") == b"OK:V=5000mV\r\n"
    assert console.error_code == core.ERR_NONE
    assert exchange(console, b"BIN\x00\xff\n") == UNKNOWN
    assert exchange(console, b"CLR\r\nINFO\r") == b"OK:CLR\r\nV=5000mV ERR=0 MODE=1 OFF=12\r\n"


def check_line_editing_and_limits() -> None:
    console = core.DiagnosticConsole()
    assert exchange(console, b"\b\x7f\r") == b"> "
    assert exchange(console, b"\n") == b""
    assert exchange(console, b"\n\n\r\r") == b"> > > > "
    assert exchange(console, b"\nRAW\rUTF8\n") == RAW + UTF8
    assert exchange(console, b"INFF\bO\n") == b"V=3300mV ERR=0 MODE=1 OFF=12\r\n"
    assert exchange(console, b"CLX\x7fR\r\n") == b"OK:CLR\r\n"

    longest = b"x" * 32
    assert exchange(console, longest + b"\n") == UNKNOWN
    assert console.error_code == core.ERR_UNKNOWN
    assert exchange(console, longest + b"\b\n") == UNKNOWN
    assert exchange(console, longest + b"!\bCLR") == b""
    assert exchange(console, b"\r\nCLR\n") == OVERFLOW + b"OK:CLR\r\n"
    assert console.error_code == core.ERR_NONE
    assert exchange(console, b"x" * 300 + b"\n") == OVERFLOW
    assert console.error_code == core.ERR_OVERFLOW


def check_pico_profile() -> None:
    sim = SimEnvironment()
    mod = sim.load_module(BOARD_SRC, "mpy_023")
    assert mod.loop() == 0
    mod.setup()

    uid, baud, uart_config = sim.uart_settings
    assert (uid, baud, uart_config["bits"], uart_config["parity"], uart_config["stop"]) == (0, 9600, 8, None, 1)
    assert (uart_config["timeout"], uart_config["timeout_char"]) == (0, 0)
    assert uart_config["tx"].pin_id == mod.PIN_UART_TX and uart_config["rx"].pin_id == mod.PIN_UART_RX
    assert sim.get_pin(mod.PIN_STATUS_LED) == 1 and sim.get_pin(mod.PIN_ERROR_LED) == 0

    readinto = mod._uart.readinto

    def read_buffered(buf, length):
        assert 0 < length <= mod._uart.any()
        return readinto(buf, length)

    mod._uart.readinto = read_buffered
    sim.feed_uart_rx(b"HELP\r")
    sim.uart_write_results[:] = [4, None, 0, 3, len(HELP) - 7]
    assert mod.loop() == 4 and bytes(sim.uart_tx_bytes) == HELP[:4]

    # Commands queued behind a short write must neither be lost nor overtake the response.
    sim.feed_uart_rx(b"\nNOPE\nBIN\n")
    assert mod.loop() == 0 and mod.loop() == 0
    assert bytes(sim.uart_tx_bytes) == HELP[:4] and sim.get_pin(mod.PIN_ERROR_LED) == 0
    assert mod.loop() == 3 and bytes(sim.uart_tx_bytes) == HELP[:7]
    assert mod.loop() == len(HELP) - 7 and bytes(sim.uart_tx_bytes) == HELP
    sim.uart_write_results[:] = [2, None, len(UNKNOWN) - 2]
    assert mod.loop() == 2 and sim.get_pin(mod.PIN_ERROR_LED) == 1
    assert mod.loop() == 0 and bytes(sim.uart_tx_bytes) == HELP + UNKNOWN[:2]
    assert mod.loop() == len(UNKNOWN) - 2 and bytes(sim.uart_tx_bytes) == HELP + UNKNOWN
    assert mod.loop() == len(BIN) and bytes(sim.uart_tx_bytes) == HELP + UNKNOWN + BIN

    # Cross the chunk boundary while discarding an overlong line, then recover.
    del sim.uart_tx_bytes[:]
    excess = b"x" * (mod.RX_CHUNK_BYTES + 3) + b"\r\nCLR\n"
    sim.feed_uart_rx(excess)
    assert mod.loop() == 0 and len(sim._uart_rx) == len(excess) - mod.RX_CHUNK_BYTES
    assert mod.loop() == len(OVERFLOW)
    assert mod.get_console().error_code == core.ERR_OVERFLOW
    assert mod.loop() == len(b"OK:CLR\r\n") and sim.get_pin(mod.PIN_ERROR_LED) == 0
    assert bytes(sim.uart_tx_bytes) == OVERFLOW + b"OK:CLR\r\n"
    assert mod.loop() == 0 and sim.sleep_calls == 0

    mod.setup()
    assert mod.get_console().voltage_mv == 3300 and mod.get_console().error_code == core.ERR_NONE
    assert mod.loop() == 0


if __name__ == "__main__":
    check_wire_commands()
    check_line_editing_and_limits()
    if sys.implementation.name == "cpython":
        check_pico_profile()
