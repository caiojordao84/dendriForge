# MPY-011: Capacitive soil-moisture irrigation controller.
# Board: Pico with GP26 ADC reduced to ten bits, GP15 pump, GP16 fault LED.
# Calibration maps 200 to 100% and 900 to 0%. The controller uses hysteresis and pump time limits.

from micropython import const
from machine import ADC, Pin
import time

from irrigation_core import (
    ADC_MAX_COUNTS as _CORE_ADC_MAX,
    IrrigationController,
)

PIN_ADC_SOIL = const(26)
PIN_PUMP = const(15)
PIN_FAULT_LED = const(16)
ADC_SHIFT_16_TO_10 = const(6)

assert _CORE_ADC_MAX == 1023

_adc = None
_pump_pin = None
_fault_pin = None
_ctrl = None


def get_controller():
    return _ctrl


def setup() -> None:
    """Configure the ADC and start with the pump and fault LED off."""
    global _adc, _pump_pin, _fault_pin, _ctrl

    _adc = ADC(Pin(PIN_ADC_SOIL))
    _pump_pin = Pin(PIN_PUMP, Pin.OUT, value=0)
    _fault_pin = Pin(PIN_FAULT_LED, Pin.OUT, value=0)
    _ctrl = IrrigationController(now_ms=time.ticks_ms())


def loop() -> tuple:
    """Sample and update the pump when the read interval is due."""
    if _ctrl is None:
        return (False, False, False)

    now_ms = time.ticks_ms()
    if not _ctrl.sample_due(now_ms, time.ticks_diff):
        return (_ctrl.pump_on, _ctrl.sensor_fault, False)

    raw_10bit = _adc.read_u16() >> ADC_SHIFT_16_TO_10
    pump_on, sensor_fault, sampled = _ctrl.step(now_ms, raw_10bit, time.ticks_diff)
    if sampled:
        _pump_pin.value(1 if pump_on else 0)
        _fault_pin.value(1 if sensor_fault else 0)
    return (pump_on, sensor_fault, sampled)
