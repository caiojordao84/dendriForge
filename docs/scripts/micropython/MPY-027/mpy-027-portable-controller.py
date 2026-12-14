# MPY-027: Multi-target MicroPython HAL adapter for Uno, ESP32, and Pico.
# Selects pinout and ADC/PWM scaling dynamically by target argument or sys.platform,
# using machine.Timer or ticks for periodic 10 ms execution.

from machine import ADC, Pin, PWM, Timer
import sys
import time

from controller_core import PortableController
from platform_hal import select_profile

_hw = {
    "profile": None,
    "adc": None,
    "en_pin": None,
    "rev_pin": None,
    "dir_pin": None,
    "direction_rev": False,
    "fault_pin": None,
    "pwm": None,
    "timer": None,
    "ctrl": None,
}


def get_controller():
    return _hw["ctrl"]


def get_profile():
    return _hw["profile"]


def _on_timer_irq(_timer) -> None:
    ctrl = _hw["ctrl"]
    if ctrl is not None:
        ctrl.timer.mark_due()


def _read_target_adc() -> int:
    profile = _hw["profile"]
    adc = _hw["adc"]
    try:
        if profile.use_adc_read12:
            return adc.read()
        return adc.read_u16() >> profile.adc_shift_from_u16
    except OSError:
        return -1


def _apply_hw_outputs(pwm_u16: int, direction_rev: bool, fault_active: bool) -> None:
    if direction_rev != _hw["direction_rev"]:
        # Drop the old PWM duty before changing the direction pin.
        _hw["pwm"].duty_u16(0)
        _hw["dir_pin"].value(1 if direction_rev else 0)
        _hw["direction_rev"] = direction_rev
    _hw["fault_pin"].value(1 if fault_active else 0)
    _hw["pwm"].duty_u16(pwm_u16)


def deinit() -> None:
    if _hw["timer"] is not None:
        _hw["timer"].deinit()
        _hw["timer"] = None
    if _hw["pwm"] is not None:
        _hw["pwm"].duty_u16(0)
        _hw["pwm"].deinit()
        _hw["pwm"] = None
    _hw["ctrl"] = None


def setup(target=None, platform_name=None, use_hw_timer: bool = True) -> None:
    """Configure selected board profile, peripherals, and periodic Timer."""
    plat = sys.platform if (platform_name is None) else platform_name
    profile = select_profile(target=target, platform_name=plat)
    deinit()
    _hw["profile"] = profile

    adc = ADC(Pin(profile.pin_adc))
    if profile.use_adc_read12:
        if hasattr(adc, "atten") and hasattr(ADC, "ATTN_11DB"):
            adc.atten(ADC.ATTN_11DB)
        if hasattr(adc, "width") and hasattr(ADC, "WIDTH_12BIT"):
            adc.width(ADC.WIDTH_12BIT)
    _hw["adc"] = adc

    _hw["en_pin"] = Pin(profile.pin_enable, Pin.IN, Pin.PULL_UP)
    _hw["rev_pin"] = Pin(profile.pin_reverse, Pin.IN, Pin.PULL_UP)
    _hw["dir_pin"] = Pin(profile.pin_dir, Pin.OUT, value=0)
    _hw["direction_rev"] = False
    _hw["fault_pin"] = Pin(profile.pin_fault, Pin.OUT, value=0)
    _hw["pwm"] = PWM(Pin(profile.pin_pwm), freq=profile.pwm_freq_hz, duty_u16=0)

    ctrl = PortableController(profile=profile, now_ms=time.ticks_ms())
    _hw["ctrl"] = ctrl

    if use_hw_timer:
        _hw["timer"] = Timer(profile.timer_id, mode=Timer.PERIODIC, period=ctrl.timer.period_ms, callback=_on_timer_irq)


def loop() -> tuple:
    """Execute one non-blocking control step respecting Timer/ticks cadence."""
    ctrl = _hw["ctrl"]
    if ctrl is None:
        return (False, 0, 0, 0, False, False)

    adc_raw = _read_target_adc()
    enable_ok = _hw["en_pin"].value() == 0
    reverse_req = _hw["rev_pin"].value() == 0

    res = ctrl.step(time.ticks_ms(), adc_raw, enable_ok, reverse_req, time.ticks_diff)
    updated, _permille, _pwm_raw, pwm_u16, direction_rev, fault_active = res
    if updated:
        _apply_hw_outputs(pwm_u16, direction_rev, fault_active)
    return res
