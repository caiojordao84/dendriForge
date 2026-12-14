#!/usr/bin/env python3
"""Host deterministic oracle for MPY-011 (Capacitive Soil Irrigation & Hysteresis)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-011"
CORE_SRC = CASE_DIR / "irrigation_core.py"
BOARD_SRC = CASE_DIR / "mpy-011-capacitive-irrigation.py"


def check_syntax_and_ast() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    board_text = BOARD_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        compile(ast.parse(board_text, filename=str(BOARD_SRC)), str(BOARD_SRC), "exec")

    final_ann = [
        n
        for n in core_tree.body
        if isinstance(n, ast.AnnAssign)
        and isinstance(n.annotation, ast.Subscript)
        and isinstance(n.annotation.value, ast.Name)
        and n.annotation.value.id == "Final"
    ]
    assert len(final_ann) >= 10, "Expected Final[int] annotated constants"


def check_calibration_and_faults() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import irrigation_core as ic
    finally:
        sys.path.pop(0)

    assert ic.calibrate_moisture(200) == 100
    assert ic.calibrate_moisture(900) == 0
    assert ic.calibrate_moisture(550) == 50
    assert ic.calibrate_moisture(100) == 100
    assert ic.calibrate_moisture(1000) == 0

    assert ic.is_sensor_fault(9) is True
    assert ic.is_sensor_fault(10) is False
    assert ic.is_sensor_fault(1010) is False
    assert ic.is_sensor_fault(1011) is True


def check_hysteresis_lockouts_and_rollover() -> None:
    import irrigation_core as ic

    start = TICKS_MAX - 1500
    sim = SimEnvironment(start_ms=start)
    mod = sim.load_module(BOARD_SRC, "mpy_011")

    def set_10bit(counts: int) -> None:
        sim.set_adc_u16(mod.PIN_ADC_SOIL, counts << 6)

    mod.setup()
    ctrl = mod.get_controller()
    reads = []
    read_u16 = mod._adc.read_u16

    def record_read():
        reads.append(sim.now_ms)
        return read_u16()

    mod._adc.read_u16 = record_read
    assert sim.get_pin(mod.PIN_PUMP) == 0
    assert sim.get_pin(mod.PIN_FAULT_LED) == 0

    # Deadband when pump is OFF: 65% moisture (raw ~ 445 -> 65%) keeps pump OFF
    set_10bit(445)
    pump_on, fault, sampled = mod.loop()
    assert sampled is True and fault is False and pump_on is False
    assert 50 <= ctrl.moisture_pct < 80
    assert sim.get_pin(mod.PIN_PUMP) == 0

    # Dry soil (< 50%, raw = 800 -> ~14%) triggers pump ON
    sim.advance_ms(1000)
    set_10bit(800)
    pump_on, fault, sampled = mod.loop()
    assert sampled is True and pump_on is True and fault is False
    assert sim.get_pin(mod.PIN_PUMP) == 1

    # Gate blocks sampling before READ_PERIOD_MS (999 ms elapsed across 30-bit rollover)
    sim.advance_ms(999)
    set_10bit(200)  # wet reading should be ignored until 1000 ms
    pump_on, fault, sampled = mod.loop()
    assert sampled is False and pump_on is True
    assert reads == [start, start + 1000]

    # Wet reading after 1000 ms (total pump ON = 1000 ms < PUMP_MIN_ON_MS 2000 ms) -> stays ON!
    sim.advance_ms(1)
    pump_on, fault, sampled = mod.loop()
    assert sampled is True and pump_on is True
    assert reads[-1] == start + 2000
    assert sim.get_pin(mod.PIN_PUMP) == 1

    # Deadband while pump is ON: 65% keeps pump ON
    sim.advance_ms(1000)  # pump ON now 2000 ms
    set_10bit(445)
    pump_on, fault, sampled = mod.loop()
    assert sampled is True and pump_on is True

    # Wet threshold (>= 80%, raw = 250 -> 92%) after PUMP_MIN_ON_MS -> turns pump OFF
    sim.advance_ms(1000)
    set_10bit(250)
    pump_on, fault, sampled = mod.loop()
    assert sampled is True and pump_on is False
    assert sim.get_pin(mod.PIN_PUMP) == 0

    # Max on-time safety lockout (30000 ms)
    sim.advance_ms(1000)
    set_10bit(800)
    assert mod.loop() == (True, False, True)
    sim.advance_ms(ic.PUMP_MAX_ON_MS)
    assert mod.loop() == (False, False, True)
    assert ctrl.max_on_lockout is True and sim.get_pin(mod.PIN_PUMP) == 0

    # Still locked out on subsequent dry read until wet recovery
    sim.advance_ms(1000)
    assert mod.loop() == (False, False, True)
    sim.advance_ms(1000)
    set_10bit(250)  # wet clears lockout
    assert mod.loop() == (False, False, True)
    assert ctrl.max_on_lockout is False

    # Sensor fault (< 10 or > 1010) cuts active pump and increments consecutive_faults
    sim.advance_ms(1000)
    set_10bit(800)
    assert mod.loop() == (True, False, True)
    sim.advance_ms(1000)
    set_10bit(5)  # shorted sensor
    assert mod.loop() == (False, True, True)
    assert sim.get_pin(mod.PIN_PUMP) == 0 and sim.get_pin(mod.PIN_FAULT_LED) == 1
    assert ctrl.consecutive_faults == 1

    sim.advance_ms(1000)
    set_10bit(1020)  # open sensor
    assert mod.loop() == (False, True, True)
    assert ctrl.consecutive_faults == 2

    # Sensor recovery resets fault flag and consecutive_faults
    sim.advance_ms(1000)
    set_10bit(550)
    assert mod.loop() == (False, False, True)
    assert ctrl.consecutive_faults == 0 and sim.get_pin(mod.PIN_FAULT_LED) == 0
    assert sim.sleep_calls == 0


def run() -> None:
    check_syntax_and_ast()
    check_calibration_and_faults()
    check_hysteresis_lockouts_and_rollover()


if __name__ == "__main__":
    run()
