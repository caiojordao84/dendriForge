# MPY-013: RTC-scheduled irrigation for four greenhouse zones.
# Board: Pico RTC, pull-up inputs GP2–GP10, outputs GP11–GP17.
# Emergency stop is normally closed (LOW when healthy). Other inputs are active low.

from micropython import const
from machine import Pin, RTC

from greenhouse_core import (
    GreenhouseController,
    NUM_ZONES as _CORE_ZONES,
)

NUM_ZONES = const(4)
assert _CORE_ZONES == NUM_ZONES

PIN_EMERGENCY = const(2)
PIN_TANK_LOW = const(3)
PIN_CANCEL_PB = const(4)
PIN_RAIN = const(5)
PIN_FROST = const(6)
MAINT_PIN_NUMS = (7, 8, 9, 10)

PIN_MAIN_PUMP = const(11)
ZONE_VALVE_PIN_NUMS = (12, 13, 14, 15)
PIN_ALARM_LIGHT = const(16)
PIN_BLOCKED_LIGHT = const(17)

_rtc = None
_emergency = None
_tank_low = None
_cancel_pb = None
_rain = None
_frost = None
_maint_pins = ()

_pump_pin = None
_valve_pins = ()
_alarm_pin = None
_blocked_pin = None
_ctrl = None


def get_controller():
    return _ctrl


def setup() -> None:
    """Initialize the RTC and inputs with the pump, valves and indicators off."""
    global _rtc, _emergency, _tank_low, _cancel_pb, _rain, _frost, _maint_pins
    global _pump_pin, _valve_pins, _alarm_pin, _blocked_pin, _ctrl

    _rtc = RTC()
    _emergency = Pin(PIN_EMERGENCY, Pin.IN, Pin.PULL_UP)
    _tank_low = Pin(PIN_TANK_LOW, Pin.IN, Pin.PULL_UP)
    _cancel_pb = Pin(PIN_CANCEL_PB, Pin.IN, Pin.PULL_UP)
    _rain = Pin(PIN_RAIN, Pin.IN, Pin.PULL_UP)
    _frost = Pin(PIN_FROST, Pin.IN, Pin.PULL_UP)
    _maint_pins = tuple(Pin(p, Pin.IN, Pin.PULL_UP) for p in MAINT_PIN_NUMS)

    _pump_pin = Pin(PIN_MAIN_PUMP, Pin.OUT, value=0)
    _valve_pins = tuple(Pin(p, Pin.OUT, value=0) for p in ZONE_VALVE_PIN_NUMS)
    _alarm_pin = Pin(PIN_ALARM_LIGHT, Pin.OUT, value=0)
    _blocked_pin = Pin(PIN_BLOCKED_LIGHT, Pin.OUT, value=0)

    _ctrl = GreenhouseController()


def loop() -> tuple:
    """Read the RTC and sensors, apply priorities and update the outputs."""
    if _ctrl is None:
        return (False, (False, False, False, False), False, False, (1, 1, 0, 0))

    year, month, day, _wday, hour, minute, _sec, _sub = _rtc.datetime()
    emergency_ok = _emergency.value() == 0
    tank_low = _tank_low.value() == 0
    cancel_pb = _cancel_pb.value() == 0
    rain = _rain.value() == 0
    frost = _frost.value() == 0
    zone_maint = tuple(pin.value() == 0 for pin in _maint_pins)

    main_pump, valves, alarm_light, blocked_light, end_ts = _ctrl.step(
        month,
        day,
        hour,
        minute,
        emergency_ok,
        tank_low,
        cancel_pb,
        rain,
        frost,
        zone_maint,
        year=year,
    )

    if not main_pump or any(pin.value() != valves[i] for i, pin in enumerate(_valve_pins)):
        _pump_pin.value(0)
        for i in range(NUM_ZONES):
            if not valves[i]:
                _valve_pins[i].value(0)
        for i in range(NUM_ZONES):
            if valves[i]:
                _valve_pins[i].value(1)
        if main_pump:
            _pump_pin.value(1)
    _alarm_pin.value(1 if alarm_light else 0)
    _blocked_pin.value(1 if blocked_light else 0)
    return (main_pump, valves, alarm_light, blocked_light, end_ts)
