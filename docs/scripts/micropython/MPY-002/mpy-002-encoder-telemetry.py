# MPY-002: 1x quadrature encoder with periodic binary telemetry on the Pico.
# Encoder A = GP14 (rising IRQ), encoder B = GP15.
# UART0 = GP0 (TX) and GP1 (RX), at 115 200 baud.

from micropython import const
from machine import Pin, UART
import time

from encoder_core import EncoderTelemetry

PIN_ENC_A = const(14)
PIN_ENC_B = const(15)
PIN_UART_TX = const(0)
PIN_UART_RX = const(1)
UART_ID = const(0)
UART_BAUD = const(115_200)

_pin_a = None
_pin_b = None
_uart = None
_telemetry = None
_read_b = None
_count_edge = None
_pending_frame = None
_sent_bytes = 0


def on_encoder_edge(_pin) -> None:
    """Sample B and publish the updated count from the hard IRQ."""
    _count_edge(_read_b())


def get_state() -> tuple:
    """Return a consistent position and flags snapshot."""
    return _telemetry.get_state()


def setup() -> None:
    """Configure the Pico GPIO and UART before enabling the encoder IRQ."""
    global _pin_a, _pin_b, _uart, _telemetry, _read_b, _count_edge
    global _pending_frame, _sent_bytes

    if _telemetry:
        _pin_a.irq(handler=None)

    _pin_a = Pin(PIN_ENC_A, Pin.IN, Pin.PULL_UP)
    _pin_b = Pin(PIN_ENC_B, Pin.IN, Pin.PULL_UP)
    _uart = UART(UART_ID, baudrate=UART_BAUD, tx=Pin(PIN_UART_TX), rx=Pin(PIN_UART_RX),
                 timeout=0, timeout_char=0)
    _telemetry = EncoderTelemetry(time.ticks_ms())
    _read_b = _pin_b.value
    _count_edge = _telemetry.on_rising
    _pending_frame = None
    _sent_bytes = 0
    _pin_a.irq(trigger=Pin.IRQ_RISING, handler=on_encoder_edge, hard=True)


def loop():
    """Try one UART write. Return the frame only once all its bytes are accepted."""
    global _pending_frame, _sent_bytes

    if not _telemetry:
        return None

    if not _pending_frame:
        _pending_frame = _telemetry.next_frame(time.ticks_ms(), time.ticks_diff)
        if not _pending_frame:
            return None

    written = _uart.write(_pending_frame[_sent_bytes:])
    if written:
        _sent_bytes += written

    if _sent_bytes == len(_pending_frame):
        frame = _pending_frame
        _pending_frame = None
        _sent_bytes = 0
        return frame
    return None
