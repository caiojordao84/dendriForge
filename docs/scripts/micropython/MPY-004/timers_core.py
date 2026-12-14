"""Board-independent IEC 61131-3 cyclic timers (TP, TON, TOF) with 30-bit tick math."""

TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALF = TICKS_PERIOD >> 1

TP_HORN_PT_MS = 2_000
TON_PUMP_PT_MS = 3_000
TOF_EXHAUST_PT_MS = 5_000


def ticks_diff(now_ms: int, start_ms: int) -> int:
    """Compute signed elapsed ms on a 30-bit ring with explicit operator precedence."""
    return ((now_ms - start_ms + TICKS_HALF) & TICKS_MAX) - TICKS_HALF


def ticks_add(base_ms: int, delta_ms: int) -> int:
    """Advance a timestamp modulo the 30-bit MicroPython tick ring."""
    return (base_ms + delta_ms) & TICKS_MAX


class IecTimer:
    """Common state and reset/telemetry interface for IEC 61131-3 timers."""

    def __init__(self, pt_ms: int):
        if pt_ms < 0:
            raise ValueError("Preset time PT must be non-negative")
        self.pt_ms = int(pt_ms)
        self.q = False
        self.et_ms = 0
        self._start_ms = 0
        self._running = False
        self._prev_in = False

    def reset(self) -> None:
        self.q = False
        self.et_ms = 0
        self._start_ms = 0
        self._running = False
        self._prev_in = False

    @property
    def Q(self) -> bool:
        return self.q

    @property
    def ET(self) -> int:
        return self.et_ms


class TP(IecTimer):
    """Non-retriggerable Pulse Timer (Q rises immediately for fixed duration PT)."""

    def step(self, in_sig: bool, now_ms: int) -> bool:
        sig = bool(in_sig)
        rising = sig and (not self._prev_in)
        self._prev_in = sig

        if (not self._running) and rising and (self.pt_ms > 0):
            self._start_ms = now_ms
            self._running = True
            self.q = True
            self.et_ms = 0
            return True

        if self._running:
            elapsed = ticks_diff(now_ms, self._start_ms)
            if elapsed >= self.pt_ms:
                self._running = False
                self.q = False
                self.et_ms = self.pt_ms if sig else 0
            else:
                self.q = True
                self.et_ms = elapsed if elapsed > 0 else 0
        else:
            self.q = False
            if not sig:
                self.et_ms = 0

        return self.q


class TON(IecTimer):
    """On-Delay Timer (Q rises after IN stays True continuously for PT)."""

    def step(self, in_sig: bool, now_ms: int) -> bool:
        sig = bool(in_sig)
        rising = sig and (not self._prev_in)
        self._prev_in = sig

        if not sig:
            self._running = False
            self.q = False
            self.et_ms = 0
            return False

        if rising:
            if self.pt_ms == 0:
                self._running = False
                self.q = True
                self.et_ms = 0
            else:
                self._start_ms = now_ms
                self._running = True
                self.q = False
                self.et_ms = 0
            return self.q

        if self._running:
            elapsed = ticks_diff(now_ms, self._start_ms)
            if elapsed >= self.pt_ms:
                self._running = False
                self.q = True
                self.et_ms = self.pt_ms
            else:
                self.q = False
                self.et_ms = elapsed if elapsed > 0 else 0

        return self.q


class TOF(IecTimer):
    """Off-Delay Timer (Q falls only after IN stays False continuously for PT)."""

    def step(self, in_sig: bool, now_ms: int) -> bool:
        sig = bool(in_sig)
        falling = (not sig) and self._prev_in
        self._prev_in = sig

        if sig:
            self._running = False
            self.q = True
            self.et_ms = 0
            return True

        if falling:
            if self.pt_ms == 0:
                self._running = False
                self.q = False
                self.et_ms = 0
            else:
                self._start_ms = now_ms
                self._running = True
                self.q = True
                self.et_ms = 0
            return self.q

        if self._running:
            elapsed = ticks_diff(now_ms, self._start_ms)
            if elapsed >= self.pt_ms:
                self._running = False
                self.q = False
                self.et_ms = self.pt_ms
            else:
                self.q = True
                self.et_ms = elapsed if elapsed > 0 else 0

        return self.q


class PaintBoothController:
    """Chained TP (horn) + TON (pump) + TOF (exhaust purge) booth controller."""

    def __init__(self):
        self.horn_tp = TP(TP_HORN_PT_MS)
        self.pump_ton = TON(TON_PUMP_PT_MS)
        self.exhaust_tof = TOF(TOF_EXHAUST_PT_MS)

    def reset(self) -> None:
        self.horn_tp.reset()
        self.pump_ton.reset()
        self.exhaust_tof.reset()

    def step(self, start_cmd: bool, emergency_stop: bool, now_ms: int) -> tuple:
        """Advance all three IEC timers respecting NC Emergency_Stop precedence."""
        if not emergency_stop:
            self.horn_tp.reset()
            pump_q = self.pump_ton.step(False, now_ms)
            exhaust_q = self.exhaust_tof.step(pump_q, now_ms)
            return (False, pump_q, exhaust_q)

        effective_start = bool(start_cmd) and bool(emergency_stop)
        horn_q = self.horn_tp.step(effective_start, now_ms)
        pump_q = self.pump_ton.step(effective_start, now_ms)
        exhaust_q = self.exhaust_tof.step(pump_q, now_ms)
        return (horn_q, pump_q, exhaust_q)

    def get_outputs(self) -> tuple:
        return (self.horn_tp.q, self.pump_ton.q, self.exhaust_tof.q)

    def get_elapsed_ms(self) -> tuple:
        return (self.horn_tp.et_ms, self.pump_ton.et_ms, self.exhaust_tof.et_ms)
