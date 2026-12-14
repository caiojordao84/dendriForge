# Pure SSD1306-compatible 128x64 OLED framebuffer logic for MPY-010 (MCU-agnostic).
# Demonstrates Protocol polymorphism across I2C/SPI backends, None guards,
# bytearray framebuffer, and zero-copy memoryview page slices.

try:
    from typing import Protocol
except ImportError:  # MicroPython firmware without typing module
    class Protocol:
        pass

TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALFPERIOD = 1 << 29

OLED_WIDTH = 128
OLED_HEIGHT = 64
OLED_PAGES = OLED_HEIGHT // 8
OLED_COLS_PER_PAGE = OLED_WIDTH
OLED_FB_SIZE = OLED_PAGES * OLED_COLS_PER_PAGE  # 1024 bytes

I2C_ADDR_OLED = 0x3C
I2C_CMD = 0x00
I2C_DATA = 0x40

CMD_DISPLAY_OFF = 0xAE
CMD_DISPLAY_ON = 0xAF
CMD_SET_MEM_MODE = 0x20
CMD_SET_COL_RANGE = 0x21
CMD_SET_PAGE_RANGE = 0x22
CMD_SET_START_LINE = 0x40
CMD_SET_CONTRAST = 0x81

REFRESH_PERIOD_MS = 1000


def ticks_diff_30(end: int, start: int) -> int:
    """Return the signed difference on a 30-bit tick ring."""
    return ((end - start + TICKS_HALFPERIOD) & TICKS_MAX) - TICKS_HALFPERIOD


class OledTransport(Protocol):
    def send_cmd(self, cmd: int) -> None: ...

    def send_data(self, data: memoryview) -> None: ...


class OledDisplay:
    def __init__(self, transport=None) -> None:
        self.transport = transport
        self.framebuffer = bytearray(OLED_FB_SIZE)
        self.dirty_page_mask = 0
        self.powered_on = False
        self.contrast = 0x7F
        self.last_cmd = 0
        self.last_data_byte = 0
        self.last_update_ms = 0

    def page_region(self, page: int):
        """Return a 128-byte view of the page, or None for an invalid index."""
        if (page < 0) or (page >= OLED_PAGES):
            return None
        start = page * OLED_COLS_PER_PAGE
        return memoryview(self.framebuffer)[start : start + OLED_COLS_PER_PAGE]

    def _emit_cmd(self, cmd: int) -> bool:
        if self.transport is None:
            return False
        self.last_cmd = cmd & 0xFF
        self.transport.send_cmd(self.last_cmd)
        return True

    def _emit_data(self, buf: memoryview) -> bool:
        if self.transport is None:
            return False
        if len(buf) > 0:
            self.last_data_byte = buf[-1]
        self.transport.send_data(buf)
        return True

    def init(self, now_ms: int = 0) -> bool:
        if self.transport is None:
            return False
        self.powered_on = False
        self.contrast = 0x7F
        self.dirty_page_mask = 0
        self.last_update_ms = now_ms
        for i in range(OLED_FB_SIZE):
            self.framebuffer[i] = 0x00

        for cmd in (
            CMD_DISPLAY_OFF,
            CMD_SET_MEM_MODE, 0x00,  # Horizontal addressing for range commands.
            CMD_SET_START_LINE,
            0xA1, 0xC8,             # Segment remap and COM scan direction.
            0xA8, OLED_HEIGHT - 1,  # Multiplex ratio.
            0xD3, 0x00,             # Display offset.
            0xDA, 0x12,             # Alternate COM pins for 128×64 panels.
            0xD5, 0x80,             # Clock divider and oscillator.
            0xD9, 0xF1,             # Pre-charge for the internal charge pump.
            0xDB, 0x30,             # VCOMH deselect level.
            CMD_SET_CONTRAST, self.contrast,
            0xA4, 0xA6,             # Resume RAM display in normal polarity.
            0x8D, 0x14,             # Enable the internal charge pump.
            CMD_DISPLAY_ON,
        ):
            self._emit_cmd(cmd)

        self.powered_on = True
        return True

    def clear_page(self, page: int) -> None:
        region = self.page_region(page)
        if region is None:
            return
        for col in range(OLED_COLS_PER_PAGE):
            region[col] = 0x00
        self.dirty_page_mask |= 1 << page

    def clear(self) -> None:
        for page in range(OLED_PAGES):
            self.clear_page(page)

    def draw_pixel(self, x: int, y: int, on: bool = True) -> None:
        if (x < 0) or (x >= OLED_WIDTH) or (y < 0) or (y >= OLED_HEIGHT):
            return
        page = y // 8
        bit = y % 8
        region = self.page_region(page)
        if region is None:
            return
        if on:
            region[x] = region[x] | (1 << bit)
        else:
            region[x] = region[x] & (~(1 << bit) & 0xFF)
        self.dirty_page_mask |= 1 << page

    def set_contrast(self, contrast: int) -> bool:
        self.contrast = contrast & 0xFF
        if self.transport is None:
            return False
        self._emit_cmd(CMD_SET_CONTRAST)
        self._emit_cmd(self.contrast)
        return True

    def draw_demo(self) -> None:
        self.clear()
        for x in range(OLED_WIDTH):
            self.draw_pixel(x, 0, True)
            self.draw_pixel(x, OLED_HEIGHT - 1, True)
        for y in range(OLED_HEIGHT):
            self.draw_pixel(0, y, True)
            self.draw_pixel(OLED_WIDTH - 1, y, True)
        diag = OLED_WIDTH if OLED_WIDTH < OLED_HEIGHT else OLED_HEIGHT
        for i in range(diag):
            self.draw_pixel(i, i, True)

    def refresh(self, now_ms: int) -> int:
        if (not self.powered_on) or (self.transport is None):
            return 0
        mask = self.dirty_page_mask
        flushed = 0

        for page in range(OLED_PAGES):
            if (mask & (1 << page)) == 0:
                continue
            region = self.page_region(page)
            if region is None:
                continue
            self._emit_cmd(CMD_SET_COL_RANGE)
            self._emit_cmd(0x00)
            self._emit_cmd(OLED_WIDTH - 1)
            self._emit_cmd(CMD_SET_PAGE_RANGE)
            self._emit_cmd(page)
            self._emit_cmd(page)
            self._emit_data(region)
            self.dirty_page_mask &= ~(1 << page)
            flushed += 1

        self.last_update_ms = now_ms
        return flushed
