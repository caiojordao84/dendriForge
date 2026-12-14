#!/usr/bin/env python3
"""Host deterministic oracle for MPY-026 (Async uasyncio Irrigation & Telemetry Node)."""

import ast
import asyncio
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, SimPin, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-026"
DRIVER_SRC = CASE_DIR / "sht3x_driver.py"
CORE_SRC = CASE_DIR / "async_irrigation_core.py"
BOARD_SRC = CASE_DIR / "mpy-026-pico-async-irrigation.py"


def check_syntax_and_ast() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    driver_text = DRIVER_SRC.read_text(encoding="utf-8")
    board_text = BOARD_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        driver_tree = ast.parse(driver_text, filename=str(DRIVER_SRC))
        compile(driver_tree, str(DRIVER_SRC), "exec")
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        board_tree = ast.parse(board_text, filename=str(BOARD_SRC))
        compile(board_tree, str(BOARD_SRC), "exec")

    async_defs = [
        n.name
        for n in ast.walk(core_tree)
        if isinstance(n, ast.AsyncFunctionDef)
    ]
    awaits = [n for n in ast.walk(core_tree) if isinstance(n, ast.Await)]
    assert {"poll_task", "watchdog_task", "run_cycles"}.issubset(set(async_defs)), async_defs
    assert len(awaits) >= 3
    assert "WDT(" in board_text and "crc8_sht3x" in driver_text


def check_sht3x_crc_and_soil_calibration() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import sht3x_driver as sht
        import async_irrigation_core as core
    finally:
        sys.path.pop(0)

    # SHT3x CRC-8 encode/decode roundtrip & corruption rejection
    frame = sht.encode_sht3x_frame(225, 480)
    assert len(frame) == 6
    decoded = sht.decode_sht3x_frame(frame)
    assert decoded == (225, 480), decoded

    bad_crc = bytearray(frame)
    bad_crc[2] ^= 0x01
    assert sht.decode_sht3x_frame(bytes(bad_crc)) is None

    # Soil ADC calibration boundaries & faults
    assert core.calibrate_soil_pct(99) is None
    assert core.calibrate_soil_pct(4001) is None
    assert core.calibrate_soil_pct(3200) == 0
    assert core.calibrate_soil_pct(2200) == 50
    assert core.calibrate_soil_pct(1200) == 100


