# MPY-016: Variable-frequency drive interface using Modbus RTU over UART.
# Board: Raspberry Pi Pico (UART0 GP0 TX and GP1 RX, 9600 8N1).
# Use preallocated byte buffers and a frame silence timeout.

from micropython import const
from machine import Pin, UART
import time

from modbus_vfd_core import (
    BUF_SIZE as _CORE_BUF_SIZE,
    FRAME_TIMEOUT_MS as _CORE_FRAME_MS,
    SLAVE_ID as _CORE_SLAVE_ID,
    VfdModbusSlave,
    WATCHDOG_TIMEOUT_MS as _CORE_WDT_MS,
)

UART_ID = const(0)
UART_BAUD = const(9600)
PIN_UART_TX = const(0)
PIN_UART_RX = const(1)
SLAVE_ID = const(0x01)
BUF_SIZE = const(64)

assert _CORE_SLAVE_ID == SLAVE_ID
assert _CORE_BUF_SIZE == BUF_SIZE
assert _CORE_FRAME_MS == 10
assert _CORE_WDT_MS == 5000

_drain_buf = bytearray(BUF_SIZE)
_hw = {
    "uart": None,
    "vfd": None,
    "pending": None,
}


def get_slave():
    return _hw["vfd"]


def setup() -> None:
    """Configure UART0 at 9600 baud, 8N1, and initialize unit 0x01."""
    _hw["uart"] = UART(
        UART_ID,
        baudrate=UART_BAUD,
        bits=8,
        parity=None,
        stop=1,
        timeout=0,
        timeout_char=0,
        tx=Pin(PIN_UART_TX),
        rx=Pin(PIN_UART_RX),
    )
    _hw["vfd"] = VfdModbusSlave(now_ms=time.ticks_ms())
    _hw["pending"] = None


def _write_pending(uart) -> int:
    pending = _hw["pending"]
    if pending is None:
        return 0
    count = uart.write(pending)
    if not count:
        return 0
    _hw["pending"] = pending[count:] if count < len(pending) else None
    return count


def loop() -> int:
    """Advance UART receive, reply and watchdog processing."""
    uart = _hw["uart"]
    vfd = _hw["vfd"]
    if uart is None or vfd is None:
        return 0

    now_ms = time.ticks_ms()
    if _hw["pending"] is not None:
        vfd.check_watchdog(now_ms, time.ticks_diff)
        return _write_pending(uart)

    # Close a frame whose silence interval elapsed before accepting new bytes.
    response = vfd.step(now_ms, time.ticks_diff)
    if response is not None:
        _hw["pending"] = response
        return _write_pending(uart)

    # At most two buffer reads per scan, even under continuous input.
    for _ in range(2):
        available = uart.any()
        if not available:
            break
        overflow = vfd.rx_len >= BUF_SIZE
        target = _drain_buf if overflow else vfd.rx_write_view(available)
        count = uart.readinto(target)
        if not count:
            break
        vfd.notify_rx_bytes(0 if overflow else count, now_ms, overflow)
    return 0
