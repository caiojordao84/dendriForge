# MPY-010: I2C profile for a 128×64 SSD1306 OLED.
# Board: Raspberry Pi Pico (I2C0 on GP5/GP4, address 0x3C).
# Use control byte 0x00 for commands and 0x40 for framebuffer data.

from micropython import const
from machine import I2C, Pin
import time

from oled_core import (
    I2C_ADDR_OLED as _CORE_ADDR,
    I2C_CMD,
    I2C_DATA,
    OLED_COLS_PER_PAGE,
    OledDisplay,
    REFRESH_PERIOD_MS,
)

I2C_ID = const(0)
I2C_FREQ_HZ = const(400_000)
PIN_SDA = const(4)
PIN_SCL = const(5)
I2C_ADDR_OLED = const(0x3C)

assert _CORE_ADDR == I2C_ADDR_OLED

_i2c = None
_display = None


class I2cOledTransport:
    def __init__(self, i2c_bus, addr: int = I2C_ADDR_OLED) -> None:
        self._i2c = i2c_bus
        self._addr = addr
        self._cmd_pkt = bytearray(2)
        self._data_pkt = bytearray(1 + OLED_COLS_PER_PAGE)
        self._cmd_pkt[0] = I2C_CMD
        self._data_pkt[0] = I2C_DATA

    def send_cmd(self, cmd: int) -> None:
        self._cmd_pkt[1] = cmd & 0xFF
        if self._i2c.writeto(self._addr, self._cmd_pkt) != len(self._cmd_pkt):
            raise OSError("Incomplete OLED command")

    def send_data(self, data: memoryview) -> None:
        n = len(data)
        self._data_pkt[1 : 1 + n] = data
        packet = memoryview(self._data_pkt)[: 1 + n]
        if self._i2c.writeto(self._addr, packet) != len(packet):
            raise OSError("Incomplete OLED page")


def get_display():
    return _display


def setup() -> None:
    """Configure I2C at 400 kHz and draw the demo bitmap."""
    global _i2c, _display

    _i2c = I2C(I2C_ID, scl=Pin(PIN_SCL), sda=Pin(PIN_SDA), freq=I2C_FREQ_HZ)
    _display = OledDisplay(I2cOledTransport(_i2c, I2C_ADDR_OLED))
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
