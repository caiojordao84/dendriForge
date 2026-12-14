# MPY-025: ESP32-WROVER observation publisher with an injected grayscale capture source.
# UART2 TX carries only the compact observation packets to the motion board.

from machine import Pin, UART
from micropython import const
import time

from dual_mcu_core import CameraPublisher, LINK_BAUD

PIN_UART_TX = const(4)
PIN_UART_RX = const(33)

_uart = None
_publisher = None
_capture = None
_pending = None


def setup(capture=None) -> None:
    """Bind a callback returning (pixels, width, height, captured_ms) or None."""
    global _uart, _publisher, _capture, _pending
    _uart = UART(2, baudrate=LINK_BAUD, bits=8, parity=None, stop=1,
                 tx=Pin(PIN_UART_TX), rx=Pin(PIN_UART_RX), timeout=0, timeout_char=0)
    _publisher = CameraPublisher(time.ticks_diff)
    _capture = capture
    _pending = None


def loop() -> int:
    """Publish when due and retain a short UART write for the next scan."""
    global _pending
    if _publisher is None:
        return 0
    if _pending is None:
        packet = _publisher.step(_capture, time.ticks_ms)
        if packet is None:
            return 0
        _pending = memoryview(packet)
    sent = _uart.write(_pending)
    if not sent:
        return 0
    _pending = _pending[sent:] if sent < len(_pending) else None
    return sent
