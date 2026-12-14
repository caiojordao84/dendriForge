# MPY-006: Four-digit multiplexed seven-segment display.
# Segments a through g and dp use GPIO2–9. Digits D0–D3 use GPIO10–13.
# Blank all digits before updating the segments and enabling one digit.

from micropython import const
from machine import Pin
import time

from seven_seg_core import (
    BYTE_MASK as _CORE_BYTE_MASK,
    DIGIT_IDX_MASK as _CORE_DIGIT_IDX_MASK,
    DIGIT_PIN_NUMS,
    DP_MASK as _CORE_DP_MASK,
    HEARTBEAT_PERIOD_MS as _CORE_HB_MS,
    SCAN_PERIOD_MS as _CORE_SCAN_MS,
    SEG_PIN_NUMS,
    SevenSegScanner,
)

COMMON_ANODE = False
DIGIT_ACTIVE_HIGH = True

SCAN_PERIOD_MS = const(4)
HEARTBEAT_PERIOD_MS = const(500)
DP_MASK = const(1 << 7)
BYTE_MASK = const(0xFF)
DIGIT_IDX_MASK = const(0x03)

assert _CORE_SCAN_MS == SCAN_PERIOD_MS
assert _CORE_HB_MS == HEARTBEAT_PERIOD_MS
assert _CORE_DP_MASK == DP_MASK
assert _CORE_BYTE_MASK == BYTE_MASK
assert _CORE_DIGIT_IDX_MASK == DIGIT_IDX_MASK


class SevenSegMux:
    """Drive four multiplexed digits without ghosting."""

    def __init__(
        self,
        seg_pin_nums=SEG_PIN_NUMS,
        digit_pin_nums=DIGIT_PIN_NUMS,
        common_anode: bool = COMMON_ANODE,
        digit_active_high: bool = DIGIT_ACTIVE_HIGH,
    ):
        self.common_anode = bool(common_anode)
        self.digit_on = 1 if digit_active_high else 0
        self.digit_off = 0 if digit_active_high else 1
        seg_init = 1 if self.common_anode else 0

        # Initialize the digit selectors first so all digits start blanked.
        self.digit_pins = tuple(Pin(p, Pin.OUT, value=self.digit_off) for p in digit_pin_nums)
        self.seg_pins = tuple(Pin(p, Pin.OUT, value=seg_init) for p in seg_pin_nums)
        self.scanner = SevenSegScanner(
            now_ms=time.ticks_ms(),
            common_anode=self.common_anode,
            digit_active_high=digit_active_high,
        )

    def set_value(self, value: int, dp_digit: int = -1) -> None:
        self.scanner.set_value(value, dp_digit=dp_digit)

    def _blank_all_digits(self) -> None:
        for pin in self.digit_pins:
            pin.value(self.digit_off)

    def _write_segments(self, out_mask: int) -> None:
        for i in range(8):
            bit_val = (out_mask >> i) & 0x01
            self.seg_pins[i].value(bit_val)

    def _enable_single_digit(self, digit_index: int) -> None:
        digit_mask = 1 << digit_index
        for i in range(4):
            is_selected = (digit_mask >> i) & 0x01
            self.digit_pins[i].value(self.digit_on if is_selected else self.digit_off)

    def refresh_once(self) -> tuple:
        idx, digit_val, out_mask = self.scanner.refresh_once()
        self._blank_all_digits()
        self._write_segments(out_mask)
        self._enable_single_digit(idx)
        return (idx, digit_val, out_mask)

    def step(self, now_ms: int):
        scanner = self.scanner
        if time.ticks_diff(now_ms, scanner.last_hb_ms) >= HEARTBEAT_PERIOD_MS:
            scanner.last_hb_ms = now_ms
            scanner.heartbeat_state = not scanner.heartbeat_state

        if time.ticks_diff(now_ms, scanner.last_scan_ms) >= SCAN_PERIOD_MS:
            scanner.last_scan_ms = now_ms
            return self.refresh_once()

        return None


_display = None


def setup(
    common_anode: bool = COMMON_ANODE,
    digit_active_high: bool = DIGIT_ACTIVE_HIGH,
    initial_value: int = 0,
    dp_digit: int = -1,
) -> None:
    """Initialize the digit and segment pins and set the starting value."""
    global _display
    _display = SevenSegMux(
        common_anode=common_anode,
        digit_active_high=digit_active_high,
    )
    _display.set_value(initial_value, dp_digit=dp_digit)


def set_value(value: int, dp_digit: int = -1) -> None:
    if _display is not None:
        _display.set_value(value, dp_digit=dp_digit)


def loop():
    """Advance the display scan using time.ticks_ms()."""
    if _display is None:
        return None
    return _display.step(time.ticks_ms())


def get_display():
    return _display
