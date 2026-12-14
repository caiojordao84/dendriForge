# Pure multi-sequence pneumatic station controller for MPY-015 (MCU-agnostic).
# Demonstrates IntEnum (SequenceMode, FaultCode), @dataclass (ValveCmd, StepSpec,
# StationState), one-step scans and a synchronous bench harness,
# and centralized valve interlock enforcement on every output write.

try:
    from dataclasses import dataclass
except ImportError:  # MicroPython fallback without dataclasses module
    def dataclass(cls):
        return cls

try:
    from enum import IntEnum
except ImportError:  # MicroPython fallback without enum module
    class IntEnum(int):
        pass

TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALFPERIOD = 1 << 29

MOVE_TIMEOUT_MS = 3000


def ticks_diff_30(end: int, start: int) -> int:
    """Return the signed difference on a 30-bit tick ring."""
    return ((end - start + TICKS_HALFPERIOD) & TICKS_MAX) - TICKS_HALFPERIOD


class SequenceMode(IntEnum):
    CROSS = 0        # A+ B+ A- B-
    CLAMP_PRESS = 1  # A+ B+ B- A-
    DUAL_CLAMP = 2   # (A+ B+) A- B-
    OVERLAP = 3      # A+ (B+ A-) B-


class FaultCode(IntEnum):
    NONE = 0
    LIMIT_SWITCH_TIMEOUT = 1
    SENSOR_CONFLICT = 2
    INTERLOCK_ERROR = 3
    EMERGENCY_STOP = 4
    INVALID_MODE = 5


@dataclass
class ValveCmd:
    a_ext: bool = False
    a_ret: bool = False
    b_ext: bool = False
    b_ret: bool = False

    def __init__(self, a_ext=False, a_ret=False, b_ext=False, b_ret=False):
        self.a_ext = a_ext
        self.a_ret = a_ret
        self.b_ext = b_ext
        self.b_ret = b_ret


@dataclass
class StepSpec:
    name: str
    cmd: ValveCmd
    expect_a0: bool
    expect_a1: bool
    expect_b0: bool
    expect_b1: bool
    dwell_ms: int = 0

    def __init__(self, name, cmd, expect_a0, expect_a1, expect_b0, expect_b1, dwell_ms=0):
        self.name = name
        self.cmd = cmd
        self.expect_a0 = expect_a0
        self.expect_a1 = expect_a1
        self.expect_b0 = expect_b0
        self.expect_b1 = expect_b1
        self.dwell_ms = dwell_ms


@dataclass
class StationState:
    mode: int = SequenceMode.CROSS
    step_index: int = 0
    fault: FaultCode = FaultCode.NONE
    running: bool = False
    run_light: bool = False
    fault_light: bool = False
    timeout_light: bool = False
    cycles_completed: int = 0


VALVES_OFF = ValveCmd(False, False, False, False)

RECIPES = {
    SequenceMode.CROSS: (
        StepSpec("A+", ValveCmd(True, False, False, False), False, True, True, False),
        StepSpec("B+", ValveCmd(False, False, True, False), False, True, False, True),
        StepSpec("A-", ValveCmd(False, True, False, False), True, False, False, True),
        StepSpec("B-", ValveCmd(False, False, False, True), True, False, True, False),
    ),
    SequenceMode.CLAMP_PRESS: (
        StepSpec("A+", ValveCmd(True, False, False, False), False, True, True, False),
        StepSpec("B+", ValveCmd(False, False, True, False), False, True, False, True),
        StepSpec("B-", ValveCmd(False, False, False, True), False, True, True, False),
        StepSpec("A-", ValveCmd(False, True, False, False), True, False, True, False),
    ),
    SequenceMode.DUAL_CLAMP: (
        StepSpec("A+ B+", ValveCmd(True, False, True, False), False, True, False, True),
        StepSpec("A-", ValveCmd(False, True, False, False), True, False, False, True),
        StepSpec("B-", ValveCmd(False, False, False, True), True, False, True, False),
    ),
    SequenceMode.OVERLAP: (
        StepSpec("A+", ValveCmd(True, False, False, False), False, True, True, False),
        StepSpec("B+ A-", ValveCmd(False, True, True, False), True, False, False, True),
        StepSpec("B-", ValveCmd(False, False, False, True), True, False, True, False),
    ),
}


def has_valve_interlock_violation(cmd: ValveCmd) -> bool:
    """Detect simultaneous opposing commands for either cylinder."""
    return (cmd.a_ext and cmd.a_ret) or (cmd.b_ext and cmd.b_ret)


def has_sensor_conflict(a0: bool, a1: bool, b0: bool, b1: bool) -> bool:
    """Detect two active limit switches on the same cylinder."""
    return (a0 and a1) or (b0 and b1)


def is_at_home(a0: bool, a1: bool, b0: bool, b1: bool) -> bool:
    """Require both cylinders fully retracted before starting."""
    return a0 and b0 and (not a1) and (not b1)


