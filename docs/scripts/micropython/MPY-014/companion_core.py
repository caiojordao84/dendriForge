# Pure 5x5 Desk Companion state machine for MPY-014 (MCU-agnostic, MicroPython 1.29.0).
# Demonstrates 1D/2D lists (list[list[int]]), nested iteration, negative indexing
# (frame[-1][-1], REACT_FRAMES[-1], event_log[-1], event_log[-2]), and presence supervision.

TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALFPERIOD = 1 << 29

STATE_IDLE = 0
STATE_REACT = 1
STATE_WARN = 2
STATE_DEEP_SLEEP = 3

# Bench-configurable timers (1 h check-in, 30 s per warning, deep sleep after 3 warnings)
CHECKIN_INTERVAL_MS = 3_600_000
WARN_TIMEOUT_MS = 30_000
MAX_WARNINGS = 3

FRAME_MS_IDLE = 400
FRAME_MS_REACT = 250
FRAME_MS_WARN = 300
FRAME_MS_SLEEP = 800

UNLOCK_PASSWORD = "TECH-2026"

# 2D 5x5 frames (list[list[int]]): bit [4][4] == frame[-1][-1] encodes lock/alert corner
FRAME_IDLE_0: list[list[int]] = [
    [0, 1, 0, 1, 0],
    [0, 1, 0, 1, 0],
    [0, 0, 0, 0, 0],
    [1, 0, 0, 0, 1],
    [0, 1, 1, 1, 0],
]

FRAME_IDLE_1: list[list[int]] = [
    [0, 0, 0, 0, 0],
    [1, 1, 0, 1, 1],
    [0, 0, 0, 0, 0],
    [1, 0, 0, 0, 1],
    [0, 1, 1, 1, 0],
]

FRAME_IDLE_2: list[list[int]] = [
    [0, 0, 1, 0, 1],
    [0, 0, 1, 0, 1],
    [0, 0, 0, 0, 0],
    [1, 0, 0, 0, 1],
    [0, 1, 1, 1, 0],
]

FRAME_REACT_0: list[list[int]] = [
    [0, 1, 0, 1, 0],
    [1, 0, 1, 0, 1],
    [0, 0, 0, 0, 0],
    [1, 0, 0, 0, 1],
    [0, 1, 1, 1, 0],
]

FRAME_REACT_1: list[list[int]] = [
    [1, 0, 1, 0, 1],
    [0, 1, 0, 1, 0],
    [1, 0, 1, 0, 1],
    [0, 1, 1, 1, 0],
    [0, 0, 1, 0, 0],
]

FRAME_WARN_0: list[list[int]] = [
    [0, 0, 1, 0, 0],
    [0, 0, 1, 0, 0],
    [0, 0, 1, 0, 0],
    [0, 0, 0, 0, 0],
    [0, 0, 1, 0, 1],
]

FRAME_WARN_1: list[list[int]] = [
    [1, 1, 0, 1, 1],
    [1, 1, 0, 1, 1],
    [1, 1, 0, 1, 1],
    [1, 1, 1, 1, 1],
    [1, 1, 0, 1, 0],
]

FRAME_SLEEP_0: list[list[int]] = [
    [0, 0, 0, 0, 0],
    [1, 1, 0, 1, 1],
    [0, 0, 0, 0, 0],
    [0, 1, 1, 1, 0],
    [0, 0, 0, 0, 1],
]

FRAME_SLEEP_1: list[list[int]] = [
    [0, 0, 0, 1, 1],
    [0, 0, 0, 1, 0],
    [0, 0, 0, 1, 1],
    [0, 1, 1, 1, 0],
    [0, 0, 0, 0, 1],
]

# 1D lists of 2D frames
IDLE_FRAMES: list[list[list[int]]] = [FRAME_IDLE_0, FRAME_IDLE_1, FRAME_IDLE_2]
REACT_FRAMES: list[list[list[int]]] = [FRAME_REACT_0, FRAME_REACT_1]
WARN_FRAMES: list[list[list[int]]] = [FRAME_WARN_0, FRAME_WARN_1]
SLEEP_FRAMES: list[list[list[int]]] = [FRAME_SLEEP_0, FRAME_SLEEP_1]

STATE_FRAMES = {
    STATE_IDLE: IDLE_FRAMES,
    STATE_REACT: REACT_FRAMES,
    STATE_WARN: WARN_FRAMES,
    STATE_DEEP_SLEEP: SLEEP_FRAMES,
}

STATE_FRAME_MS = {
    STATE_IDLE: FRAME_MS_IDLE,
    STATE_REACT: FRAME_MS_REACT,
    STATE_WARN: FRAME_MS_WARN,
    STATE_DEEP_SLEEP: FRAME_MS_SLEEP,
}


def ticks_diff_30(end: int, start: int) -> int:
    """Return the signed difference on a 30-bit tick ring."""
    return ((end - start + TICKS_HALFPERIOD) & TICKS_MAX) - TICKS_HALFPERIOD


def count_lit_pixels(frame: list[list[int]]) -> int:
    """Count lit pixels by iterating over the 2D frame."""
    total = 0
    for row in frame:
        for pixel in row:
            if pixel != 0:
                total += 1
    return total


def render_frame_ascii(frame: list[list[int]]) -> str:
    """Render the 5×5 frame using '#' and '.'."""
    lines: list[str] = []
    for row in frame:
        chars = ""
        for pixel in row:
            chars += "#" if pixel != 0 else "."
        lines.append(chars)
    return "\n".join(lines)


