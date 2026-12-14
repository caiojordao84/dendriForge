# MPY-012: Conveyor with piece counting and a batch stop.
# Board: Raspberry Pi Pico (pull-up inputs GP2–GP7, outputs GP8–GP12).
# Stop and emergency stop are normally closed (LOW when healthy). Other inputs are active low.

from micropython import const
from machine import Pin
import time

from conveyor_core import (
    ConveyorController,
    SCAN_PERIOD_MS as _CORE_SCAN_MS,
    STORAGE_MAX as _CORE_STORAGE_MAX,
)

PIN_SENSOR_IN = const(2)
PIN_SENSOR_OUT = const(3)
PIN_START_PB = const(4)
PIN_STOP_PB = const(5)
PIN_EMERGENCY = const(6)
PIN_RESET_PB = const(7)

PIN_MOTOR_1 = const(8)
PIN_MOTOR_2 = const(9)
PIN_LIGHT_GREEN = const(10)
PIN_LIGHT_RED = const(11)
PIN_LIGHT_ALARM = const(12)

assert _CORE_STORAGE_MAX == 15
assert _CORE_SCAN_MS == 20

_in_sensor = None
_out_sensor = None
_start_pb = None
_stop_pb = None
_emergency = None
_reset_pb = None

_motor_1 = None
_motor_2 = None
_light_green = None
_light_red = None
_light_alarm = None
_ctrl = None


def get_controller():
    return _ctrl


def _apply_outputs(outputs: tuple) -> None:
    m1, m2, green, red, alarm = outputs
    _motor_1.value(1 if m1 else 0)
    _motor_2.value(1 if m2 else 0)
    _light_green.value(1 if green else 0)
    _light_red.value(1 if red else 0)
    _light_alarm.value(1 if alarm else 0)


def setup() -> None:
    """Configure pull-ups and start in Idle with the red indicator on."""
    global _in_sensor, _out_sensor, _start_pb, _stop_pb, _emergency, _reset_pb
    global _motor_1, _motor_2, _light_green, _light_red, _light_alarm, _ctrl

    _in_sensor = Pin(PIN_SENSOR_IN, Pin.IN, Pin.PULL_UP)
    _out_sensor = Pin(PIN_SENSOR_OUT, Pin.IN, Pin.PULL_UP)
    _start_pb = Pin(PIN_START_PB, Pin.IN, Pin.PULL_UP)
    _stop_pb = Pin(PIN_STOP_PB, Pin.IN, Pin.PULL_UP)
    _emergency = Pin(PIN_EMERGENCY, Pin.IN, Pin.PULL_UP)
    _reset_pb = Pin(PIN_RESET_PB, Pin.IN, Pin.PULL_UP)

    _motor_1 = Pin(PIN_MOTOR_1, Pin.OUT, value=0)
    _motor_2 = Pin(PIN_MOTOR_2, Pin.OUT, value=0)
    _light_green = Pin(PIN_LIGHT_GREEN, Pin.OUT, value=0)
    _light_red = Pin(PIN_LIGHT_RED, Pin.OUT, value=1)
    _light_alarm = Pin(PIN_LIGHT_ALARM, Pin.OUT, value=0)

    _ctrl = ConveyorController(now_ms=time.ticks_ms())
    _ctrl.start_held = _start_pb.value() == 0
    _ctrl.reset_held = _reset_pb.value() == 0


def loop() -> tuple:
    """Scan the conveyor every 20 ms and handle safety inputs on each call."""
    if _ctrl is None:
        return (0, 0, (False, False, False, True, False), False)

    sensor_in = _in_sensor.value() == 0
    sensor_out = _out_sensor.value() == 0
    start_pb = _start_pb.value() == 0
    stop_active = _stop_pb.value() != 0
    emergency_ok = _emergency.value() == 0
    reset_pb = _reset_pb.value() == 0

    state, count, outputs, updated = _ctrl.step(
        time.ticks_ms(),
        sensor_in,
        sensor_out,
        start_pb,
        stop_active,
        emergency_ok,
        reset_pb,
        time.ticks_diff,
    )
    if updated:
        _apply_outputs(outputs)
    return (state, count, outputs, updated)
