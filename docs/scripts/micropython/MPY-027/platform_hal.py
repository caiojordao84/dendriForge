# Platform configuration profiles for Uno, ESP32, and Pico targets (MPY-027).
# Demonstrates target selection via sys.platform or explicit configuration while
# exposing target-specific ADC resolution, Vref, PWM limits, and pin mappings.

import sys

TARGET_UNO = "uno"
TARGET_ESP32 = "esp32"
TARGET_PICO = "pico"


class TargetProfile:
    def __init__(
        self,
        name: str,
        platform_key: str,
        adc_bits: int,
        adc_max: int,
        adc_shift_from_u16: int,
        use_adc_read12: bool,
        vref_mv: int,
        pwm_bits: int,
        pwm_max: int,
        pwm_freq_hz: int,
        max_pwm_channels: int,
        pin_adc: int,
        pin_enable: int,
        pin_reverse: int,
        pin_dir: int,
        pin_pwm: int,
        pin_fault: int,
        timer_id: int = -1,
    ) -> None:
        self.name = name
        self.platform_key = platform_key
        self.adc_bits = adc_bits
        self.adc_max = adc_max
        self.adc_shift_from_u16 = adc_shift_from_u16
        self.use_adc_read12 = use_adc_read12
        self.vref_mv = vref_mv
        self.pwm_bits = pwm_bits
        self.pwm_max = pwm_max
        self.pwm_freq_hz = pwm_freq_hz
        self.max_pwm_channels = max_pwm_channels
        self.pin_adc = pin_adc
        self.pin_enable = pin_enable
        self.pin_reverse = pin_reverse
        self.pin_dir = pin_dir
        self.pin_pwm = pin_pwm
        self.pin_fault = pin_fault
        self.timer_id = timer_id


PROFILES = {
    TARGET_UNO: TargetProfile(
        name=TARGET_UNO,
        platform_key="avr",
        adc_bits=10,
        adc_max=1023,
        adc_shift_from_u16=6,
        use_adc_read12=False,
        vref_mv=5000,
        pwm_bits=8,
        pwm_max=255,
        pwm_freq_hz=490,
        max_pwm_channels=6,
        pin_adc=0,
        pin_enable=2,
        pin_reverse=3,
        pin_dir=8,
        pin_pwm=9,
        pin_fault=10,
    ),
    TARGET_ESP32: TargetProfile(
        name=TARGET_ESP32,
        platform_key="esp32",
        adc_bits=12,
        adc_max=4095,
        adc_shift_from_u16=4,
        use_adc_read12=True,
        vref_mv=3300,
        pwm_bits=10,
        pwm_max=1023,
        pwm_freq_hz=5000,
        max_pwm_channels=16,
        pin_adc=34,
        pin_enable=27,
        pin_reverse=32,
        pin_dir=26,
        pin_pwm=25,
        pin_fault=14,
        timer_id=0,
    ),
    TARGET_PICO: TargetProfile(
        name=TARGET_PICO,
        platform_key="rp2",
        adc_bits=12,
        adc_max=4095,
        adc_shift_from_u16=4,
        use_adc_read12=False,
        vref_mv=3300,
        pwm_bits=12,
        pwm_max=4095,
        pwm_freq_hz=20_000,
        max_pwm_channels=16,
        pin_adc=26,
        pin_enable=14,
        pin_reverse=13,
        pin_dir=16,
        pin_pwm=15,
        pin_fault=17,
    ),
}

PLATFORM_MAP = {
    "avr": TARGET_UNO,
    "esp32": TARGET_ESP32,
    "rp2": TARGET_PICO,
}


def select_profile(target=None, platform_name=None) -> TargetProfile:
    """Resolve a TargetProfile from explicit config name or sys.platform."""
    if target is not None:
        if target not in PROFILES:
            raise ValueError("Unsupported target profile")
        return PROFILES[target]

    plat = sys.platform if (platform_name is None) else platform_name
    mapped = PLATFORM_MAP.get(plat, TARGET_PICO)
    return PROFILES[mapped]
