# MPY-020: Hydraulic power unit sensor node for Raspberry Pi Pico.
# Report per-channel process alarms and a separate sensor fault indicator.

from machine import ADC, Pin
from micropython import const
import time

from sensor_node_core import (
    CurrentChannel,
    HIGH_ALARM,
    LOW_ALARM,
    PressureChannel,
    SENSOR_FAULT,
    SensorNode,
    TemperatureChannel,
)

PIN_ADC_TEMPERATURE = const(26)
PIN_ADC_PRESSURE = const(27)
PIN_ADC_CURRENT = const(28)
PIN_TEMPERATURE_ALARM = const(15)
PIN_PRESSURE_ALARM = const(16)
PIN_CURRENT_ALARM = const(17)
PIN_SENSOR_FAULT = const(18)
ADC_SHIFT_16_TO_12 = const(4)
SAMPLE_PERIOD_MS = const(20)

_node = None
_adcs = ()
_alarm_pins = ()
_fault_pin = None
_last_sample_ms = None


def get_node():
    return _node


def setup() -> None:
    """Configure the three ADC inputs and clear the alarm indicators."""
    global _node, _adcs, _alarm_pins, _fault_pin, _last_sample_ms
    _adcs = (
        ADC(Pin(PIN_ADC_TEMPERATURE)),
        ADC(Pin(PIN_ADC_PRESSURE)),
        ADC(Pin(PIN_ADC_CURRENT)),
    )
    _alarm_pins = (
        Pin(PIN_TEMPERATURE_ALARM, Pin.OUT, value=0),
        Pin(PIN_PRESSURE_ALARM, Pin.OUT, value=0),
        Pin(PIN_CURRENT_ALARM, Pin.OUT, value=0),
    )
    _fault_pin = Pin(PIN_SENSOR_FAULT, Pin.OUT, value=0)
    _node = SensorNode((TemperatureChannel(), PressureChannel(), CurrentChannel()))
    _last_sample_ms = None


def loop():
    """Return readings on a sample scan, or None before the next interval."""
    global _last_sample_ms
    if _node is None:
        return None

    now_ms = time.ticks_ms()
    if _last_sample_ms is not None and time.ticks_diff(now_ms, _last_sample_ms) < SAMPLE_PERIOD_MS:
        return None

    readings = _node.sample(tuple(adc.read_u16() >> ADC_SHIFT_16_TO_12 for adc in _adcs))
    _last_sample_ms = now_ms

    any_fault = False
    for i in range(len(readings)):
        alarm = readings[i].alarm
        _alarm_pins[i].value(1 if alarm in (LOW_ALARM, HIGH_ALARM) else 0)
        if alarm == SENSOR_FAULT:
            any_fault = True
    _fault_pin.value(1 if any_fault else 0)
    return readings
