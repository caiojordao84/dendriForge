# MPY-023: Diagnostic console profile for Raspberry Pi Pico.
# Read bounded UART chunks and resume short writes before handling another command.

from machine import Pin, UART
from micropython import const

from uart_diag_core import DiagnosticConsole, ERR_NONE

UART_ID = const(0)
UART_BAUD = const(9600)
PIN_UART_TX = const(0)
PIN_UART_RX = const(1)
PIN_STATUS_LED = const(15)
PIN_ERROR_LED = const(16)
RX_CHUNK_BYTES = const(32)
UART_BUFFER_BYTES = const(256)

_uart = None
_console = None
_error_led = None
_rx = bytearray(RX_CHUNK_BYTES)
_rx_offset = 0
_rx_count = 0
_pending = None


def get_console():
    return _console


def setup() -> None:
    """Start UART0 and reset the diagnostic console and its indicators."""
    global _uart, _console, _error_led, _rx_offset, _rx_count, _pending
    _uart = UART(
        UART_ID, baudrate=UART_BAUD, bits=8, parity=None, stop=1,
        tx=Pin(PIN_UART_TX), rx=Pin(PIN_UART_RX),
        timeout=0, timeout_char=0, rxbuf=UART_BUFFER_BYTES, txbuf=UART_BUFFER_BYTES,
    )
    Pin(PIN_STATUS_LED, Pin.OUT, value=1)
    _error_led = Pin(PIN_ERROR_LED, Pin.OUT, value=0)
    _console = DiagnosticConsole()
    _rx_offset = 0
    _rx_count = 0
    _pending = None


def _write_pending() -> int:
    global _pending
    count = _uart.write(_pending)
    if not count:
        return 0
    _pending = _pending[count:] if count < len(_pending) else None
    return count


def loop() -> int:
    """Process at most one buffered chunk and attempt at most one UART write."""
    global _rx_offset, _rx_count, _pending
    if _uart is None:
        return 0
    if _pending is not None:
        return _write_pending()
    if _rx_offset == _rx_count:
        available = _uart.any()
        if not available:
            return 0
        # Request only buffered bytes so the driver need not wait for another character.
        count = _uart.readinto(_rx, min(available, RX_CHUNK_BYTES))
        if not count:
            return 0
        _rx_offset = 0
        _rx_count = count

    while _rx_offset < _rx_count:
        byte = _rx[_rx_offset]
        _rx_offset += 1
        reply = _console.feed_byte(byte)
        if reply is not None:
            _error_led.value(1 if _console.error_code != ERR_NONE else 0)
            _pending = memoryview(reply)
            return _write_pending()
    return 0
