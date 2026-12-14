"""Board-independent 8x8 LED matrix bit compression, immutable glyphs, and framebuffer."""

REFRESH_PERIOD_MS = 100
SPI_BAUDRATE = 1_000_000
MATRIX_ROWS = 8

REG_ROW_FIRST = 0x01
REG_DECODE_MODE = 0x09
REG_INTENSITY = 0x0A
REG_SCAN_LIMIT = 0x0B
REG_SHUTDOWN = 0x0C
REG_DISPLAY_TEST = 0x0F

INIT_SEQUENCE = (
    (REG_DISPLAY_TEST, 0x00),
    (REG_DECODE_MODE, 0x00),
    (REG_SCAN_LIMIT, 0x07),
    (REG_INTENSITY, 0x04),
    (REG_SHUTDOWN, 0x01),
)


def compress_row(row_bits) -> int:
    """Pack 8 pixels (MSB first) into 1 byte using explicit <<= and |=."""
    if len(row_bits) != MATRIX_ROWS:
        raise ValueError("Row must contain exactly 8 pixel bits")

    mask = 0
    for pixel in row_bits:
        mask <<= 1
        mask |= pixel & 0x01
    return mask


def compress_glyph(rows) -> bytes:
    """Compress an 8x8 pixel grid into an immutable 8-byte bytes object."""
    if len(rows) != MATRIX_ROWS:
        raise ValueError("Glyph must contain exactly 8 rows")
    return bytes(compress_row(row) for row in rows)


