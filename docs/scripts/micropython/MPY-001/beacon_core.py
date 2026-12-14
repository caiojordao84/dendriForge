"""Board-independent logic for two industrial beacon profiles."""

PROFILE_A = 1
PROFILE_B = 2


class Beacon:
    def __init__(self, profile: int, now_ms: int):
        if profile == PROFILE_A:
            self._active_high = True
            self._half_period_ms = 500
        elif profile == PROFILE_B:
            self._active_high = False
            self._half_period_ms = 200
        else:
            raise ValueError("Invalid beacon profile")
        self._on = False
        self._last_boundary_ms = now_ms

    def level(self) -> int:
        """Return the physical output level for the current logical state."""
        return 1 if self._on == self._active_high else 0

    def advance(self, now_ms: int, ticks_diff, ticks_add) -> bool:
        """Advance to the sampled time. Return true only if the output changes."""
        elapsed_ms = ticks_diff(now_ms, self._last_boundary_ms)
        half_periods = elapsed_ms // self._half_period_ms
        if half_periods <= 0:
            return False

        # Keep the original cadence when a scan is late. Skip unobservable edges.
        self._last_boundary_ms = ticks_add(
            self._last_boundary_ms, half_periods * self._half_period_ms
        )
        if half_periods % 2 == 0:
            return False

        self._on = not self._on
        return True
