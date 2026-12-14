# Pure HD44780-compatible 2x16 I2C LCD logic for MPY-009 (MCU-agnostic, MicroPython 1.29.0).
# Demonstrates simple strings, adjacent/explicit concatenation, escape sequences,
# slicing truncation, text alignment, and logical 2-byte [RS|backlight, data] command generation.

TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALFPERIOD = 1 << 29

I2C_ADDR_LCD = 0x27
LCD_COLS = 16
LCD_ROWS = 2

CMD_CLEAR = 0x01
CMD_HOME = 0x02
CMD_ENTRY_MODE = 0x06
CMD_DISPLAY_OFF = 0x08
CMD_DISPLAY_ON = 0x0C
CMD_SET_DDRAM = 0x80
CMD_FUNCTION_SET = 0x28

RS_COMMAND = 0x00
RS_DATA = 0x01
BACKLIGHT_ON = 0x08

ALIGN_LEFT = 0
ALIGN_CENTER = 1
ALIGN_RIGHT = 2

TOGGLE_PERIOD_MS = 1000

# Adjacent implicit string concatenation + escape sequences
HEADER_VOLTAGE = "VOLTAGE" "  mV"
HEADER_CURRENT = "CURRENT" "  mA"
READOUT_SAMPLE = "CH1=" "1234 " + "CH2=" "567"
ESCAPE_WHITESPACE = "\t\r\n\\"


def ticks_diff_30(end: int, start: int) -> int:
    """Return the signed difference on a 30-bit tick ring."""
    return ((end - start + TICKS_HALFPERIOD) & TICKS_MAX) - TICKS_HALFPERIOD


def sanitize_lcd_text(text: str) -> str:
    """Map text to the printable ASCII used by the display."""
    cleaned = text.replace("\t", "\x20")
    cleaned = cleaned.replace("\r", "\x20")
    cleaned = cleaned.replace("\n", "\x20")
    cleaned = cleaned.replace("\\", "\x20")
    return "".join(ch if 0x20 <= ord(ch) <= 0x7E else "?" for ch in cleaned)


def align_column(text_len: int, align: int, width: int = LCD_COLS) -> int:
    """Return the starting column for left, center or right alignment."""
    if text_len >= width:
        return 0
    if align == ALIGN_CENTER:
        return (width - text_len) // 2
    if align == ALIGN_RIGHT:
        return width - text_len
    return 0


def fit_text(text: str, max_chars: int = LCD_COLS) -> str:
    """Truncate to max_chars and pad the remaining columns with spaces."""
    if max_chars <= 0:
        return ""
    clipped = sanitize_lcd_text(text)[:max_chars]
    pad = max_chars - len(clipped)
    return clipped + ("\x20" * pad)


def format_aligned_line(text: str, align: int = ALIGN_LEFT, width: int = LCD_COLS) -> str:
    """Format a line of exactly width columns with truncation and alignment."""
    if width <= 0:
        return ""
    clipped = sanitize_lcd_text(text)[:width]
    col = align_column(len(clipped), align, width)
    trailing = width - col - len(clipped)
    padded = ("\x20" * col) + clipped + ("\x20" * trailing)
    return padded[:width]


def build_i2c_packet(rs: int, data: int, backlight: int = BACKLIGHT_ON) -> bytes:
    """Build a logical pair containing the RS/backlight flags and the LCD byte."""
    return bytes(((rs | backlight) & 0xFF, data & 0xFF))


class LcdController:
    def __init__(self, now_ms: int = 0) -> None:
        self.backlight = BACKLIGHT_ON
        self.col = 0
        self.row = 0
        self.align = ALIGN_LEFT
        self.lines = ["\x20" * LCD_COLS, "\x20" * LCD_COLS]
        self.show_current = False
        self.last_toggle_ms = now_ms
        self.tx_buf = bytearray(2)

    def _pack_into_tx(self, rs: int, data: int) -> bytes:
        self.tx_buf[0] = (rs | self.backlight) & 0xFF
        self.tx_buf[1] = data & 0xFF
        return bytes(self.tx_buf)

    def init_packets(self, now_ms: int = 0) -> list:
        self.backlight = BACKLIGHT_ON
        self.col = 0
        self.row = 0
        self.align = ALIGN_LEFT
        self.lines = ["\x20" * LCD_COLS, "\x20" * LCD_COLS]
        self.show_current = False
        self.last_toggle_ms = now_ms
        packets = []
        for cmd in (CMD_FUNCTION_SET, CMD_DISPLAY_OFF, CMD_CLEAR, CMD_ENTRY_MODE, CMD_DISPLAY_ON):
            packets.append(self._pack_into_tx(RS_COMMAND, cmd))
        return packets

    def clear_packets(self) -> list:
        self.lines = ["\x20" * LCD_COLS, "\x20" * LCD_COLS]
        self.col = 0
        self.row = 0
        return [self._pack_into_tx(RS_COMMAND, CMD_CLEAR)]

    def set_cursor(self, col: int, row: int) -> None:
        if col < 0:
            self.col = 0
        elif col >= LCD_COLS:
            self.col = LCD_COLS - 1
        else:
            self.col = col

        if row < 0:
            self.row = 0
        elif row >= LCD_ROWS:
            self.row = LCD_ROWS - 1
        else:
            self.row = row

    def write_packets(self, text: str) -> list:
        """Write from the cursor, clipping to the current row before advancing it."""
        capacity = LCD_COLS - self.col
        if capacity <= 0:
            return []
        chunk = sanitize_lcd_text(text)[:capacity]
        if not chunk:
            return []

        current_line = self.lines[self.row]
        prefix = current_line[:self.col]
        suffix = current_line[self.col + len(chunk):]
        self.lines[self.row] = (prefix + chunk + suffix)[:LCD_COLS]

        address = (0x40 if self.row == 1 else 0x00) + self.col
        packets = [self._pack_into_tx(RS_COMMAND, CMD_SET_DDRAM | address)]
        for ch in chunk:
            packets.append(self._pack_into_tx(RS_DATA, ord(ch)))

        self.col += len(chunk)
        if self.col >= LCD_COLS:
            self.col = 0
            self.row = (self.row + 1) % LCD_ROWS

        return packets

    def write_aligned_line(self, row: int, text: str, align: int = ALIGN_LEFT) -> list:
        self.align = align
        self.set_cursor(0, row)
        formatted = format_aligned_line(text, align, LCD_COLS)
        return self.write_packets(formatted)

    def step_demo(self, now_ms: int, ticks_diff_fn=ticks_diff_30) -> list:
        if ticks_diff_fn(now_ms, self.last_toggle_ms) < TOGGLE_PERIOD_MS:
            return []
        self.last_toggle_ms = now_ms
        self.show_current = not self.show_current
        header = HEADER_CURRENT if self.show_current else HEADER_VOLTAGE
        packets = []
        packets.extend(self.write_aligned_line(0, header, ALIGN_CENTER))
        packets.extend(self.write_aligned_line(1, READOUT_SAMPLE, ALIGN_RIGHT))
        return packets