# Immutable 8-byte MAX7219 glyph tables for station digits 0..9.
FONT_GLYPHS = (
    compress_glyph((  # 0: 3c 66 6e 76 66 66 3c 00
        (0, 0, 1, 1, 1, 1, 0, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 1, 1, 0, 1, 1, 1, 0),
        (0, 1, 1, 1, 0, 1, 1, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 0, 1, 1, 1, 1, 0, 0),
        (0, 0, 0, 0, 0, 0, 0, 0),
    )),
    compress_glyph((  # 1: 18 38 18 18 18 18 7e 00
        (0, 0, 0, 1, 1, 0, 0, 0),
        (0, 0, 1, 1, 1, 0, 0, 0),
        (0, 0, 0, 1, 1, 0, 0, 0),
        (0, 0, 0, 1, 1, 0, 0, 0),
        (0, 0, 0, 1, 1, 0, 0, 0),
        (0, 0, 0, 1, 1, 0, 0, 0),
        (0, 1, 1, 1, 1, 1, 1, 0),
        (0, 0, 0, 0, 0, 0, 0, 0),
    )),
    compress_glyph((  # 2: 3c 66 06 1c 30 60 7e 00
        (0, 0, 1, 1, 1, 1, 0, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 0, 0, 0, 0, 1, 1, 0),
        (0, 0, 0, 1, 1, 1, 0, 0),
        (0, 0, 1, 1, 0, 0, 0, 0),
        (0, 1, 1, 0, 0, 0, 0, 0),
        (0, 1, 1, 1, 1, 1, 1, 0),
        (0, 0, 0, 0, 0, 0, 0, 0),
    )),
    compress_glyph((  # 3: 3c 66 06 1c 06 66 3c 00
        (0, 0, 1, 1, 1, 1, 0, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 0, 0, 0, 0, 1, 1, 0),
        (0, 0, 0, 1, 1, 1, 0, 0),
        (0, 0, 0, 0, 0, 1, 1, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 0, 1, 1, 1, 1, 0, 0),
        (0, 0, 0, 0, 0, 0, 0, 0),
    )),
    compress_glyph((  # 4: 0c 1c 3c 6c 7e 0c 0c 00
        (0, 0, 0, 0, 1, 1, 0, 0),
        (0, 0, 0, 1, 1, 1, 0, 0),
        (0, 0, 1, 1, 1, 1, 0, 0),
        (0, 1, 1, 0, 1, 1, 0, 0),
        (0, 1, 1, 1, 1, 1, 1, 0),
        (0, 0, 0, 0, 1, 1, 0, 0),
        (0, 0, 0, 0, 1, 1, 0, 0),
        (0, 0, 0, 0, 0, 0, 0, 0),
    )),
    compress_glyph((  # 5: 7e 60 7c 06 06 66 3c 00
        (0, 1, 1, 1, 1, 1, 1, 0),
        (0, 1, 1, 0, 0, 0, 0, 0),
        (0, 1, 1, 1, 1, 1, 0, 0),
        (0, 0, 0, 0, 0, 1, 1, 0),
        (0, 0, 0, 0, 0, 1, 1, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 0, 1, 1, 1, 1, 0, 0),
        (0, 0, 0, 0, 0, 0, 0, 0),
    )),
    compress_glyph((  # 6: 3c 60 7c 66 66 66 3c 00
        (0, 0, 1, 1, 1, 1, 0, 0),
        (0, 1, 1, 0, 0, 0, 0, 0),
        (0, 1, 1, 1, 1, 1, 0, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 0, 1, 1, 1, 1, 0, 0),
        (0, 0, 0, 0, 0, 0, 0, 0),
    )),
    compress_glyph((  # 7: 7e 06 0c 18 30 30 30 00
        (0, 1, 1, 1, 1, 1, 1, 0),
        (0, 0, 0, 0, 0, 1, 1, 0),
        (0, 0, 0, 0, 1, 1, 0, 0),
        (0, 0, 0, 1, 1, 0, 0, 0),
        (0, 0, 1, 1, 0, 0, 0, 0),
        (0, 0, 1, 1, 0, 0, 0, 0),
        (0, 0, 1, 1, 0, 0, 0, 0),
        (0, 0, 0, 0, 0, 0, 0, 0),
    )),
    compress_glyph((  # 8: 3c 66 66 3c 66 66 3c 00
        (0, 0, 1, 1, 1, 1, 0, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 0, 1, 1, 1, 1, 0, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 0, 1, 1, 1, 1, 0, 0),
        (0, 0, 0, 0, 0, 0, 0, 0),
    )),
    compress_glyph((  # 9: 3c 66 66 3e 06 0c 38 00
        (0, 0, 1, 1, 1, 1, 0, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 1, 1, 0, 0, 1, 1, 0),
        (0, 0, 1, 1, 1, 1, 1, 0),
        (0, 0, 0, 0, 0, 1, 1, 0),
        (0, 0, 0, 0, 1, 1, 0, 0),
        (0, 0, 1, 1, 1, 0, 0, 0),
        (0, 0, 0, 0, 0, 0, 0, 0),
    )),
)


class AndonMatrixController:
    """Zero-allocation framebuffer and TX buffer manager for MAX7219 refresh."""

    def __init__(self, initial_digit: int = 0, now_ms: int = 0):
        self.fb = bytearray(MATRIX_ROWS)
        self.tx_buf = bytearray(2)
        self.digit = 0
        self.last_refresh_ms = int(now_ms)
        if not self.set_digit(initial_digit):
            self.set_digit(0)

    def set_digit(self, digit: int) -> bool:
        """Load glyph 0..9 in-place into pre-allocated fb; reject out-of-range values."""
        if digit < 0 or digit >= len(FONT_GLYPHS):
            return False
        self.digit = int(digit)
        glyph = FONT_GLYPHS[self.digit]
        for idx in range(MATRIX_ROWS):
            self.fb[idx] = glyph[idx]
        return True

    def should_refresh(self, now_ms: int, ticks_diff) -> bool:
        if ticks_diff(now_ms, self.last_refresh_ms) >= REFRESH_PERIOD_MS:
            self.last_refresh_ms = now_ms
            return True
        return False

    def prepare_row_packet(self, row_idx: int) -> bytearray:
        """Populate tx_buf in exact [row_register, mask] order without allocation."""
        self.tx_buf[0] = REG_ROW_FIRST + row_idx
        self.tx_buf[1] = self.fb[row_idx]
        return self.tx_buf
