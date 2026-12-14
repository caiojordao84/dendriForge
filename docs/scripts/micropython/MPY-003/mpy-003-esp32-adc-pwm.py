# MPY-003: Exhaust fan proportional ADC->PWM controller on ESP32.
# ADC1 = GPIO34 (read, 12-bit 0..4095 @ 11 dB), PWM = GPIO18 (2.5 kHz, duty_u16 0..65535).

from micropython import const
from machine import ADC, PWM, Pin
import time

from calibration_core import BOARD_ESP32, ExhaustCalibrator, PWM_FREQ_HZ

PIN_ADC = const(34)
PIN_PWM = const(18)
BOARD_PROFILE = BOARD_ESP32

_adc = None
_pwm = None
_cal = None


def get_state() -> tuple:
    """Return the latest calibrated telemetry tuple."""
    return _cal.get_state()


def setup() -> None:
    """Initialize ESP32 12-bit ADC and 2.5 kHz PWM at zero duty."""
    global _adc, _pwm, _cal

    _adc = ADC(Pin(PIN_ADC))
    _adc.atten(ADC.ATTN_11DB)
    _adc.width(ADC.WIDTH_12BIT)
    _pwm = PWM(Pin(PIN_PWM))
    _pwm.freq(int(PWM_FREQ_HZ))
    _pwm.duty_u16(0)
    _cal = ExhaustCalibrator(BOARD_PROFILE, time.ticks_ms())


def loop():
    """Poll 12-bit adc.read() non-blockingly and update PWM duty_u16()."""
    if not _cal:
        return None

    sample = _cal.step(time.ticks_ms(), _adc.read(), time.ticks_diff)
    if sample is None:
        return None

    _pwm.duty_u16(sample[2])
    return sample
