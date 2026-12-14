# Portable periodic timer abstraction for MPY-027 (MCU-agnostic).
# Supports both MicroPython 30-bit ticks_diff polling and IRQ Timer handoff.

TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALFPERIOD = 1 << 29


def ticks_diff_30(end: int, start: int) -> int:
    """Compute modular difference in MicroPython's 30-bit tick ring."""
    return ((end - start + TICKS_HALFPERIOD) & TICKS_MAX) - TICKS_HALFPERIOD


class PlatformTimer:
    """Rollover-safe periodic scheduler paired optionally with hardware Timer IRQ."""

    def __init__(self, period_ms: int = 10, now_ms: int = 0) -> None:
        self.period_ms = int(period_ms)
        self.last_tick_ms = now_ms
        self.due_flag = False

    def reset(self, now_ms: int = 0) -> None:
        self.last_tick_ms = now_ms
        self.due_flag = False

    def mark_due(self) -> None:
        """Minimal ISR-safe notification invoked by machine.Timer callback."""
        self.due_flag = True

    def consume_due(self, now_ms: int) -> bool:
        if not self.due_flag:
            return False
        self.due_flag = False
        self.last_tick_ms = now_ms
        return True

    def poll(self, now_ms: int, ticks_diff_fn=ticks_diff_30) -> bool:
        """Return True at fixed period_ms intervals across 30-bit tick wrap."""
        if ticks_diff_fn(now_ms, self.last_tick_ms) < self.period_ms:
            return False
        if not self.consume_due(now_ms):
            self.last_tick_ms = now_ms
        return True
