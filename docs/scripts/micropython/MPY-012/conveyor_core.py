# Pure conveyor belt piece-counting logic for MPY-012 (MCU-agnostic).
# Demonstrates if/elif/else, dictionary state dispatch, rising-edge detection
# on prolonged pulses, and batch-limit (STORAGE_MAX) lockout.

TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALFPERIOD = 1 << 29

STATE_IDLE = 0
STATE_RUNNING = 1
STATE_BATCH_FULL = 2
STATE_FAULT = 3

STORAGE_MAX = 15
SCAN_PERIOD_MS = 20


def ticks_diff_30(end: int, start: int) -> int:
    """Return the signed difference on a 30-bit tick ring."""
    return ((end - start + TICKS_HALFPERIOD) & TICKS_MAX) - TICKS_HALFPERIOD


def rising_edge(current: bool, prev: bool) -> tuple:
    """Detect one rising edge per pulse and return (edge, new_prev)."""
    curr = bool(current)
    return (curr and (not prev), curr)


def _handle_idle(conv, _edge_in: bool, _edge_out: bool) -> int:
    if conv.start_pressed and (not conv.stop_active) and conv.emergency_ok:
        if conv.piece_count >= STORAGE_MAX:
            return STATE_BATCH_FULL
        else:
            return STATE_RUNNING
    return STATE_IDLE


def _handle_running(conv, edge_in: bool, edge_out: bool) -> int:
    if conv.stop_active:
        return STATE_IDLE
    if edge_in and (conv.piece_count < STORAGE_MAX):
        conv.piece_count += 1
    if edge_out and (conv.piece_count > 0):
        conv.piece_count -= 1

    if conv.piece_count >= STORAGE_MAX:
        return STATE_BATCH_FULL
    else:
        return STATE_RUNNING


def _handle_batch_full(conv, _edge_in: bool, edge_out: bool) -> int:
    if conv.stop_active:
        return STATE_IDLE
    if edge_out and (conv.piece_count > 0):
        conv.piece_count -= 1

    if conv.piece_count < STORAGE_MAX:
        return STATE_RUNNING
    else:
        return STATE_BATCH_FULL


def _handle_fault(conv, _edge_in: bool, _edge_out: bool) -> int:
    if conv.emergency_ok and conv.reset_pressed:
        return STATE_IDLE
    else:
        return STATE_FAULT


def _handle_unknown(_conv, _edge_in: bool, _edge_out: bool) -> int:
    return STATE_FAULT


STATE_HANDLERS = {
    STATE_IDLE: _handle_idle,
    STATE_RUNNING: _handle_running,
    STATE_BATCH_FULL: _handle_batch_full,
    STATE_FAULT: _handle_fault,
}


def compute_outputs(state: int, piece_count: int) -> tuple:
    """Return (motor1, motor2, light_green, light_red, light_alarm)."""
    storage_empty = piece_count <= 0
    if (state == STATE_IDLE) or (state == STATE_FAULT):
        return (False, False, False, True, state == STATE_FAULT)
    elif state == STATE_RUNNING:
        return (True, not storage_empty, True, False, False)
    elif state == STATE_BATCH_FULL:
        return (False, not storage_empty, True, False, True)
    else:
        return (False, False, False, True, True)


class ConveyorController:
    def __init__(self, now_ms: int = 0) -> None:
        self.state = STATE_IDLE
        self.piece_count = 0
        self.sensor_in_prev = False
        self.sensor_out_prev = False
        self.start_pressed = False
        self.start_held = False
        self.reset_held = False
        self.stop_active = False
        self.emergency_ok = True
        self.reset_pressed = False
        self.last_scan_ms = now_ms
        self._has_scanned = False

    def step(
        self,
        now_ms: int,
        sensor_in: bool,
        sensor_out: bool,
        start_pb: bool,
        stop_active: bool,
        emergency_ok: bool,
        reset_pb: bool,
        ticks_diff_fn=ticks_diff_30,
    ) -> tuple:
        scan_due = not self._has_scanned or ticks_diff_fn(now_ms, self.last_scan_ms) >= SCAN_PERIOD_MS
        if not scan_due and emergency_ok and not stop_active:
            return (self.state, self.piece_count, compute_outputs(self.state, self.piece_count), False)

        self._has_scanned = True
        self.last_scan_ms = now_ms

        edge_in, self.sensor_in_prev = rising_edge(sensor_in, self.sensor_in_prev)
        edge_out, self.sensor_out_prev = rising_edge(sensor_out, self.sensor_out_prev)

        self.start_pressed = bool(start_pb) and not self.start_held
        self.reset_pressed = bool(reset_pb) and not self.reset_held
        self.start_held = bool(start_pb)
        self.reset_held = bool(reset_pb)
        self.stop_active = bool(stop_active)
        self.emergency_ok = bool(emergency_ok)

        if not self.emergency_ok:
            self.state = STATE_FAULT

        if self.reset_pressed and self.emergency_ok and self.state in (STATE_IDLE, STATE_FAULT):
            self.piece_count = 0

        handler = STATE_HANDLERS.get(self.state, _handle_unknown)
        self.state = handler(self, edge_in, edge_out)

        return (self.state, self.piece_count, compute_outputs(self.state, self.piece_count), True)
