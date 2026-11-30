# Modular Raspberry Pi Pico reservoir controller (MicroPython -> C++ / IEC ST / Rust)
from machine import Pin
from config import MIN_LEVEL, HYSTERESIS, CRIT_LOW, CRIT_HIGH
from control.level_controller import LevelController

valve_pin = Pin(15, Pin.OUT)
alarm_pin = Pin(18, Pin.OUT)
ctrl = LevelController()
valve_open: bool = False
alarm_active: bool = False
cur_level: int = 15
setpoint: int = 80


def setup() -> None:
    ctrl.init(MIN_LEVEL, HYSTERESIS, CRIT_LOW, CRIT_HIGH)


def loop() -> None:
    global valve_open, alarm_active
    valve_open = ctrl.valve_command(valve_open, cur_level, setpoint)
    alarm_active = ctrl.alarm_command(cur_level, setpoint)
    valve_pin.value(valve_open)
    alarm_pin.value(alarm_active)
