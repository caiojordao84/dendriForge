# MPY-019: Six-floor freight elevator bench profile for Raspberry Pi Pico.
# Read landing and safety signals on GPIO and receive panel calls over UART0.

from machine import Pin, UART
from micropython import const
import time

from elevator_core import ElevatorControllerProtocol, ElevatorError, ElevatorInputs, IndustrialElevator

PIN_UART_TX = const(0)
PIN_UART_RX = const(1)
PIN_EMERGENCY = const(2)
PIN_MAINS_POWER = const(3)
PIN_RESET = const(4)
PIN_FLOOR_ALIGNED = const(5)
PIN_DOOR_CLOSED = const(6)
PIN_DOOR_LOCKED = const(7)
PIN_DOOR_OPEN = const(8)
PIN_DOOR_OBSTRUCTION = const(9)
PIN_KEY_1 = const(10)
PIN_KEY_2 = const(11)
FLOOR_PINS = (12, 13, 14)

PIN_MOTOR_UP = const(15)
PIN_MOTOR_DOWN = const(16)
PIN_BRAKE = const(17)
PIN_OPEN_CMD = const(18)
PIN_CLOSE_CMD = const(19)
PIN_LOCK_CMD = const(20)
PIN_FORCED_DOOR_ALARM = const(21)
PIN_POWER_FAIL_LIGHT = const(22)
PIN_FAULT_LIGHT = const(26)

CALL_LANDING = const(0xC0)
CALL_CABIN = const(0xC4)
CALL_FRAME_TIMEOUT_MS = const(50)
PANEL_BYTES_PER_SCAN = const(8)

_inputs = {}
_outputs = {}
_controller = None
_uart = None
_panel_byte = bytearray(1)
_call_header = None
_header_ms = 0
_last_call_error = None


def get_controller():
    return _controller


def get_last_call_error():
    """Return the last rejected call error, if any."""
    return _last_call_error


def setup() -> None:
    """Initialize bench I/O with the brake applied and both drives off."""
    global _controller, _uart, _call_header, _last_call_error
    for pin_id in (
        PIN_EMERGENCY, PIN_MAINS_POWER, PIN_RESET, PIN_FLOOR_ALIGNED, PIN_DOOR_CLOSED,
        PIN_DOOR_LOCKED, PIN_DOOR_OPEN, PIN_DOOR_OBSTRUCTION, PIN_KEY_1, PIN_KEY_2,
    ) + FLOOR_PINS:
        _inputs[pin_id] = Pin(pin_id, Pin.IN, Pin.PULL_UP)
    for pin_id in (
        PIN_MOTOR_UP, PIN_MOTOR_DOWN, PIN_BRAKE, PIN_OPEN_CMD, PIN_CLOSE_CMD, PIN_LOCK_CMD,
        PIN_FORCED_DOOR_ALARM, PIN_POWER_FAIL_LIGHT, PIN_FAULT_LIGHT,
    ):
        _outputs[pin_id] = Pin(pin_id, Pin.OUT, value=1 if pin_id == PIN_BRAKE else 0)
    _uart = UART(0, baudrate=9600, bits=8, parity=None, stop=1, timeout=0, timeout_char=0,
                 tx=Pin(PIN_UART_TX), rx=Pin(PIN_UART_RX))
    _controller = IndustrialElevator()
    _call_header = None
    _last_call_error = None


def _active(pin_id: int) -> bool:
    return _inputs[pin_id].value() == 0


def _read_inputs() -> ElevatorInputs:
    floor = 0
    for bit in range(len(FLOOR_PINS)):
        if _active(FLOOR_PINS[bit]):
            floor |= 1 << bit
    return ElevatorInputs(
        current_floor=floor,
        floor_aligned=_active(PIN_FLOOR_ALIGNED),
        door_closed=_active(PIN_DOOR_CLOSED),
        door_locked=_active(PIN_DOOR_LOCKED),
        door_open=_active(PIN_DOOR_OPEN),
        door_obstruction=_active(PIN_DOOR_OBSTRUCTION),
        emergency_stop=_active(PIN_EMERGENCY),
        mains_power_ok=_active(PIN_MAINS_POWER),
        reset_pb=_active(PIN_RESET),
        cabin_key_1=_active(PIN_KEY_1),
        cabin_key_2=_active(PIN_KEY_2),
    )


def _write(pin_id: int, active: bool) -> None:
    pin = _outputs[pin_id]
    value = 1 if active else 0
    if pin.value() != value:
        pin.value(value)


def _apply_outputs(out) -> None:
    # Drop drive and outgoing door commands before switching the brake or raising new outputs.
    commands = (
        (PIN_MOTOR_UP, out.motor_up), (PIN_MOTOR_DOWN, out.motor_down),
        (PIN_OPEN_CMD, out.door_open_cmd), (PIN_CLOSE_CMD, out.door_close_cmd),
        (PIN_LOCK_CMD, out.door_lock_cmd),
    )
    for pin_id, active in commands:
        if not active:
            _write(pin_id, False)
    _write(PIN_BRAKE, out.safety_brake)
    for pin_id, active in commands:
        if active:
            _write(pin_id, True)
    _write(PIN_FORCED_DOOR_ALARM, out.forced_door_alarm)
    _write(PIN_POWER_FAIL_LIGHT, out.power_fail_light)
    _write(PIN_FAULT_LIGHT, out.fault_light)


def _process_panel(controller: ElevatorControllerProtocol, inputs: ElevatorInputs, now_ms: int) -> None:
    """Read a bounded batch of panel bytes and use only the physical key inputs."""
    global _call_header, _header_ms, _last_call_error
    if _call_header is not None and time.ticks_diff(now_ms, _header_ms) >= CALL_FRAME_TIMEOUT_MS:
        _call_header = None
    for _ in range(PANEL_BYTES_PER_SCAN):
        if not _uart.any() or not _uart.readinto(_panel_byte):
            break
        data = _panel_byte[0]
        if _call_header is None:
            if data in (CALL_LANDING, CALL_CABIN):
                _call_header = data
                _header_ms = now_ms
            continue
        from_cabin = _call_header == CALL_CABIN
        _call_header = None
        floor = data if data < 128 else data - 256
        try:
            controller.enqueue_call(floor, from_cabin, inputs.cabin_key_1, inputs.cabin_key_2)
        except ElevatorError as error:
            _last_call_error = error
        else:
            _last_call_error = None


def loop():
    """Scan the interlocks and apply outputs before reading panel calls."""
    if _controller is None:
        return None
    inputs = _read_inputs()
    now_ms = time.ticks_ms()
    state = _controller.step(inputs, now_ms, time.ticks_diff)
    _apply_outputs(_controller.get_outputs())
    _process_panel(_controller, inputs, now_ms)
    return state
