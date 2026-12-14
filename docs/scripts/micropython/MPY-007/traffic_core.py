# Pure traffic-light controller logic for MPY-007 (MCU-agnostic, MicroPython 1.29.0).
# Demonstrates bool, True/False, and, or, not, chained vs explicit comparisons,
# and short-circuit evaluation with strict break-before-make LED transitions.

TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALFPERIOD = 1 << 29

PHASE_ALL_RED_TO_R1 = 0
PHASE_R1_GREEN = 1
PHASE_R1_YELLOW = 2
PHASE_ALL_RED_TO_R2 = 3
PHASE_R2_GREEN = 4
PHASE_R2_YELLOW = 5

CROSS_NONE = 0
CROSS_PED1 = 1
CROSS_PED2 = 2

# 10-bit LED bitmasks (bits 0..9 match LED_PIN_NUMS order in board adapter).
M_R1_GREEN = 0x001
M_R1_YELLOW = 0x002
M_R1_RED = 0x004
M_R2_GREEN = 0x008
M_R2_YELLOW = 0x010
M_R2_RED = 0x020
M_PED1_GREEN = 0x040
M_PED1_RED = 0x080
M_PED2_GREEN = 0x100
M_PED2_RED = 0x200
ALL_LED_MASK = 0x3FF
M_ALL_RED = M_R1_RED | M_R2_RED | M_PED1_RED | M_PED2_RED

MIN_GREEN_MS = 1000
MAX_GREEN_MS = 5000
ALL_RED_MS = 250
MAX_MODULATION_COUNT = 10
ADC_MAX_U16 = 65535


def ticks_diff_30(end: int, start: int) -> int:
    """Return the signed difference on a 30-bit tick ring."""
    return ((end - start + TICKS_HALFPERIOD) & TICKS_MAX) - TICKS_HALFPERIOD


