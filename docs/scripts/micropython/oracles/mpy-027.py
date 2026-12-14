#!/usr/bin/env python3
"""Host deterministic oracle for MPY-027 (Multi-Target Portability: Uno, ESP32, Pico)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-027"
SRC_FILES = (
    CASE_DIR / "platform_hal.py",
    CASE_DIR / "timer_core.py",
    CASE_DIR / "controller_core.py",
    CASE_DIR / "mpy-027-portable-controller.py",
)


def check_syntax_and_ast() -> None:
    texts = {}
    for src in SRC_FILES:
        text = src.read_text(encoding="utf-8")
        with warnings.catch_warnings():
            warnings.simplefilter("error", SyntaxWarning)
            tree = ast.parse(text, filename=str(src))
            compile(tree, str(src), "exec")
        texts[src.name] = text

    assert "sys.platform" in texts["platform_hal.py"]
    assert "Timer(" in texts["mpy-027-portable-controller.py"]
    assert "div_fail" not in texts["controller_core.py"]
    core_tree = ast.parse(texts["controller_core.py"])
    assert not any(isinstance(n, ast.Div) for n in ast.walk(core_tree))
    assert not any(
        isinstance(n, ast.Constant) and isinstance(n.value, float) for n in ast.walk(core_tree)
    )


def check_profiles_channels_and_physical_scales() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import platform_hal as ph
        import controller_core as cc
    finally:
        sys.path.pop(0)

    # Platform selection via sys.platform names and invalid target guard
    assert ph.select_profile(platform_name="avr").name == "uno"
    assert ph.select_profile(platform_name="esp32").name == "esp32"
    assert ph.select_profile(platform_name="rp2").name == "pico"
    assert ph.select_profile(platform_name="linux").name == "pico"

    try:
        ph.select_profile(target="stm32_unknown")
    except ValueError:
        pass
    else:
        raise AssertionError("Unknown target must raise ValueError")

    # Channel capacity verification & target scaling factors (50% & 100%)
    expected_scales = {
        "uno": (255, 128, 255, 5000, 490, False, True),
        "esp32": (1023, 512, 1023, 3300, 5000, True, False),
        "pico": (4095, 2048, 4095, 3300, 20000, True, False),
    }

    for target_name, (pmax, d50, d100, vref, freq, allow_ch6, reject_ch6) in expected_scales.items():
        prof = ph.select_profile(target=target_name)
        ctrl = cc.PortableController(prof, now_ms=0)
        assert prof.pwm_max == pmax and prof.vref_mv == vref and prof.pwm_freq_hz == freq
        assert cc.scale_duty_raw(500, prof.pwm_max) == d50
        assert cc.scale_duty_raw(1000, prof.pwm_max) == d100
        assert ctrl.assign_pwm_channel(5) is True
        assert ctrl.assign_pwm_channel(6) is allow_ch6
        assert ctrl.assign_pwm_channel(15) is (not reject_ch6)
        assert ctrl.assign_pwm_channel(16) is False


def _run_target_trace(target_name: str, platform_override: str = None) -> tuple:
    import controller_core as cc

    sim = SimEnvironment(start_ms=TICKS_MAX - 25)
    mod = sim.load_module(CASE_DIR / "mpy-027-portable-controller.py", f"mpy_027_{target_name}")
    mod.setup(target=None if platform_override else target_name, platform_name=platform_override, use_hw_timer=True)

    prof = mod.get_profile()
    ctrl = mod.get_controller()
    assert prof.name == target_name
    assert sim.get_pwm_freq(prof.pin_pwm) == prof.pwm_freq_hz
    assert sim.timer_configs == [(0 if target_name == "esp32" else -1, 1, 10)]

    def set_inputs(permille: int, enable_ok: bool, reverse_req: bool) -> None:
        raw_target = (permille * prof.adc_max + 500) // 1000
        if prof.use_adc_read12:
            sim.set_adc_raw(prof.pin_adc, raw_target)
        else:
            sim.set_adc_u16(prof.pin_adc, raw_target << prof.adc_shift_from_u16)
        sim.set_input_pin(prof.pin_enable, 0 if enable_ok else 1)
        sim.set_input_pin(prof.pin_reverse, 0 if reverse_req else 1)

    logical_trace: list[tuple[int, bool, bool]] = []
    pwm_raw_samples: list[int] = []

    write_direction = mod._hw["dir_pin"].value

    def check_direction_write(level):
        assert sim.get_pwm_duty(prof.pin_pwm) == 0
        write_direction(level)

    mod._hw["dir_pin"].value = check_direction_write

    def tick_and_record(permille: int, enable_ok: bool, reverse_req: bool) -> None:
        set_inputs(permille, enable_ok, reverse_req)
        sim.advance_ms(10)
        res = mod.loop()
        assert res[0] is True
        _upd, p_out, pwm_raw, _u16, rev, flt = res
        logical_trace.append((p_out, rev, flt))
        pwm_raw_samples.append(pwm_raw)

    # Phase 1: Deadband (30‰ -> 0‰)
    tick_and_record(30, True, False)

    # Phase 2: Ramp up toward 500‰ (5 ticks of +100‰ -> reaches 500‰)
    for _ in range(5):
        tick_and_record(500, True, False)

    # A notification immediately after an update cannot squeeze in an extra ramp step.
    ctrl.timer.mark_due()
    assert mod.loop()[0] is False and ctrl.logical_permille == 500

    # Phase 3: Reverse request -> must ramp down to 0 before flipping direction_rev!
    for _ in range(8):
        tick_and_record(300, True, True)

    # Phase 4: Enable fault immediate cutoff -> keep command non-zero (fault stays latched), then 0 clears
    set_inputs(300, False, True)
    res_imm = mod.loop()  # Immediate protection without waiting 10 ms!
    logical_trace.append((res_imm[1], res_imm[4], res_imm[5]))
    pwm_raw_samples.append(res_imm[2])

    tick_and_record(300, True, True)  # Fault still latched until command returns to deadband
    tick_and_record(0, True, True)    # Zero command clears fault safely

    # Phase 5: Out-of-range ADC injection fault verified directly on core
    out_of_range = ctrl.step(sim.now_ms, prof.adc_max + 1, True, False)
    assert out_of_range[5] is True and out_of_range[2] == 0

    def broken_adc():
        raise OSError("ADC unavailable")

    mod._hw["adc"].read = broken_adc
    mod._hw["adc"].read_u16 = broken_adc
    assert mod.loop()[5] is True and sim.get_pin(prof.pin_fault)
    assert sim.get_pwm_duty(prof.pin_pwm) == 0

    assert sim.timer_fires >= 15
    assert sim.sleep_calls == 0
    mod.deinit()
    assert mod.get_controller() is None and mod.loop()[0] is False
    assert sim.get_pwm_duty(prof.pin_pwm) == 0 and prof.pin_pwm in sim.pwm_deinit
    return (logical_trace, pwm_raw_samples, prof.pwm_max)


def check_cross_target_identical_sequence() -> None:
    trace_uno, pwm_uno, max_uno = _run_target_trace("uno", platform_override="avr")
    trace_esp, pwm_esp, max_esp = _run_target_trace("esp32", platform_override="esp32")
    trace_pico, pwm_pico, max_pico = _run_target_trace("pico", platform_override="rp2")

    # Identical logical sequence across Uno, ESP32, and Pico!
    assert trace_uno == trace_esp == trace_pico
    assert (max_uno, max_esp, max_pico) == (255, 1023, 4095)

    # Verify target-specific PWM raw outputs at 50% step (index 5 -> 500‰)
    assert trace_uno[5] == (500, False, False)
    assert (pwm_uno[5], pwm_esp[5], pwm_pico[5]) == (128, 512, 2048)

    # Verify reversal never flipped direction while permille > 0
    for idx in range(1, len(trace_pico)):
        if trace_pico[idx][1] != trace_pico[idx - 1][1]:
            assert trace_pico[idx][0] == 0, (idx, trace_pico[idx - 1], trace_pico[idx])


def run() -> None:
    check_syntax_and_ast()
    check_profiles_channels_and_physical_scales()
    check_cross_target_identical_sequence()


if __name__ == "__main__":
    run()
