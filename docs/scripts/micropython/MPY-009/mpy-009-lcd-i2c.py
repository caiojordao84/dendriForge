# MPY-009: HD44780 16×2 instrumentation display over I2C.
# Board: Raspberry Pi Pico (I2C0 on GP5/GP4, address 0x27).
# The core formats text and returns logical LCD commands and data.

from micropython import const
from machine import I2C, Pin
import time

from lcd_core import (
    ALIGN_CENTER,
    ALIGN_LEFT,
    ALIGN_RIGHT,
    BACKLIGHT_ON,
    CMD_CLEAR,
    CMD_HOME,
    RS_DATA,
    I2C_ADDR_LCD as _CORE_I2C_ADDR,
    LCD_COLS as _CORE_COLS,
    LCD_ROWS as _CORE_ROWS,
    LcdController,
)

I2C_ID = const(0)
I2C_FREQ_HZ = const(100_000)
ENABLE_BIT = const(0x04)
PIN_SDA = const(4)
PIN_SCL = const(5)
I2C_ADDR_LCD = const(0x27)

assert _CORE_I2C_ADDR == I2C_ADDR_LCD
assert _CORE_COLS == 16
assert _CORE_ROWS == 2

_i2c = None
_ctrl = None
_tx = bytearray(6)
_first_nibble = memoryview(_tx)[:3]


def _encode_nibble(offset: int, value: int) -> None:
    _tx[offset] = value
    _tx[offset + 1] = value | ENABLE_BIT
    _tx[offset + 2] = value


def _send_packets(packets: list) -> None:
    for flags, value in packets:
        _encode_nibble(0, flags | (value & 0xF0))
        _encode_nibble(3, flags | ((value << 4) & 0xF0))
        _i2c.writeto(I2C_ADDR_LCD, _tx)
        if not (flags & RS_DATA) and value in (CMD_CLEAR, CMD_HOME):
            time.sleep_ms(2)


def get_controller():
    return _ctrl


def clear() -> None:
    if (_i2c is None) or (_ctrl is None):
        return
    _send_packets(_ctrl.clear_packets())


def set_cursor(col: int, row: int) -> None:
    if _ctrl is None:
        return
    _ctrl.set_cursor(col, row)


def write_text(text: str) -> None:
    if (_i2c is None) or (_ctrl is None):
        return
    _send_packets(_ctrl.write_packets(text))


def write_line(row: int, text: str, align: int = ALIGN_LEFT) -> None:
    if (_i2c is None) or (_ctrl is None):
        return
    _send_packets(_ctrl.write_aligned_line(row, text, align))


def setup() -> None:
    """Initialize I2C and bring the HD44780 into four-bit mode."""
    global _i2c, _ctrl

    _i2c = I2C(I2C_ID, scl=Pin(PIN_SCL), sda=Pin(PIN_SDA), freq=I2C_FREQ_HZ)
    time.sleep_ms(50)
    for nibble, settle_us in ((0x30, 5000), (0x30, 150), (0x30, 150), (0x20, 150)):
        _encode_nibble(0, nibble | BACKLIGHT_ON)
        _i2c.writeto(I2C_ADDR_LCD, _first_nibble)
        time.sleep_us(settle_us)
    _ctrl = LcdController(now_ms=time.ticks_ms())
    _send_packets(_ctrl.init_packets(time.ticks_ms()))
    write_line(0, "VOLTAGE  mV", ALIGN_CENTER)
    write_line(1, "CH1=1234 CH2=567", ALIGN_RIGHT)


def loop() -> bool:
    """Alternate the heading every 1000 ms."""
    if (_i2c is None) or (_ctrl is None):
        return False
    packets = _ctrl.step_demo(time.ticks_ms(), time.ticks_diff)
    if not packets:
        return False
    _send_packets(packets)
    return True