def scale_u16(raw: int, maximum: int) -> int:
    """Scale the 16-bit ADC reading into [0, maximum], clamping both ends."""
    if not (0 <= raw <= ADC_MAX_U16):
        return 0 if raw < 0 else maximum
    return (raw * maximum + (ADC_MAX_U16 // 2)) // ADC_MAX_U16


def green_duration_from_adc(adc_raw: int) -> int:
    return MIN_GREEN_MS + scale_u16(adc_raw, MAX_GREEN_MS - MIN_GREEN_MS)


def modulation_count_from_adc(adc_raw: int) -> int:
    return scale_u16(adc_raw, MAX_MODULATION_COUNT)


def in_shortenable_window_chained(elapsed_ms: int, duration_ms: int) -> bool:
    """Use a chained comparison for [MIN_GREEN_MS, duration_ms)."""
    return MIN_GREEN_MS <= elapsed_ms < duration_ms


def in_shortenable_window_explicit(elapsed_ms: int, duration_ms: int) -> bool:
    """Express the same interval using separate comparisons."""
    return (elapsed_ms >= MIN_GREEN_MS) and (elapsed_ms < duration_ms)


def modulated_on(count: int, duration_ms: int, elapsed_ms: int) -> bool:
    """Use short-circuit evaluation before dividing to calculate the duty cycle."""
    return (
        count == 0
        or (
            duration_ms > 0
            and (2 * count) <= duration_ms
            and ((elapsed_ms * (2 * count) // duration_ms) % 2) == 0
        )
    )


def has_conflict(mask: int) -> bool:
    """Detect conflicting green indications for vehicles or pedestrians."""
    road1_active = (mask & (M_R1_GREEN | M_R1_YELLOW)) != 0
    road2_active = (mask & (M_R2_GREEN | M_R2_YELLOW)) != 0
    ped1_walk = (mask & M_PED1_GREEN) != 0
    ped2_walk = (mask & M_PED2_GREEN) != 0
    return (
        (road1_active and road2_active)
        or (ped1_walk and ped2_walk)
        or (road1_active and ped1_walk)
        or (road2_active and ped2_walk)
    )


def compute_mask_diff(current_mask: int, target_mask: int) -> tuple:
    """Return (falling, rising) masks in break-before-make order."""
    falling = current_mask & (~target_mask & ALL_LED_MASK)
    rising = target_mask & (~current_mask & ALL_LED_MASK)
    return (falling, rising)


class TrafficController:
    def __init__(self, now_ms: int = 0) -> None:
        self.phase = PHASE_ALL_RED_TO_R1
        self.phase_started_ms = now_ms
        self.phase_duration_ms = ALL_RED_MS
        self.cycle_green_ms = MIN_GREEN_MS
        self.yellow_blinks = 0
        self.buzzer_beeps = 0
        self.active_crossing = CROSS_NONE
        self.ped1_requested = False
        self.ped2_requested = False
        self.ped1_prev_pressed = False
        self.ped2_prev_pressed = False
        self.current_mask = 0
        self.active_buzzer = CROSS_NONE
        self.fault = False
        self.reset(now_ms)

    def reset(self, now_ms: int = 0) -> tuple:
        self.phase = PHASE_ALL_RED_TO_R1
        self.phase_started_ms = now_ms
        self.phase_duration_ms = ALL_RED_MS
        self.cycle_green_ms = MIN_GREEN_MS
        self.yellow_blinks = 0
        self.buzzer_beeps = 0
        self.active_crossing = CROSS_NONE
        self.ped1_requested = False
        self.ped2_requested = False
        self.ped1_prev_pressed = False
        self.ped2_prev_pressed = False
        self.current_mask = 0
        self.active_buzzer = CROSS_NONE
        self.fault = False
        return self._apply_mask(M_ALL_RED, CROSS_NONE)

    def poll_buttons(self, ped1_pressed: bool, ped2_pressed: bool) -> None:
        if ped1_pressed and (not self.ped1_prev_pressed) and (self.active_crossing != CROSS_PED1):
            self.ped1_requested = True
        if ped2_pressed and (not self.ped2_prev_pressed) and (self.active_crossing != CROSS_PED2):
            self.ped2_requested = True
        self.ped1_prev_pressed = bool(ped1_pressed)
        self.ped2_prev_pressed = bool(ped2_pressed)

    def _enter_phase(
        self,
        next_phase: int,
        now_ms: int,
        adc_green: int,
        adc_yellow: int,
        adc_buzzer: int,
    ) -> None:
        self.phase = next_phase
        self.phase_started_ms = now_ms
        self.active_crossing = CROSS_NONE
        self.yellow_blinks = 0
        self.buzzer_beeps = 0
        self.phase_duration_ms = ALL_RED_MS

        if (next_phase == PHASE_R1_GREEN) or (next_phase == PHASE_R2_GREEN):
            self.cycle_green_ms = green_duration_from_adc(adc_green)
            self.phase_duration_ms = self.cycle_green_ms
            if (next_phase == PHASE_R1_GREEN) and self.ped2_requested:
                self.active_crossing = CROSS_PED2
                self.ped2_requested = False
                self.buzzer_beeps = modulation_count_from_adc(adc_buzzer)
            elif (next_phase == PHASE_R2_GREEN) and self.ped1_requested:
                self.active_crossing = CROSS_PED1
                self.ped1_requested = False
                self.buzzer_beeps = modulation_count_from_adc(adc_buzzer)
        elif (next_phase == PHASE_R1_YELLOW) or (next_phase == PHASE_R2_YELLOW):
            self.phase_duration_ms = self.cycle_green_ms // 2
            self.yellow_blinks = modulation_count_from_adc(adc_yellow)

    def should_advance(self, elapsed_ms: int) -> bool:
        if elapsed_ms >= self.phase_duration_ms:
            return True
        if (not in_shortenable_window_explicit(elapsed_ms, self.phase_duration_ms)) or (
            self.active_crossing != CROSS_NONE
        ):
            return False
        shorten_r1 = (self.phase == PHASE_R1_GREEN) and self.ped1_requested
        shorten_r2 = (self.phase == PHASE_R2_GREEN) and self.ped2_requested
        return shorten_r1 or shorten_r2

    def _apply_mask(self, target_mask: int, target_buzzer: int) -> tuple:
        if self.fault or has_conflict(target_mask):
            self.fault = True
            target_mask = M_ALL_RED
            target_buzzer = CROSS_NONE

        falling, rising = compute_mask_diff(self.current_mask, target_mask)
        self.current_mask = target_mask
        self.active_buzzer = target_buzzer
        return (self.current_mask, falling, rising, self.active_buzzer, self.fault)

    def inject_mask(self, mask: int) -> tuple:
        """Inject an output mask to test conflict detection."""
        return self._apply_mask(mask, CROSS_NONE)

    def _render_state(self, elapsed_ms: int) -> tuple:
        target_mask = M_ALL_RED
        target_buzzer = CROSS_NONE

        if self.phase == PHASE_R1_GREEN:
            ped2_mask = M_PED2_GREEN if (self.active_crossing == CROSS_PED2) else M_PED2_RED
            target_mask = M_R1_GREEN | M_R2_RED | M_PED1_RED | ped2_mask
            on = modulated_on(self.buzzer_beeps, self.phase_duration_ms, elapsed_ms)
            if on and (not self.fault):
                target_buzzer = self.active_crossing
        elif self.phase == PHASE_R2_GREEN:
            ped1_mask = M_PED1_GREEN if (self.active_crossing == CROSS_PED1) else M_PED1_RED
            target_mask = M_R1_RED | M_R2_GREEN | ped1_mask | M_PED2_RED
            on = modulated_on(self.buzzer_beeps, self.phase_duration_ms, elapsed_ms)
            if on and (not self.fault):
                target_buzzer = self.active_crossing
        elif self.phase == PHASE_R1_YELLOW:
            on = modulated_on(self.yellow_blinks, self.phase_duration_ms, elapsed_ms)
            target_mask = M_R2_RED | M_PED1_RED | M_PED2_RED | (M_R1_YELLOW if on else 0)
        elif self.phase == PHASE_R2_YELLOW:
            on = modulated_on(self.yellow_blinks, self.phase_duration_ms, elapsed_ms)
            target_mask = M_R1_RED | M_PED1_RED | M_PED2_RED | (M_R2_YELLOW if on else 0)

        return (target_mask, target_buzzer)

    def step(
        self,
        now_ms: int,
        ped1_pressed: bool,
        ped2_pressed: bool,
        adc_green: int,
        adc_yellow: int,
        adc_buzzer: int,
        ticks_diff_fn=ticks_diff_30,
    ) -> tuple:
        if self.fault:
            return (self.current_mask, 0, 0, CROSS_NONE, True)

        self.poll_buttons(ped1_pressed, ped2_pressed)
        elapsed_ms = ticks_diff_fn(now_ms, self.phase_started_ms)
        if elapsed_ms < 0:
            elapsed_ms = 0

        if self.should_advance(elapsed_ms):
            next_phase = (self.phase + 1) % 6
            self._enter_phase(next_phase, now_ms, adc_green, adc_yellow, adc_buzzer)
            elapsed_ms = 0

        target_mask, target_buzzer = self._render_state(elapsed_ms)
        return self._apply_mask(target_mask, target_buzzer)