def corner_status_active(frame: list[list[int]]) -> bool:
    """Return the bottom-right pixel using negative indices."""
    return frame[-1][-1] != 0


class DeskCompanion:
    def __init__(
        self,
        now_ms: int = 0,
        checkin_interval_ms: int = CHECKIN_INTERVAL_MS,
        warn_timeout_ms: int = WARN_TIMEOUT_MS,
        password: str = UNLOCK_PASSWORD,
    ) -> None:
        self.state = STATE_IDLE
        self.frame_idx = 0
        self.warning_count = 0
        self.buzzer_on = False
        self.time_paused = False
        self.prev_btn_pressed = False
        self.last_frame_ms = now_ms
        self.last_checkin_ms = now_ms
        self.warn_started_ms = now_ms
        self.checkin_interval_ms = checkin_interval_ms
        self.warn_timeout_ms = warn_timeout_ms
        self._password = password
        self.event_log: list[str] = ["BOOT_IDLE"]

    def current_frame(self) -> list[list[int]]:
        return STATE_FRAMES[self.state][self.frame_idx]

    def last_event(self) -> str:
        """Return the most recent event using index -1."""
        return self.event_log[-1]

    def previous_event(self):
        """Return the previous event using index -2, or None."""
        if len(self.event_log) < 2:
            return None
        return self.event_log[-2]

    def unlock(self, password: str, now_ms: int = 0) -> bool:
        """Leave DEEP_SLEEP when the password matches."""
        if self.state != STATE_DEEP_SLEEP:
            return False
        if password == self._password:
            self.state = STATE_IDLE
            self.frame_idx = 0
            self.warning_count = 0
            self.buzzer_on = False
            self.time_paused = False
            self.last_checkin_ms = now_ms
            self.last_frame_ms = now_ms
            self.event_log.append("UNLOCK_OK")
            return True
        self.event_log.append("UNLOCK_FAIL")
        return False

    def step(self, now_ms: int, btn_pressed: bool, ticks_diff_fn=ticks_diff_30) -> tuple:
        btn_edge = bool(btn_pressed) and (not self.prev_btn_pressed)
        self.prev_btn_pressed = bool(btn_pressed)

        if self.state == STATE_IDLE:
            self.buzzer_on = False
            if btn_edge:
                self.state = STATE_REACT
                self.frame_idx = 0
                self.warning_count = 0
                self.last_checkin_ms = now_ms
                self.last_frame_ms = now_ms
                self.event_log.append("BTN_REACT")
            elif ticks_diff_fn(now_ms, self.last_checkin_ms) >= self.checkin_interval_ms:
                self.state = STATE_WARN
                self.frame_idx = 0
                self.warning_count += 1
                self.buzzer_on = True
                self.warn_started_ms = now_ms
                self.last_frame_ms = now_ms
                self.event_log.append("WARN_" + str(self.warning_count))
            elif ticks_diff_fn(now_ms, self.last_frame_ms) >= FRAME_MS_IDLE:
                self.frame_idx = (self.frame_idx + 1) % len(IDLE_FRAMES)
                self.last_frame_ms = now_ms

        elif self.state == STATE_REACT:
            self.buzzer_on = False
            if ticks_diff_fn(now_ms, self.last_frame_ms) >= FRAME_MS_REACT:
                self.last_frame_ms = now_ms
                if self.current_frame() == REACT_FRAMES[-1]:
                    self.state = STATE_IDLE
                    self.frame_idx = 0
                    self.warning_count = 0
                    self.last_checkin_ms = now_ms
                    self.event_log.append("REACT_DONE")
                else:
                    self.frame_idx += 1

        elif self.state == STATE_WARN:
            if btn_edge:
                self.state = STATE_REACT
                self.frame_idx = 0
                self.warning_count = 0
                self.buzzer_on = False
                self.last_checkin_ms = now_ms
                self.last_frame_ms = now_ms
                self.event_log.append("WARN_ACK_REACT")
            elif ticks_diff_fn(now_ms, self.warn_started_ms) >= self.warn_timeout_ms:
                if self.warning_count < MAX_WARNINGS:
                    self.warning_count += 1
                    self.warn_started_ms = now_ms
                    self.last_frame_ms = now_ms
                    self.frame_idx = 0
                    self.buzzer_on = True
                    self.event_log.append("WARN_" + str(self.warning_count))
                else:
                    self.state = STATE_DEEP_SLEEP
                    self.frame_idx = 0
                    self.buzzer_on = False
                    self.time_paused = True
                    self.last_frame_ms = now_ms
                    self.event_log.append("ENTER_DEEP_SLEEP")
            elif ticks_diff_fn(now_ms, self.last_frame_ms) >= FRAME_MS_WARN:
                self.last_frame_ms = now_ms
                self.frame_idx = (self.frame_idx + 1) % len(WARN_FRAMES)
                self.buzzer_on = self.frame_idx == 0

        elif self.state == STATE_DEEP_SLEEP:
            self.buzzer_on = False
            self.time_paused = True
            if ticks_diff_fn(now_ms, self.last_frame_ms) >= FRAME_MS_SLEEP:
                self.last_frame_ms = now_ms
                self.frame_idx = (self.frame_idx + 1) % len(SLEEP_FRAMES)

        return (
            self.state,
            self.frame_idx,
            self.current_frame(),
            self.buzzer_on,
            self.warning_count,
        )
