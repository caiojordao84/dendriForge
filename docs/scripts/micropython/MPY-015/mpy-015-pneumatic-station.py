# MPY-015: Pneumatic station with four selectable sequences.
# Board: Pico (pull-up inputs GP2–GP11, outputs GP12–GP18).
# Route coil writes through the interlock and break-before-make driver.

from micropython import const
from machine import Pin
import time

from pneumatic_core import (
    MOVE_TIMEOUT_MS as _CORE_TIMEOUT_MS,
    PneumaticStation,
)

# Normally open limit switches with pull-ups.
PIN_SENSOR_A0 = const(2)
PIN_SENSOR_A1 = const(3)
PIN_SENSOR_B0 = const(4)
PIN_SENSOR_B1 = const(5)

# Operator controls and mode selector. NC Stop and Emergency are healthy at LOW.
PIN_START_PB = const(6)
PIN_STOP_PB = const(7)
PIN_EMERGENCY = const(8)
PIN_RESET_PB = const(9)
PIN_MODE_BIT0 = const(10)
PIN_MODE_BIT1 = const(11)

# 5/2 solenoid valve coils and indicators.
PIN_VALVE_A_EXT = const(12)
PIN_VALVE_A_RET = const(13)
PIN_VALVE_B_EXT = const(14)
PIN_VALVE_B_RET = const(15)
PIN_RUN_LIGHT = const(16)
PIN_FAULT_LIGHT = const(17)
PIN_TIMEOUT_LIGHT = const(18)

assert _CORE_TIMEOUT_MS == 3000

_hw = {
    "a0": None,
    "a1": None,
    "b0": None,
    "b1": None,
    "start": None,
    "stop": None,
    "emergency": None,
    "reset": None,
    "mode0": None,
    "mode1": None,
    "v_a_ext": None,
    "v_a_ret": None,
    "v_b_ext": None,
    "v_b_ret": None,
    "run_light": None,
    "fault_light": None,
    "timeout_light": None,
    "station": None,
    "start_held": False,
    "reset_held": False,
}


def _hw_write_coils(a_ext: bool, a_ret: bool, b_ext: bool, b_ret: bool) -> None:
    # Deactivate outgoing coils before enabling the next outputs.
    if not a_ext:
        _hw["v_a_ext"].value(0)
    if not a_ret:
        _hw["v_a_ret"].value(0)
    if not b_ext:
        _hw["v_b_ext"].value(0)
    if not b_ret:
        _hw["v_b_ret"].value(0)

    if a_ext:
        _hw["v_a_ext"].value(1)
    if a_ret:
        _hw["v_a_ret"].value(1)
    if b_ext:
        _hw["v_b_ext"].value(1)
    if b_ret:
        _hw["v_b_ret"].value(1)


def _hw_write_lights(run_light: bool, fault_light: bool, timeout_light: bool) -> None:
    _hw["run_light"].value(1 if run_light else 0)
    _hw["fault_light"].value(1 if fault_light else 0)
    _hw["timeout_light"].value(1 if timeout_light else 0)


def get_station():
    return _hw["station"]


def read_mode_selector() -> int:
    b0 = 1 if (_hw["mode0"].value() == 0) else 0
    b1 = 1 if (_hw["mode1"].value() == 0) else 0
    return (b1 << 1) | b0


def _read_field_inputs() -> tuple:
    a0 = _hw["a0"].value() == 0
    a1 = _hw["a1"].value() == 0
    b0 = _hw["b0"].value() == 0
    b1 = _hw["b1"].value() == 0
    stop_ok = _hw["stop"].value() == 0
    emergency_ok = _hw["emergency"].value() == 0
    return (a0, a1, b0, b1, stop_ok, emergency_ok)


def setup() -> None:
    """Configure pull-ups and start with all coils and indicators off."""
    _hw["a0"] = Pin(PIN_SENSOR_A0, Pin.IN, Pin.PULL_UP)
    _hw["a1"] = Pin(PIN_SENSOR_A1, Pin.IN, Pin.PULL_UP)
    _hw["b0"] = Pin(PIN_SENSOR_B0, Pin.IN, Pin.PULL_UP)
    _hw["b1"] = Pin(PIN_SENSOR_B1, Pin.IN, Pin.PULL_UP)
    _hw["start"] = Pin(PIN_START_PB, Pin.IN, Pin.PULL_UP)
    _hw["stop"] = Pin(PIN_STOP_PB, Pin.IN, Pin.PULL_UP)
    _hw["emergency"] = Pin(PIN_EMERGENCY, Pin.IN, Pin.PULL_UP)
    _hw["reset"] = Pin(PIN_RESET_PB, Pin.IN, Pin.PULL_UP)
    _hw["mode0"] = Pin(PIN_MODE_BIT0, Pin.IN, Pin.PULL_UP)
    _hw["mode1"] = Pin(PIN_MODE_BIT1, Pin.IN, Pin.PULL_UP)
    _hw["start_held"] = _hw["start"].value() == 0
    _hw["reset_held"] = _hw["reset"].value() == 0

    _hw["v_a_ext"] = Pin(PIN_VALVE_A_EXT, Pin.OUT, value=0)
    _hw["v_a_ret"] = Pin(PIN_VALVE_A_RET, Pin.OUT, value=0)
    _hw["v_b_ext"] = Pin(PIN_VALVE_B_EXT, Pin.OUT, value=0)
    _hw["v_b_ret"] = Pin(PIN_VALVE_B_RET, Pin.OUT, value=0)
    _hw["run_light"] = Pin(PIN_RUN_LIGHT, Pin.OUT, value=0)
    _hw["fault_light"] = Pin(PIN_FAULT_LIGHT, Pin.OUT, value=0)
    _hw["timeout_light"] = Pin(PIN_TIMEOUT_LIGHT, Pin.OUT, value=0)

    _hw["station"] = PneumaticStation(
        coil_writer=_hw_write_coils,
        light_writer=_hw_write_lights,
    )


def run_selected_cycle(mode=None, poll_hook=None) -> bool:
    """Run a complete cycle with the selected mode and an optional test hook."""
    station = _hw["station"]
    if station is None:
        return False

    selected = read_mode_selector() if (mode is None) else mode

    def _poll() -> tuple:
        if poll_hook is not None:
            poll_hook()
        return _read_field_inputs()

    return station.run_cycle(selected, _poll, time.ticks_ms, time.ticks_diff)


def loop(poll_hook=None) -> bool:
    """Scan once and return True when a full cycle completes."""
    station = _hw["station"]
    if station is None:
        return False
    if poll_hook is not None:
        poll_hook()

    inputs = _read_field_inputs()
    now_ms = time.ticks_ms()
    start = _hw["start"].value() == 0
    reset = _hw["reset"].value() == 0
    start_edge = start and not _hw["start_held"]
    reset_edge = reset and not _hw["reset_held"]
    _hw["start_held"] = start
    _hw["reset_held"] = reset

    if reset_edge and not station.state.running:
        a0, a1, b0, b1, _stop_ok, emergency_ok = inputs
        if station.reset_fault(emergency_ok, a0, a1, b0, b1):
            return False
    if start_edge and not station.state.running:
        station.start_cycle(read_mode_selector(), inputs, now_ms)
        return False
    return station.step(inputs, now_ms, time.ticks_diff)
