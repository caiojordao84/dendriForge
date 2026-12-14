# MPY-025: Raspberry Pi Pico motion profile for the dual-MCU robot car.
# Receive camera observations over UART and time ultrasonic echo edges by IRQ.

from machine import Pin, PWM, UART, disable_irq, enable_irq
from micropython import const
import micropython
import time

from dual_mcu_core import (
    LINK_BAUD,
    PING_PERIOD_US,
    RANGE_TIMEOUT_MS,
    STOP,
    EchoCapture,
    MotionController,
    echo_distance_mm,
)

PIN_UART_TX = const(0)
PIN_UART_RX = const(1)
PIN_TRIGGER = const(2)
PIN_ECHO = const(3)
PIN_LEFT_DIR = const(4)
PIN_LEFT_PWM = const(6)
PIN_RIGHT_DIR = const(7)
PIN_RIGHT_PWM = const(9)
PIN_STANDBY = const(10)

PWM_FREQ_HZ = const(1000)
RX_BYTES_PER_SCAN = const(16)
TRIGGER_PULSE_US = const(10)

_controller = None
_uart = None
_rx = bytearray(RX_BYTES_PER_SCAN)
_echo = None
_echo_pin = None
_record_edge = None
_trigger = None
_last_ping_us = None
_standby = None
_left_pwm = None
_right_pwm = None
_applied = STOP


def get_controller():
    return _controller


def _echo_irq(pin) -> None:
    _record_edge(pin.value(), time.ticks_us())


def setup() -> None:
    """Start in standby and bind the echo interrupt before sending a trigger."""
    global _controller, _uart, _echo, _echo_pin, _record_edge, _trigger
    global _last_ping_us, _standby, _left_pwm, _right_pwm, _applied

    _standby = Pin(PIN_STANDBY, Pin.OUT, value=0)
    if _echo_pin is not None:
        _echo_pin.irq(handler=None)
    Pin(PIN_LEFT_DIR, Pin.OUT, value=1)
    Pin(PIN_RIGHT_DIR, Pin.OUT, value=1)
    _left_pwm = PWM(Pin(PIN_LEFT_PWM), freq=PWM_FREQ_HZ, duty_u16=0)
    _right_pwm = PWM(Pin(PIN_RIGHT_PWM), freq=PWM_FREQ_HZ, duty_u16=0)
    _applied = STOP

    _uart = UART(0, baudrate=LINK_BAUD, bits=8, parity=None, stop=1,
                 tx=Pin(PIN_UART_TX), rx=Pin(PIN_UART_RX), timeout=0, timeout_char=0)
    _trigger = Pin(PIN_TRIGGER, Pin.OUT, value=0)
    _echo_pin = Pin(PIN_ECHO, Pin.IN, Pin.PULL_DOWN)
    _echo = EchoCapture(time.ticks_diff)
    _record_edge = _echo.edge
    emergency_buffer = getattr(micropython, "alloc_emergency_exception_buf", None)
    if emergency_buffer is not None:
        emergency_buffer(100)
    _echo_pin.irq(trigger=Pin.IRQ_RISING | Pin.IRQ_FALLING, handler=_echo_irq, hard=True)
    _last_ping_us = None
    _controller = MotionController(time.ticks_diff)


def _collect_echo() -> None:
    # Read and clear the IRQ mailbox atomically. Convert its timestamp after restoring IRQs.
    irq_state = disable_irq()
    try:
        now_us = time.ticks_us()
        pulse_us = _echo.take(now_us)
    finally:
        enable_irq(irq_state)
    if pulse_us is not None:
        now_ms = time.ticks_ms()
        age_ms = time.ticks_diff(now_us, _echo.finished_us) // 1000 if pulse_us else 0
        if 0 <= age_ms < RANGE_TIMEOUT_MS:
            _controller.range_sample(echo_distance_mm(pulse_us), time.ticks_add(now_ms, -age_ms))
        else:
            _controller.range_sample(0, now_ms)


def _ping_if_due() -> None:
    global _last_ping_us
    now_us = time.ticks_us()
    if _last_ping_us is not None and time.ticks_diff(now_us, _last_ping_us) < PING_PERIOD_US:
        return
    _last_ping_us = now_us
    if _echo_pin.value():
        _controller.range_sample(0, time.ticks_ms())
        return
    _echo.arm(now_us)
    _trigger.value(1)
    time.sleep_us(TRIGGER_PULSE_US)
    _trigger.value(0)


def _receive() -> None:
    available = _uart.any()
    if not available:
        return
    count = _uart.readinto(_rx, min(available, RX_BYTES_PER_SCAN))
    if count:
        now_ms = time.ticks_ms()
        for i in range(count):
            _controller.receive(_rx[i], now_ms)


def _apply_outputs(command: tuple) -> None:
    global _applied
    if command == _applied:
        return
    left, right = command
    if command == STOP:
        _standby.value(0)
    _left_pwm.duty_u16(left * 257)
    _right_pwm.duty_u16(right * 257)
    if command != STOP:
        _standby.value(1)
    _applied = command


def loop() -> tuple:
    """Scan UART, echo capture, and motor outputs without waiting for an echo."""
    if _controller is None:
        return STOP
    _collect_echo()
    _ping_if_due()
    _receive()
    command = _controller.command(time.ticks_ms())
    _apply_outputs(command)
    return command
