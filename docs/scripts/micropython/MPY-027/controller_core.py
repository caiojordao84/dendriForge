# Pure portable motor-ramp controller core for MPY-027 (MCU-agnostic).
# Executes identical logical sequencing (permille deadband, ramp, safe reversal,
# and fault latch) while scaling ADC and PWM integers for the active TargetProfile.

from platform_hal import TargetProfile, select_profile
from timer_core import PlatformTimer, ticks_diff_30

CONTROL_PERIOD_MS = 10
DEADBAND_PERMILLE = 50
RAMP_STEP_PERMILLE = 100


def _clamp_int(val: int, lo: int, hi: int) -> int:
    if val < lo:
        return lo
    if val > hi:
        return hi
    return val


def adc_to_permille(raw_adc: int, adc_max: int) -> int:
    """Scale target raw ADC reading into normalized [0..1000] permille."""
    if adc_max <= 0:
        return 0
    clamped = _clamp_int(raw_adc, 0, adc_max)
    scaled = (clamped * 1000 + (adc_max // 2)) // adc_max
    return _clamp_int(scaled, 0, 1000)


def adc_to_millivolts(raw_adc: int, adc_max: int, vref_mv: int) -> int:
    """Convert raw ADC counts into millivolts using target Vref."""
    if adc_max <= 0:
        return 0
    clamped = _clamp_int(raw_adc, 0, adc_max)
    return (clamped * vref_mv + (adc_max // 2)) // adc_max


def scale_duty_raw(logical_permille: int, pwm_max: int) -> int:
    """Scale logical command [0..1000] permille to target PWM resolution."""
    clamped = _clamp_int(logical_permille, 0, 1000)
    scaled = (clamped * pwm_max + 500) // 1000
    return _clamp_int(scaled, 0, pwm_max)


def raw_duty_to_u16(pwm_raw: int, pwm_max: int) -> int:
    """Convert target-resolution PWM counts to MicroPython 16-bit duty_u16."""
    if pwm_max <= 0:
        return 0
    clamped = _clamp_int(pwm_raw, 0, pwm_max)
    return (clamped * 65535 + (pwm_max // 2)) // pwm_max


def apply_deadband_permille(permille: int) -> int:
    return 0 if permille < DEADBAND_PERMILLE else permille


class PortableController:
    def __init__(self, profile: TargetProfile = None, now_ms: int = 0) -> None:
        self.profile = profile if (profile is not None) else select_profile()
        self.timer = PlatformTimer(CONTROL_PERIOD_MS, now_ms)
        self.pwm_channel = 0
        self.tick_count = 0
        self.logical_permille = 0
        self.pwm_raw = 0
        self.pwm_u16 = 0
        self.direction_rev = False
        self.fault_active = False

    def reset(self, now_ms: int = 0) -> None:
        self.timer.reset(now_ms)
        self.pwm_channel = 0
        self.tick_count = 0
        self.logical_permille = 0
        self.pwm_raw = 0
        self.pwm_u16 = 0
        self.direction_rev = False
        self.fault_active = False

    def assign_pwm_channel(self, channel: int) -> bool:
        """Validate PWM channel against target hardware capability."""
        if (channel < 0) or (channel >= self.profile.max_pwm_channels):
            return False
        self.pwm_channel = channel
        return True

    def step(
        self,
        now_ms: int,
        adc_raw: int,
        enable_ok: bool,
        reverse_req: bool,
        ticks_diff_fn=ticks_diff_30,
        timer_triggered: bool = False,
    ) -> tuple:
        """Advance control loop and return (updated, permille, pwm_raw, pwm_u16, rev, fault)."""
        if (not enable_ok) or (adc_raw < 0) or (adc_raw > self.profile.adc_max):
            self.fault_active = True
            self.logical_permille = 0
            self.pwm_raw = 0
            self.pwm_u16 = 0
            self.timer.poll(now_ms, ticks_diff_fn)
            return (True, self.logical_permille, self.pwm_raw, self.pwm_u16, self.direction_rev, True)

        if (not timer_triggered) and (not self.timer.poll(now_ms, ticks_diff_fn)):
            return (False, self.logical_permille, self.pwm_raw, self.pwm_u16, self.direction_rev, self.fault_active)

        self.tick_count += 1
        raw_permille = adc_to_permille(adc_raw, self.profile.adc_max)
        target_permille = apply_deadband_permille(raw_permille)

        if self.fault_active:
            if target_permille == 0:
                self.fault_active = False
            self.logical_permille = 0
            self.pwm_raw = 0
            self.pwm_u16 = 0
            return (True, self.logical_permille, self.pwm_raw, self.pwm_u16, self.direction_rev, self.fault_active)

        if reverse_req != self.direction_rev:
            if self.logical_permille > RAMP_STEP_PERMILLE:
                self.logical_permille -= RAMP_STEP_PERMILLE
            else:
                self.logical_permille = 0
                self.direction_rev = bool(reverse_req)
        elif self.logical_permille < target_permille:
            diff = target_permille - self.logical_permille
            self.logical_permille += RAMP_STEP_PERMILLE if diff > RAMP_STEP_PERMILLE else diff
        elif self.logical_permille > target_permille:
            diff = self.logical_permille - target_permille
            self.logical_permille -= RAMP_STEP_PERMILLE if diff > RAMP_STEP_PERMILLE else diff

        self.pwm_raw = scale_duty_raw(self.logical_permille, self.profile.pwm_max)
        self.pwm_u16 = raw_duty_to_u16(self.pwm_raw, self.profile.pwm_max)
        return (True, self.logical_permille, self.pwm_raw, self.pwm_u16, self.direction_rev, self.fault_active)
