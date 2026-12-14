# MPY-003: Exhaust fan proportional ADC->PWM controller on Raspberry Pi Pico.
# ADC0 = GP26 (read_u16, 0..65535), PWM = GP15 (2.5 kHz, duty_u16 0..65535).

from micropython import const
from machine import ADC, PWM, Pin
import time

from calibration_core import BOARD_PICO, ExhaustCalibrator, PWM_FREQ_HZ

PIN_ADC = const(26)
PIN_PWM = const(15)
BOARD_PROFILE = BOARD_PICO

_adc = None
_pwm = None
_cal = None


def get_state() -> tuple:
    """Return the latest calibrated telemetry tuple."""
    return _cal.get_state()


def setup() -> None:
    """Initialize Pico 16-bit normalized ADC and 2.5 kHz PWM at zero duty."""
    global _adc, _pwm, _cal

    _adc = ADC(Pin(PIN_ADC))
    _pwm = PWM(Pin(PIN_PWM))
    _pwm.freq(int(PWM_FREQ_HZ))
    _pwm.duty_u16(0)
    _cal = ExhaustCalibrator(BOARD_PROFILE, time.ticks_ms())


def loop():
    """Poll read_u16() non-blockingly and update PWM duty_u16()."""
    if not _cal:
        return None

    sample = _cal.step(time.ticks_ms(), _adc.read_u16(), time.ticks_diff)
    if sample is None:
        return None

    _pwm.duty_u16(sample[2])
    return sample