class PneumaticStation:
    def __init__(self, coil_writer=None, light_writer=None) -> None:
        self._coil_writer = coil_writer
        self._light_writer = light_writer
        self.state = StationState()
        self.active_valves = ValveCmd()
        self._step_start_ms = 0
        self._dwell_start_ms = None

    def _sync_lights(self) -> None:
        if self._light_writer is not None:
            self._light_writer(
                self.state.run_light,
                self.state.fault_light,
                self.state.timeout_light,
            )

    def _trigger_fault(self, code: FaultCode, timeout_light: bool = False) -> None:
        self.state.fault = code
        self.state.running = False
        self.state.run_light = False
        self.state.fault_light = True
        self.state.timeout_light = timeout_light
        self.write_valves(VALVES_OFF)
        self._sync_lights()

    def write_valves(self, cmd: ValveCmd) -> bool:
        """Apply the valve interlock before writing the coils."""
        if has_valve_interlock_violation(cmd):
            if self._coil_writer is not None:
                self._coil_writer(False, False, False, False)
            self.active_valves = ValveCmd(False, False, False, False)
            self.state.fault = FaultCode.INTERLOCK_ERROR
            self.state.running = False
            self.state.run_light = False
            self.state.fault_light = True
            self.state.timeout_light = False
            self._sync_lights()
            return False

        if self._coil_writer is not None:
            self._coil_writer(cmd.a_ext, cmd.a_ret, cmd.b_ext, cmd.b_ret)
        self.active_valves = ValveCmd(cmd.a_ext, cmd.a_ret, cmd.b_ext, cmd.b_ret)
        return True

    def reset_fault(self, emergency_ok: bool, a0: bool, a1: bool, b0: bool, b1: bool) -> bool:
        if (not emergency_ok) or has_sensor_conflict(a0, a1, b0, b1):
            return False
        self.state.fault = FaultCode.NONE
        self.state.fault_light = False
        self.state.timeout_light = False
        self.state.running = False
        self.state.run_light = False
        self.write_valves(VALVES_OFF)
        self._sync_lights()
        return True

    def _stop_cycle(self) -> None:
        self.write_valves(VALVES_OFF)
        self.state.running = False
        self.state.run_light = False
        self._sync_lights()

    def _check_inputs(self, inputs: tuple) -> bool:
        a0, a1, b0, b1, stop_ok, emergency_ok = inputs
        if not emergency_ok:
            if self.state.fault != FaultCode.EMERGENCY_STOP:
                self._trigger_fault(FaultCode.EMERGENCY_STOP)
        elif has_sensor_conflict(a0, a1, b0, b1):
            if self.state.fault not in (FaultCode.EMERGENCY_STOP, FaultCode.SENSOR_CONFLICT):
                self._trigger_fault(FaultCode.SENSOR_CONFLICT)
        elif not stop_ok and self.state.running:
            self._stop_cycle()
        return stop_ok and self.state.fault == FaultCode.NONE

    def _enter_step(self, now_ms: int) -> bool:
        self._step_start_ms = now_ms
        self._dwell_start_ms = None
        return self.write_valves(RECIPES[self.state.mode][self.state.step_index].cmd)

    def start_cycle(self, mode: int, inputs: tuple, now_ms: int) -> bool:
        if not self._check_inputs(inputs) or self.state.running:
            return False
        if not is_at_home(*inputs[:4]):
            return False
        if mode not in RECIPES:
            self._trigger_fault(FaultCode.INVALID_MODE)
            return False

        self.state.mode = mode
        self.state.step_index = 0
        self.state.running = True
        self.state.run_light = True
        self._sync_lights()
        return self._enter_step(now_ms)

    def step(self, inputs: tuple, now_ms: int, ticks_diff_fn=ticks_diff_30) -> bool:
        """Advance one scan. Return True when a full cycle completes."""
        if not self._check_inputs(inputs) or not self.state.running:
            return False

        recipe = RECIPES[self.state.mode]
        step = recipe[self.state.step_index]
        target = (step.expect_a0, step.expect_a1, step.expect_b0, step.expect_b1)
        elapsed = ticks_diff_fn(now_ms, self._step_start_ms)

        if inputs[:4] != target:
            self._dwell_start_ms = None
            if elapsed >= MOVE_TIMEOUT_MS:
                self._trigger_fault(FaultCode.LIMIT_SWITCH_TIMEOUT, timeout_light=True)
            return False

        if self._dwell_start_ms is None:
            if elapsed > MOVE_TIMEOUT_MS:
                self._trigger_fault(FaultCode.LIMIT_SWITCH_TIMEOUT, timeout_light=True)
                return False
            self._dwell_start_ms = now_ms

        if ticks_diff_fn(now_ms, self._dwell_start_ms) < step.dwell_ms:
            return False
        if self.state.step_index + 1 < len(recipe):
            self.state.step_index += 1
            self._enter_step(now_ms)
            return False

        self._stop_cycle()
        self.state.cycles_completed += 1
        return True

    def run_cycle(self, mode, poll_inputs, ticks_ms_fn, ticks_diff_fn=ticks_diff_30) -> bool:
        """Run the same scan loop synchronously for the bench harness."""
        inputs = poll_inputs()
        if not self.start_cycle(mode, inputs, ticks_ms_fn()):
            return False
        while self.state.running:
            inputs = poll_inputs()
            if self.step(inputs, ticks_ms_fn(), ticks_diff_fn):
                return True
        return False
