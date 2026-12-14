# Portable six-floor freight elevator fixture for MPY-019.
# Demonstrates Protocol, inheritance, a bounded FIFO, and exception handling.

try:
    from typing import Protocol
except ImportError:  # MicroPython firmware without typing.
    class Protocol:
        pass


MIN_FLOOR = 0
MAX_FLOOR = 5
QUEUE_CAPACITY = 8
DOOR_OPEN_HOLD_MS = 1000

IDLE = "IDLE"
MOVING_UP = "MOVING_UP"
MOVING_DOWN = "MOVING_DOWN"
DOOR_OPENING = "DOOR_OPENING"
DOOR_OPEN = "DOOR_OPEN"
DOOR_CLOSING = "DOOR_CLOSING"
POWER_LOSS = "POWER_LOSS"
FAULT = "FAULT"


def ticks_diff_30(end: int, start: int) -> int:
    """Return the signed difference on a 30-bit tick ring."""
    return ((end - start + (1 << 29)) & ((1 << 30) - 1)) - (1 << 29)


class ElevatorError(Exception):
    pass


class InvalidFloorError(ElevatorError):
    pass


class AccessDeniedError(ElevatorError):
    pass


class QueueFullError(ElevatorError):
    pass


class DoorInterlockError(ElevatorError):
    pass


def _validate_floor(floor: int) -> None:
    if type(floor) is not int or not MIN_FLOOR <= floor <= MAX_FLOOR:
        raise InvalidFloorError("Floor must be an integer from 0 to 5")


class ElevatorInputs:
    """Snapshot of the position, door feedback, and physical controls."""

    def __init__(
        self,
        current_floor: int = MAX_FLOOR,
        floor_aligned: bool = True,
        door_closed: bool = True,
        door_locked: bool = True,
        door_open: bool = False,
        door_obstruction: bool = False,
        emergency_stop: bool = True,
        mains_power_ok: bool = True,
        reset_pb: bool = False,
        cabin_key_1: bool = False,
        cabin_key_2: bool = False,
    ) -> None:
        self.current_floor = current_floor
        self.floor_aligned = floor_aligned
        self.door_closed = door_closed
        self.door_locked = door_locked
        self.door_open = door_open
        self.door_obstruction = door_obstruction
        self.emergency_stop = emergency_stop
        self.mains_power_ok = mains_power_ok
        self.reset_pb = reset_pb
        self.cabin_key_1 = cabin_key_1
        self.cabin_key_2 = cabin_key_2


class ElevatorOutputs:
    """Logical outputs for one scan. The default applies the brake."""

    def __init__(
        self,
        motor_up: bool = False,
        motor_down: bool = False,
        safety_brake: bool = True,
        door_open_cmd: bool = False,
        door_close_cmd: bool = False,
        door_lock_cmd: bool = False,
        forced_door_alarm: bool = False,
        power_fail_light: bool = False,
        fault_light: bool = False,
    ) -> None:
        self.motor_up = motor_up
        self.motor_down = motor_down
        self.safety_brake = safety_brake
        self.door_open_cmd = door_open_cmd
        self.door_close_cmd = door_close_cmd
        self.door_lock_cmd = door_lock_cmd
        self.forced_door_alarm = forced_door_alarm
        self.power_fail_light = power_fail_light
        self.fault_light = fault_light


class ElevatorControllerProtocol(Protocol):
    def enqueue_call(
        self, call_floor: int, from_cabin: bool, cabin_key_1: bool, cabin_key_2: bool
    ) -> bool: ...

    def step(self, inputs: ElevatorInputs, now_ms: int, ticks_diff_fn=ticks_diff_30) -> str: ...

    def get_outputs(self) -> ElevatorOutputs: ...


class FloorQueue:
    """FIFO of floor numbers with an explicit capacity."""

    def __init__(self) -> None:
        self._floors = []

    def append(self, floor: int) -> None:
        _validate_floor(floor)
        if len(self._floors) >= QUEUE_CAPACITY:
            raise QueueFullError("Floor queue is full")
        self._floors.append(floor)

    def popleft(self) -> int:
        return self._floors.pop(0)

    def has_calls(self) -> bool:
        return bool(self._floors)

    def contains(self, floor: int) -> bool:
        return floor in self._floors

    def discard(self, floor: int) -> None:
        if self.contains(floor):
            self._floors.remove(floor)

    def clear(self) -> None:
        self._floors = []

    def snapshot(self) -> tuple:
        return tuple(self._floors)


class BaseElevator:
    def __init__(self) -> None:
        self.state = IDLE
        self.current_floor = MAX_FLOOR
        self.target_floor = None
        self._queue = FloorQueue()
        self._outputs = ElevatorOutputs()

    def pending_floors(self) -> tuple:
        return self._queue.snapshot()

    def get_outputs(self) -> ElevatorOutputs:
        return self._outputs

    def enqueue_call(
        self, call_floor: int, from_cabin: bool, cabin_key_1: bool, cabin_key_2: bool
    ) -> bool:
        """Validate and enqueue a new destination. Return False for a duplicate."""
        _validate_floor(call_floor)
        self._authorize_call(call_floor, from_cabin, cabin_key_1, cabin_key_2)
        if self.state in (FAULT, POWER_LOSS):
            raise ElevatorError("The controller requires a reset")
        if (
            self._queue.contains(call_floor)
            or call_floor == self.target_floor
            or (not self._moving() and call_floor == self.current_floor)
        ):
            return False
        self._queue.append(call_floor)
        return True

    def _authorize_call(self, floor: int, from_cabin: bool, key_1: bool, key_2: bool) -> None:
        """Allow a subclass to apply access rules before enqueueing."""

    def _moving(self) -> bool:
        return self.state in (MOVING_UP, MOVING_DOWN)

    def _door_secure(self, inputs: ElevatorInputs) -> bool:
        return inputs.door_closed and inputs.door_locked and not inputs.door_open

    def _require_traction(self, inputs: ElevatorInputs) -> None:
        if not self._door_secure(inputs) or inputs.door_obstruction:
            raise DoorInterlockError("Traction requires a closed, locked, clear door")

    def _cancel_calls(self) -> None:
        self.target_floor = None
        self._queue.clear()


