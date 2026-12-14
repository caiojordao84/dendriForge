# MPY-024: Raspberry Pi Pico ultrasonic servo-scanning robot car adapter.
# Uses machine.time_pulse_us() for HC-SR04 echo capture, 50 Hz PWM servo steering,
# and break-before-make H-bridge motor direction + 16-bit PWM duty scaling.

from machine import Pin, PWM, time_pulse_us
from micropython import const
import time

from robot_car_core import (
    MOTOR_PWM_FREQ_HZ,
    SERVO_FREQ_HZ,
    US_ECHO_TIMEOUT_US,
    US_TRIG_PRE_US,
    US_TRIG_PULSE_US,
    UltrasonicRobotCar,
    angle_to_servo_us,
    hbridge_pins_for_mode,
    servo_us_to_duty_u16,
)

# Pico GPIO assignment
PIN_US_TRIG = const(2)
PIN_US_ECHO = const(3)
PIN_L_IN1 = const(4)
PIN_L_IN2 = const(5)
PIN_L_PWM = const(6)
PIN_R_IN3 = const(7)
PIN_R_IN4 = const(8)
PIN_R_PWM = const(9)
PIN_SERVO = const(15)

_hw = {
    "trig": None,
    "echo": None,
    "l_in1": None,
    "l_in2": None,
    "r_in3": None,
    "r_in4": None,
    "l_pwm": None,
    "r_pwm": None,
    "servo_pwm": None,
    "car": None,
    "last_mode": -1,
    "last_servo_angle": -1,
}


def get_controller():
    return _hw["car"]


def _measure_echo_us() -> int:
    trig = _hw["trig"]
    trig.value(0)
    time.sleep_us(US_TRIG_PRE_US)
    trig.value(1)
    time.sleep_us(US_TRIG_PULSE_US)
    trig.value(0)
    return time_pulse_us(_hw["echo"], 1, US_ECHO_TIMEOUT_US)


def _apply_outputs(mode: int, servo_angle: int, left_duty: int, right_duty: int) -> None:
    if servo_angle != _hw["last_servo_angle"]:
        pulse_us = angle_to_servo_us(servo_angle)
        _hw["servo_pwm"].duty_u16(servo_us_to_duty_u16(pulse_us))
        _hw["last_servo_angle"] = servo_angle

    l1, l2, r3, r4 = hbridge_pins_for_mode(mode)
    if mode != _hw["last_mode"]:
        # Cut motor PWM and clear opposite H-bridge legs before enabling new direction.
        _hw["l_pwm"].duty_u16(0)
        _hw["r_pwm"].duty_u16(0)
        if not l1:
            _hw["l_in1"].value(0)
        if not l2:
            _hw["l_in2"].value(0)
        if not r3:
            _hw["r_in3"].value(0)
        if not r4:
            _hw["r_in4"].value(0)

        if l1:
            _hw["l_in1"].value(1)
        if l2:
            _hw["l_in2"].value(1)
        if r3:
            _hw["r_in3"].value(1)
        if r4:
            _hw["r_in4"].value(1)
        _hw["last_mode"] = mode

    _hw["l_pwm"].duty_u16(left_duty)
    _hw["r_pwm"].duty_u16(right_duty)


def setup() -> None:
    """Configure ultrasonic GPIO, 50 Hz servo PWM, and H-bridge outputs safely."""
    _hw["trig"] = Pin(PIN_US_TRIG, Pin.OUT, value=0)
    _hw["echo"] = Pin(PIN_US_ECHO, Pin.IN)

    _hw["l_in1"] = Pin(PIN_L_IN1, Pin.OUT, value=0)
    _hw["l_in2"] = Pin(PIN_L_IN2, Pin.OUT, value=0)
    _hw["r_in3"] = Pin(PIN_R_IN3, Pin.OUT, value=0)
    _hw["r_in4"] = Pin(PIN_R_IN4, Pin.OUT, value=0)

    _hw["l_pwm"] = PWM(Pin(PIN_L_PWM), freq=MOTOR_PWM_FREQ_HZ, duty_u16=0)
    _hw["r_pwm"] = PWM(Pin(PIN_R_PWM), freq=MOTOR_PWM_FREQ_HZ, duty_u16=0)

    center_duty = servo_us_to_duty_u16(angle_to_servo_us(90))
    _hw["servo_pwm"] = PWM(Pin(PIN_SERVO), freq=SERVO_FREQ_HZ, duty_u16=center_duty)

    _hw["last_mode"] = -1
    _hw["last_servo_angle"] = -1
    car = UltrasonicRobotCar(now_ms=time.ticks_ms())
    _hw["car"] = car
    _apply_outputs(car.drive_mode, car.servo_angle, car.left_duty, car.right_duty)


def loop() -> tuple:
    """Execute one non-blocking control step and apply PWM/direction updates."""
    car = _hw["car"]
    if car is None:
        return (0, 0, 90, 0, 0, False)

    state, mode, servo_angle, left_duty, right_duty, pinged = car.step(
        time.ticks_ms(), _measure_echo_us, time.ticks_diff
    )
    _apply_outputs(mode, servo_angle, left_duty, right_duty)
    return (state, mode, servo_angle, left_duty, right_duty, pinged)
