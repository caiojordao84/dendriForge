# Pure capacitive-soil-moisture irrigation logic for MPY-011 (MCU-agnostic).
# Demonstrates Final[int] annotations, two-point inverted ADC calibration [0..100]%,
# deadband/hysteresis control, min/max pump timers, and fault lockout.

try:
    from typing import Final
except ImportError:  # MicroPython firmware without typing module
    class _FinalType:
        def __getitem__(self, item):
            return item

    Final = _FinalType()

TICKS_PERIOD: Final[int] = 1 << 30
TICKS_MAX: Final[int] = TICKS_PERIOD - 1
TICKS_HALFPERIOD: Final[int] = 1 << 29

ADC_MAX_COUNTS: Final[int] = 1023

CAL_DRY_COUNTS: Final[int] = 900
CAL_WET_COUNTS: Final[int] = 200
CAL_DRY_PCT: Final[int] = 0
CAL_WET_PCT: Final[int] = 100

DRY_THRESHOLD_PCT: Final[int] = 50
WET_THRESHOLD_PCT: Final[int] = 80
SENSOR_FAULT_MIN: Final[int] = 10
SENSOR_FAULT_MAX: Final[int] = 1010

READ_PERIOD_MS: Final[int] = 1000
PUMP_MIN_ON_MS: Final[int] = 2000
PUMP_MAX_ON_MS: Final[int] = 30000


def ticks_diff_30(end: int, start: int) -> int:
    """Return the signed difference on a 30-bit tick ring."""
    return ((end - start + TICKS_HALFPERIOD) & TICKS_MAX) - TICKS_HALFPERIOD


def calibrate_moisture(raw: int) -> int:
    """Map the inverse ADC response to moisture in the range 0–100%."""
    if raw <= CAL_WET_COUNTS:
        return CAL_WET_PCT
    if raw >= CAL_DRY_COUNTS:
        return CAL_DRY_PCT

    span_counts = CAL_DRY_COUNTS - CAL_WET_COUNTS
    span_pct = CAL_WET_PCT - CAL_DRY_PCT
    offset = raw - CAL_WET_COUNTS
    pct = CAL_WET_PCT - ((offset * span_pct) // span_counts)

    if pct < 0:
        return 0
    if pct > 100:
        return 100
    return pct


def is_sensor_fault(raw: int) -> bool:
    """Return True for a short circuit below 10 counts or an open circuit above 1010."""
    return (raw < SENSOR_FAULT_MIN) or (raw > SENSOR_FAULT_MAX)


class IrrigationController:
    def __init__(self, now_ms: int = 0) -> None:
        self.raw_adc = 0
        self.moisture_pct = 0
        self.pump_on = False
        self.sensor_fault = False
        self.max_on_lockout = False
        self.last_read_ms = now_ms
        self.pump_on_ms = now_ms
        self.pump_total_on_ms = 0
        self.consecutive_faults = 0
        self._has_read = False

    def reset_lockout(self) -> None:
        self.max_on_lockout = False

    def sample_due(self, now_ms: int, ticks_diff_fn=ticks_diff_30) -> bool:
        return not self._has_read or ticks_diff_fn(now_ms, self.last_read_ms) >= READ_PERIOD_MS

    def step(self, now_ms: int, raw_counts: int, ticks_diff_fn=ticks_diff_30) -> tuple:
        if not self.sample_due(now_ms, ticks_diff_fn):
            return (self.pump_on, self.sensor_fault, False)

        self._has_read = True
        self.last_read_ms = now_ms
        self.raw_adc = raw_counts

        if is_sensor_fault(raw_counts):
            self.sensor_fault = True
            self.consecutive_faults += 1
            if self.pump_on:
                elapsed_on = ticks_diff_fn(now_ms, self.pump_on_ms)
                if elapsed_on > 0:
                    self.pump_total_on_ms += elapsed_on
                self.pump_on = False
            return (self.pump_on, self.sensor_fault, True)

        self.sensor_fault = False
        self.consecutive_faults = 0
        self.moisture_pct = calibrate_moisture(raw_counts)

        if self.moisture_pct >= WET_THRESHOLD_PCT:
            self.max_on_lockout = False

        if not self.pump_on:
            if (not self.max_on_lockout) and (self.moisture_pct < DRY_THRESHOLD_PCT):
                self.pump_on = True
                self.pump_on_ms = now_ms
        else:
            on_elapsed = ticks_diff_fn(now_ms, self.pump_on_ms)
            if on_elapsed >= PUMP_MAX_ON_MS:
                self.pump_on = False
                self.max_on_lockout = True
                if on_elapsed > 0:
                    self.pump_total_on_ms += on_elapsed
            elif (self.moisture_pct >= WET_THRESHOLD_PCT) and (on_elapsed >= PUMP_MIN_ON_MS):
                self.pump_on = False
                if on_elapsed > 0:
                    self.pump_total_on_ms += on_elapsed

        return (self.pump_on, self.sensor_fault, True)
