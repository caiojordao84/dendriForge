"""Board-independent multiplexed 7-segment display bitmasks and scan state."""

SCAN_PERIOD_MS = 4
HEARTBEAT_PERIOD_MS = 500

MIN_VALUE = 0
MAX_VALUE = 9999

DP_MASK = 1 << 7
BYTE_MASK = 0xFF
DIGIT_IDX_MASK = 0x03

# Pin tuple tables: segments (a, b, c, d, e, f, g, dp) and digits (D0..D3).
SEG_PIN_NUMS = (2, 3, 4, 5, 6, 7, 8, 9)
DIGIT_PIN_NUMS = (10, 11, 12, 13)

# Active-HIGH 7-segment masks for 0..9 (bit order: dp g f e d c b a).
DIGIT_MASKS = (
    0b0011_1111,  # 0: 0x3F
    0b0000_0110,  # 1: 0x06
    0b0101_1011,  # 2: 0x5B
    0b0100_1111,  # 3: 0x4F
    0b0110_0110,  # 4: 0x66
    0b0110_1101,  # 5: 0x6D
    0b0111_1101,  # 6: 0x7D
    0b0000_0111,  # 7: 0x07
    0b0111_1111,  # 8: 0x7F
    0b0110_1111,  # 9: 0x6F
)


def clamp_value(value: int) -> int:
    """Clamp integer display value to [0, 9999]."""
    if value < MIN_VALUE:
        return MIN_VALUE
    if value > MAX_VALUE:
        return MAX_VALUE
    return value


def split_digits(value: int) -> tuple:
    """Split a clamped value into a 4-tuple (thousands, hundreds, tens, units)."""
    clamped = clamp_value(value)
    d0 = (clamped // 1000) % 10
    d1 = (clamped // 100) % 10
    d2 = (clamped // 10) % 10
    d3 = clamped % 10
    return (d0, d1, d2, d3)


def build_segment_mask(
    digit_val: int,
    show_dp: bool = False,
    toggle_dp: bool = False,
    common_anode: bool = False,
) -> int:
    """Build 8-bit segment mask using |, ^, ~, and & operators."""
    if digit_val < 0 or digit_val > 9:
        raise ValueError("Digit out of range [0..9]")

    pattern = DIGIT_MASKS[digit_val]
    if show_dp:
        pattern |= DP_MASK
    if toggle_dp:
        pattern ^= DP_MASK
    if common_anode:
        return (~pattern) & BYTE_MASK
    return pattern & BYTE_MASK


def extract_segment_bits(out_mask: int) -> tuple:
    """Extract 8 individual bit levels (a..dp) via >> and &."""
    return tuple((out_mask >> i) & 0x01 for i in range(8))


def build_digit_select_bits(digit_index: int, active_high: bool = True) -> tuple:
    """Build 4-digit one-hot pin levels via <<, >>, and &."""
    digit_on = 1 if active_high else 0
    digit_off = 0 if active_high else 1
    digit_mask = 1 << (digit_index & DIGIT_IDX_MASK)
    return tuple(
        digit_on if ((digit_mask >> i) & 0x01) else digit_off for i in range(4)
    )


class SevenSegScanner:
    """Portable 4-digit multiplex scheduler with DP heartbeat."""

    def __init__(
        self,
        now_ms: int = 0,
        common_anode: bool = False,
        digit_active_high: bool = True,
    ):
        self.common_anode = bool(common_anode)
        self.digit_active_high = bool(digit_active_high)
        self.digits = (0, 0, 0, 0)
        self.dp_digit = -1
        self.heartbeat_digit = 3
        self.heartbeat_state = False
        self.active_digit = 0
        self.last_scan_ms = int(now_ms)
        self.last_hb_ms = int(now_ms)

    def set_value(self, value: int, dp_digit: int = -1) -> None:
        self.digits = split_digits(value)
        self.dp_digit = dp_digit

    def refresh_once(self) -> tuple:
        """Compute (digit_index, digit_value, out_mask) and wrap active_digit."""
        idx = self.active_digit
        digit_val = self.digits[idx]
        show_dp = idx == self.dp_digit
        toggle_dp = self.heartbeat_state and (idx == self.heartbeat_digit)

        out_mask = build_segment_mask(
            digit_val,
            show_dp=show_dp,
            toggle_dp=toggle_dp,
            common_anode=self.common_anode,
        )
        self.active_digit = (idx + 1) & DIGIT_IDX_MASK
        return (idx, digit_val, out_mask)

    def step(self, now_ms: int, ticks_diff):
        """Update heartbeat and emit one scan frame every SCAN_PERIOD_MS."""
        if ticks_diff(now_ms, self.last_hb_ms) >= HEARTBEAT_PERIOD_MS:
            self.last_hb_ms = now_ms
            self.heartbeat_state = not self.heartbeat_state

        if ticks_diff(now_ms, self.last_scan_ms) >= SCAN_PERIOD_MS:
            self.last_scan_ms = now_ms
            return self.refresh_once()

        return None
