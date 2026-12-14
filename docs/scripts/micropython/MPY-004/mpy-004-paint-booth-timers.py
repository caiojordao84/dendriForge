# MPY-004: Cyclic IEC timers (TP, TON, TOF) for a paint booth.
# Inputs with pull-ups: Start on GP14 (LOW when pressed), emergency stop on GP15 (NC, LOW when healthy).
# Outputs start LOW: horn GP16, spray pump GP17, exhaust fan GP18.

from micropython import const
from machine import Pin
import time

from timers_core import PaintBoothController

PIN_START_CMD = const(14)
PIN_ESTOP_NC = const(15)
PIN_WARNING_HORN = const(16)
PIN_SPRAY_PUMP = const(17)
PIN_EXHAUST_FAN = const(18)

_pin_start = None
_pin_estop = None
_pin_horn = None
_pin_pump = None
_pin_fan = None

_booth = None
_last_outputs = (False, False, False)


def _apply_outputs(horn: bool, pump: bool, fan: bool) -> None:
    global _last_outputs

    if horn != _last_outputs[0]:
        _pin_horn.value(1 if horn else 0)
    if pump != _last_outputs[1]:
        _pin_pump.value(1 if pump else 0)
    if fan != _last_outputs[2]:
        _pin_fan.value(1 if fan else 0)
    _last_outputs = (horn, pump, fan)


def get_state() -> tuple:
    """Return ((horn, pump, fan), (et_tp, et_ton, et_tof))."""
    return (_booth.get_outputs(), _booth.get_elapsed_ms())


def setup() -> None:
    """Initialize the outputs LOW and create the IEC timers."""
    global _pin_start, _pin_estop, _pin_horn, _pin_pump, _pin_fan
    global _booth, _last_outputs

    _pin_start = Pin(PIN_START_CMD, Pin.IN, Pin.PULL_UP)
    _pin_estop = Pin(PIN_ESTOP_NC, Pin.IN, Pin.PULL_UP)
    _pin_horn = Pin(PIN_WARNING_HORN, Pin.OUT, value=0)
    _pin_pump = Pin(PIN_SPRAY_PUMP, Pin.OUT, value=0)
    _pin_fan = Pin(PIN_EXHAUST_FAN, Pin.OUT, value=0)

    _booth = PaintBoothController()
    _last_outputs = (False, False, False)


def loop():
    """Advance the controller once using time.ticks_ms()."""
    if not _booth:
        return None

    start_cmd = _pin_start.value() == 0
    emergency_stop = _pin_estop.value() == 0
    outputs = _booth.step(start_cmd, emergency_stop, time.ticks_ms())
    _apply_outputs(outputs[0], outputs[1], outputs[2])
    return outputs
