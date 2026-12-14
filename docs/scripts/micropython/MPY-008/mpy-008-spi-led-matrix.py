# MPY-008: Station Andon display with an 8×8 MAX7219 LED matrix over SPI.
# SPI0 uses GP18 (SCK), GP19 (MOSI) and GP17 (active-low CS).
# Send two-byte [row, mask] transactions at 100 ms intervals.

from micropython import const
from machine import Pin, SPI
import time

from led_matrix_core import (
    AndonMatrixController,
    INIT_SEQUENCE,
    MATRIX_ROWS,
    REFRESH_PERIOD_MS as _CORE_REFRESH_MS,
    SPI_BAUDRATE as _CORE_BAUD,
)

SPI_ID = const(0)
SPI_BAUD = const(1_000_000)
PIN_CS = const(17)
PIN_SCK = const(18)
PIN_MOSI = const(19)
REFRESH_PERIOD_MS = const(100)

assert _CORE_BAUD == SPI_BAUD
assert _CORE_REFRESH_MS == REFRESH_PERIOD_MS

_spi = None
_cs = None
_ctrl = None


def _send_pair(reg: int, data: int) -> None:
    tx = _ctrl.tx_buf
    tx[0] = reg
    tx[1] = data
    _cs.value(0)
    _spi.write(tx)
    _cs.value(1)


def set_digit(digit: int) -> bool:
    """Load the active digit (0–9) into the existing framebuffer."""
    if _ctrl is None:
        return False
    return _ctrl.set_digit(digit)


def get_controller():
    return _ctrl


def setup(initial_digit: int = 0) -> None:
    """Set CS HIGH, configure SPI mode 0 at 1 MHz and initialize the MAX7219."""
    global _spi, _cs, _ctrl

    _cs = Pin(PIN_CS, Pin.OUT, value=1)
    _spi = SPI(
        SPI_ID,
        baudrate=SPI_BAUD,
        polarity=0,
        phase=0,
        bits=8,
        firstbit=SPI.MSB,
        sck=Pin(PIN_SCK),
        mosi=Pin(PIN_MOSI),
    )
    _ctrl = AndonMatrixController(initial_digit=initial_digit, now_ms=time.ticks_ms())

    for reg, data in INIT_SEQUENCE:
        _send_pair(reg, data)


def loop() -> bool:
    """Refresh all eight row registers when the next interval is due."""
    if _ctrl is None:
        return False

    if not _ctrl.should_refresh(time.ticks_ms(), time.ticks_diff):
        return False

    tx = _ctrl.tx_buf
    for row_idx in range(MATRIX_ROWS):
        _ctrl.prepare_row_packet(row_idx)
        _cs.value(0)
        _spi.write(tx)
        _cs.value(1)

    return True
