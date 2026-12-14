# MPY-010: SPI profile for a 128×64 SSD1306 OLED.
# Board: Raspberry Pi Pico (SPI0 GP18 SCK, GP19 MOSI, GP17 CS, GP16 DC).
# Drive D/C# LOW for commands and HIGH for data. CS is active low.

from micropython import const
from machine import Pin, SPI
import time

from oled_core import OledDisplay, REFRESH_PERIOD_MS

SPI_ID = const(0)
SPI_BAUD = const(4_000_000)
PIN_DC = const(16)
PIN_CS = const(17)
PIN_SCK = const(18)
PIN_MOSI = const(19)

_spi = None
_cs = None
_dc = None
_display = None


class SpiOledTransport:
    def __init__(self, spi_bus, cs_pin, dc_pin) -> None:
        self._spi = spi_bus
        self._cs = cs_pin
        self._dc = dc_pin
        self._cmd_buf = bytearray(1)

    def send_cmd(self, cmd: int) -> None:
        self._cmd_buf[0] = cmd & 0xFF
        self._dc.value(0)
        self._cs.value(0)
        try:
            self._spi.write(self._cmd_buf)
        finally:
            self._cs.value(1)

    def send_data(self, data: memoryview) -> None:
        self._dc.value(1)
        self._cs.value(0)
        try:
            self._spi.write(data)
        finally:
            self._cs.value(1)


def get_display():
    return _display


def setup() -> None:
    """Configure SPI mode 0 at 4 MHz and draw the demo bitmap."""
    global _spi, _cs, _dc, _display

    _cs = Pin(PIN_CS, Pin.OUT, value=1)
    _dc = Pin(PIN_DC, Pin.OUT, value=0)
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
    _display = OledDisplay(SpiOledTransport(_spi, _cs, _dc))
    now_ms = time.ticks_ms()
    _display.init(now_ms)
    _display.draw_demo()
    _display.refresh(now_ms)


def loop() -> int:
    """Flush dirty OLED pages when the next 1000 ms interval is due."""
    if _display is None:
        return 0
    now_ms = time.ticks_ms()
    if time.ticks_diff(now_ms, _display.last_update_ms) < REFRESH_PERIOD_MS:
        return 0
    return _display.refresh(now_ms)