class IndustrialElevator(BaseElevator):
    def __init__(self) -> None:
        super().__init__()
        self._reset_held = False
        self._door_open_since = 0
        self._forced_door = False
        self.last_fault = None

    def _authorize_call(self, floor: int, from_cabin: bool, key_1: bool, key_2: bool) -> None:
        if floor == MIN_FLOOR and not (from_cabin and key_1 and key_2):
            raise AccessDeniedError("Floor 0 requires a cabin call and both keys")

    def step(self, inputs: ElevatorInputs, now_ms: int, ticks_diff_fn=ticks_diff_30) -> str:
        """Advance one scan. Latch safety faults and report them through the outputs."""
        reset_edge = inputs.reset_pb and not self._reset_held
        self._reset_held = inputs.reset_pb
        valid_floor = type(inputs.current_floor) is int and MIN_FLOOR <= inputs.current_floor <= MAX_FLOOR
        if inputs.floor_aligned and valid_floor:
            self.current_floor = inputs.current_floor

        if not inputs.mains_power_ok:
            if self.state != POWER_LOSS:
                self._cancel_calls()
            self.state = POWER_LOSS
        elif self.state in (FAULT, POWER_LOSS):
            if (
                reset_edge
                and inputs.emergency_stop
                and inputs.floor_aligned
                and valid_floor
                and self._door_secure(inputs)
                and not inputs.door_obstruction
            ):
                self._forced_door = False
                self.last_fault = None
                self.state = IDLE
        else:
            try:
                self._advance(inputs, now_ms, valid_floor, ticks_diff_fn)
            except ElevatorError as error:
                self._cancel_calls()
                self.last_fault = str(error)
                self.state = FAULT

        self._publish_outputs(inputs)
        return self.state

    def _advance(self, inputs: ElevatorInputs, now_ms: int, valid_floor: bool, ticks_diff_fn) -> None:
        secure = self._door_secure(inputs)
        # Door travel is expected only during the commanded door cycle at a landing.
        if not secure and (not inputs.floor_aligned or self.state in (IDLE, MOVING_UP, MOVING_DOWN)):
            self._forced_door = True
            raise DoorInterlockError("Door feedback lost outside an authorized door cycle")
        if not inputs.emergency_stop:
            raise ElevatorError("Emergency stop is open")
        if inputs.door_open and (inputs.door_closed or inputs.door_locked):
            raise DoorInterlockError("Door feedback is contradictory")
        if inputs.floor_aligned and not valid_floor:
            raise InvalidFloorError("Position encoder reported an invalid landing")
        if not inputs.floor_aligned and not self._moving():
            raise DoorInterlockError("A stopped cabin must be aligned with a landing")
        if not (inputs.cabin_key_1 and inputs.cabin_key_2):
            self._queue.discard(MIN_FLOOR)

        if self._moving():
            self._require_traction(inputs)
            if inputs.floor_aligned and self.current_floor == self.target_floor:
                self.target_floor = None
                self.state = DOOR_OPENING
        elif self.state == IDLE:
            if self._queue.has_calls() and not inputs.door_obstruction:
                self._require_traction(inputs)
                self.target_floor = self._queue.popleft()
                if self.target_floor == self.current_floor:
                    self.target_floor = None
                    self.state = DOOR_OPENING
                elif self.target_floor > self.current_floor:
                    self.state = MOVING_UP
                else:
                    self.state = MOVING_DOWN
        elif self.state == DOOR_OPENING:
            if inputs.door_open:
                self._door_open_since = now_ms
                self.state = DOOR_OPEN
        elif self.state == DOOR_OPEN:
            if not inputs.door_open:
                self.state = DOOR_OPENING
            elif inputs.door_obstruction:
                self._door_open_since = now_ms
            elif ticks_diff_fn(now_ms, self._door_open_since) >= DOOR_OPEN_HOLD_MS:
                self.state = DOOR_CLOSING
        elif self.state == DOOR_CLOSING:
            if inputs.door_obstruction:
                self.state = DOOR_OPENING
            elif secure:
                self.state = IDLE

    def _publish_outputs(self, inputs: ElevatorInputs) -> None:
        moving = self._moving()
        closing = self.state == DOOR_CLOSING
        self._outputs = ElevatorOutputs(
            motor_up=self.state == MOVING_UP,
            motor_down=self.state == MOVING_DOWN,
            safety_brake=not moving,
            door_open_cmd=self.state in (DOOR_OPENING, DOOR_OPEN),
            door_close_cmd=closing and not inputs.door_closed,
            door_lock_cmd=moving or self.state == IDLE or (closing and inputs.door_closed),
            forced_door_alarm=self._forced_door,
            power_fail_light=self.state == POWER_LOSS,
            fault_light=self.state == FAULT or self.last_fault is not None,
        )