def _run_reproducible_trace(instance_tag: str) -> list:
    import sht3x_driver as sht

    sim = SimEnvironment(start_ms=TICKS_MAX - 10_000)
    mod = sim.load_module(BOARD_SRC, f"mpy_026_{instance_tag}")
    mod.setup(enable_wdt=True)

    assert sim.wdt_timeout_ms == 8000
    assert sim.get_pin_mode(mod.PIN_TANK_FLOAT) == SimPin.IN
    assert sim.get_pin(mod.PIN_VALVE) == 0 and sim.get_pin(mod.PIN_ALARM_LED) == 0

    node = mod.get_node()
    events: list[tuple] = []
    node.valve_entity.callbacks.add(lambda v: events.append(("valve", v)))
    node.soil_moisture.callbacks.add(lambda v: events.append(("soil", v)))
    node.alarm_callbacks.add(lambda code, active: events.append(("alarm", code, active)))

    # Reproducible sensor trajectory: (temp_dc, hum_dp, corrupt_crc_or_nack, soil_adc, tank_ok)
    # Deadband hysteresis, frost hysteresis, tank low, 2-error debounce fault, and 30s runtime latch
    trace = [
        # 0: 45% (2300) in deadband -> valve stays OFF
        (220, 500, None, 2300, True),
        # 1: 20% (<30%) -> valve opens
        (220, 500, None, 2800, True),
        # 2: 40% (2400) inside deadband -> valve stays OPEN
        (220, 500, None, 2400, True),
        # 3: 60% (>=55%) -> valve closes
        (220, 500, None, 2000, True),
        # 4: dry 20%, frost 3.5 C (35 dc <= 40) -> frost lockout blocks valve
        (35, 500, None, 2800, True),
        # 5: temp 5.0 C (50 dc) hysteresis keeps frost lockout active
        (50, 500, None, 2800, True),
        # 6: temp 6.5 C (65 dc >= 60) clears frost -> dry soil opens valve
        (65, 500, None, 2800, True),
        # 7: tank low -> cuts valve immediately & raises ALARM_TANK_LOW
        (220, 500, None, 2800, False),
        # 8: tank ok again -> valve re-opens
        (220, 500, None, 2800, True),
        # 9: single SHT3x CRC error -> cuts the valve before the fault alarm latches
        (220, 500, "bad_crc", 2800, True),
        # 10: second consecutive I2C NACK -> latches SENSOR_FAULT and closes valve
        (220, 500, "nack", 2800, True),
        # 11: valid sensors recover immediately from debounced SENSOR_FAULT
        (220, 500, None, 2800, True),
    ]

    def apply_sample(idx: int) -> None:
        t_dc, h_dp, err, adc_raw, tank_ok = trace[idx]
        if err == "nack":
            sim.set_i2c_read(mod.SHT3X_ADDR, None)
        elif err == "bad_crc":
            bad = bytearray(sht.encode_sht3x_frame(t_dc, h_dp))
            bad[5] ^= 0xFF
            sim.set_i2c_read(mod.SHT3X_ADDR, bytes(bad))
        else:
            sim.set_i2c_read(mod.SHT3X_ADDR, sht.encode_sht3x_frame(t_dc, h_dp))
        sim.set_adc_u16(mod.PIN_ADC_SOIL, adc_raw << mod.ADC_SHIFT_16_TO_12)
        sim.set_input_pin(mod.PIN_TANK_FLOAT, 0 if tank_ok else 1)

    step_idx = [0]
    valve_trace = []
    readfrom = mod._hw["transport"]._i2c.readfrom

    def read_converted_frame(addr, length):
        sent_at, _, data, _ = sim.i2c_transfers[-1]
        assert data == sht.SHT3X_CMD_MEAS_HIGH and sim.now_ms - sent_at >= sht.SHT3X_CONVERSION_MS
        return readfrom(addr, length)

    mod._hw["transport"]._i2c.readfrom = read_converted_frame
    apply_sample(0)

    async def poll_sleep_ms(ms: int) -> None:
        sim.advance_ms(ms)
        if ms != sht.SHT3X_CONVERSION_MS:
            valve_trace.append(node.valve_open)
            step_idx[0] += 1
            if step_idx[0] < len(trace):
                apply_sample(step_idx[0])
        await asyncio.sleep(0)

    async def wdt_sleep_ms(_ms: int) -> None:
        await asyncio.sleep(0)

    asyncio.run(mod.run_async(cycles=len(trace), sleep_ms_fn=poll_sleep_ms, wdt_sleep_ms_fn=wdt_sleep_ms))

    # Reject manual valve command while an alarm would be active, then trigger 30s runtime latch
    # across 30-bit rollover!
    assert len(sim.wdt_feeds) == len(trace)
    assert valve_trace == [False, True, True, False, False, False, True, False, True, False, False, True]
    assert node.valve_open is True  # opened on step 11 recovery
    sim.advance_ms(30_000)
    mod._hw["transport"]._i2c.readfrom = readfrom
    mod.step_once()
    assert node.max_runtime_latched is True and node.valve_open is False
    assert sim.get_pin(mod.PIN_VALVE) == 0 and sim.get_pin(mod.PIN_ALARM_LED) == 1

    # Manual command must be rejected while max_runtime alarm is active
    assert node.handle_valve_command(True) is False
    node.clear_alarms()
    assert node.any_alarm_active() is False and sim.get_pin(mod.PIN_ALARM_LED) == 0
    assert sim.sleep_calls == 1  # Only the synchronous scan waits in machine time.
    return events


def check_stalled_poll() -> None:
    import async_irrigation_core as core

    now = [0]
    actuator = []
    feeds = []
    node = core.AsyncIrrigationNode(
        lambda: (220, 500, True, 2800, True),
        lambda valve, alarm: actuator.append((valve, alarm)),
        lambda: now[0],
        wdt_feed_fn=lambda: feeds.append(now[0]),
    )
    assert node.handle_valve_command(True) is False
    node.auto_mode = True
    node.update_once()
    node.feed_watchdog()
    assert actuator[-1] == (True, False) and feeds == [0]
    now[0] = 2 * node.update_interval_ms
    node.feed_watchdog()
    assert actuator[-1] == (False, False) and feeds == [0]
    assert node.handle_valve_command(True) is False


def check_deterministic_async_replay() -> None:
    trace_a = _run_reproducible_trace("a")
    trace_b = _run_reproducible_trace("b")
    assert trace_a == trace_b
    # Ensure expected alarm lifecycle occurred: frost(2), tank(1), sensor_fault(0), max_runtime(3)
    alarm_codes_seen = {ev[1] for ev in trace_a if ev[0] == "alarm" and ev[2] is True}
    assert alarm_codes_seen == {0, 1, 2, 3}, alarm_codes_seen


def run() -> None:
    check_syntax_and_ast()
    check_sht3x_crc_and_soil_calibration()
    check_deterministic_async_replay()
    check_stalled_poll()


if __name__ == "__main__":
    run()
