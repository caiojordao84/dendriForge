"""Board-independent non-blocking button debounce and uint16 inspection counter."""

DEBOUNCE_MS = 50
UINT16_MASK = 0xFFFF

TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALF = TICKS_PERIOD >> 1


def ticks_diff_30(now_ms: int, start_ms: int) -> int:
    """Compute signed elapsed ms on the 30-bit MicroPython tick ring."""
    return ((now_ms - start_ms + TICKS_HALF) & TICKS_MAX) - TICKS_HALF


class ButtonState:
    """Mutable debounce filter state mutated exclusively by object reference."""

    def __init__(self, debounce_ms: int = DEBOUNCE_MS, now_ms: int = 0):
        self.debounce_ms = int(debounce_ms)
        self.last_raw = False
        self.stable_state = False
        self.last_change_ms = int(now_ms)

    def reset(self, now_ms: int = 0) -> None:
        self.last_raw = False
        self.stable_state = False
        self.last_change_ms = int(now_ms)


class CounterState:
    """Unsigned 16-bit inspection count and click statistics."""

    def __init__(self):
        self.count = 0
        self.total_clicks = 0
        self.undo_clicks = 0

    def reset(self) -> None:
        self.count = 0
        self.total_clicks = 0
        self.undo_clicks = 0


def debounce_update(
    btn_ref: ButtonState,
    raw_pressed: bool,
    now_ms: int,
    ticks_diff=ticks_diff_30,
) -> bool:
    """Filter bounce and return True only on a stable False -> True press transition."""
    raw = bool(raw_pressed)

    if raw != btn_ref.last_raw:
        btn_ref.last_raw = raw
        btn_ref.last_change_ms = now_ms
        return False

    if (raw != btn_ref.stable_state) and (
        ticks_diff(now_ms, btn_ref.last_change_ms) >= btn_ref.debounce_ms
    ):
        btn_ref.stable_state = raw
        return raw

    return False


def update_counter(counter_ref: CounterState, add_click: bool, undo_click: bool) -> int:
    """Apply uint16 masked increments and underflow-safe decrements by reference."""
    if add_click:
        counter_ref.count += 1
        counter_ref.count &= UINT16_MASK
        counter_ref.total_clicks += 1

    if undo_click:
        if counter_ref.count > 0:
            counter_ref.count -= 1
        counter_ref.undo_clicks += 1

    return counter_ref.count
