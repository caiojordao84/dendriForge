#!/usr/bin/env python3
"""Host deterministic oracle for MPY-003 (ADC calibration, clamping, PWM, reduced ratio)."""

import math
from pathlib import Path
import re
import sys
import warnings

from mpy_shim import SimADC, SimEnvironment, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-003"
CORE_SRC = CASE_DIR / "calibration_core.py"
PICO_SRC = CASE_DIR / "mpy-003-pico-adc-pwm.py"
ESP32_SRC = CASE_DIR / "mpy-003-esp32-adc-pwm.py"


def check_syntax_and_literals() -> None:
    texts = {}
    for path in (CORE_SRC, PICO_SRC, ESP32_SRC):
        text = path.read_text(encoding="utf-8")
        with warnings.catch_warnings():
            warnings.simplefilter("error", SyntaxWarning)
            compile(text, str(path), "exec")
        texts[path.name] = text

    combined = "\n".join(texts.values())
    for pat in (
        r"(?<!\w)\.5\b",
        r"\b1\.(?!\d)",
        r"\b3\.3e0\b",
        r"\b2\.5e3\b",
        r"\b4\.095e3\b",
        r"\b6\.5535E4\b",
        r"\bread_u16\s*\(",
        r"\bread\s*\(",
        r"\bduty_u16\s*\(",
        r"\bdef reduce_ratio\s*\(",
    ):
        assert re.search(pat, combined), f"Missing required construct: {pat}"


def check_reduce_ratio_and_core() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import calibration_core as cc
    finally:
        sys.path.pop(0)

    assert cc.reduce_ratio(0, 65_535) == (0, 1)
    assert cc.reduce_ratio(65_535, 65_535) == (1, 1)
    assert cc.reduce_ratio(13_107, 65_535) == (1, 5)
    assert cc.reduce_ratio(21_845, 65_535) == (1, 3)
    assert cc.reduce_ratio(250, 1000) == (1, 4)
    assert cc.reduce_ratio(500, 1000) == (1, 2)
    assert cc.reduce_ratio(750, 1000) == (3, 4)

    for bad_den in (0, -5):
        try:
            cc.reduce_ratio(1, bad_den)
        except ValueError:
            pass
        else:
            raise AssertionError(f"Expected ValueError for denominator {bad_den}")

    try:
        cc.ExhaustCalibrator("UNO")
    except ValueError:
        pass
    else:
        raise AssertionError("Unknown board profile must raise ValueError")

    pico = cc.ExhaustCalibrator(cc.BOARD_PICO)
    esp = cc.ExhaustCalibrator(cc.BOARD_ESP32)

    # Exact under-range / boundary / active / over-range checks on Pico
    v, n, d, st, rn, rd = pico.evaluate(0)
    assert st == cc.RANGE_UNDER and n == 0.0 and d == 0 and (rn, rd) == (0, 1) and v == 0.0

    _, n, d, st, rn, rd = pico.evaluate(9_929)  # 0.49997 V -> UNDER_RANGE
    assert st == cc.RANGE_UNDER and n == 0.0 and d == 0 and (rn, rd) == (0, 1)

    _, n, d, st, rn, rd = pico.evaluate(19_859)  # 1.000 V -> 20% -> 13107 = 1/5
    assert st == cc.RANGE_OK and d == 13_107 and (rn, rd) == (1, 5), (n, d, rn, rd)

    _, n, d, st, rn, rd = pico.evaluate(59_577)  # 2.99999 V -> 100% -> 65535 = 1/1
    assert st == cc.RANGE_OK and d == 65_535 and (rn, rd) == (1, 1), (n, d, rn, rd)

    _, n, d, st, rn, rd = pico.evaluate(65_535)  # 3.3 V -> OVER_RANGE clamped
    assert st == cc.RANGE_OVER and n == 1.0 and d == 65_535 and (rn, rd) == (1, 1)

    # Cross-board parity at identical physical voltages (quantized to 16-bit vs 12-bit ADC)
    for volts in (0.2, 0.49, 0.51, 1.0, 1.75, 2.375, 2.99, 3.2):
        raw_p = round((volts / 3.3) * 65_535)
        raw_e = round((volts / 3.3) * 4_095)
        vp, np_, dp, stp, rnp, rdp = pico.evaluate(raw_p)
        ve, ne, de, ste, rne, rde = esp.evaluate(raw_e)
        assert stp == ste, (volts, stp, ste)
        assert abs(vp - ve) < 0.002, (volts, vp, ve)
        assert abs(np_ - ne) < 0.001, (volts, np_, ne)
        assert abs(dp - de) <= 24, (volts, dp, de)
        assert math.gcd(rnp, rdp) == 1 and math.gcd(rne, rde) == 1


def check_board_adapters() -> None:
    # 1. Raspberry Pi Pico (read_u16 + duty_u16 + 30-bit ticks wrap)
    sim_p = SimEnvironment(start_ms=TICKS_MAX - 5)
    pico_mod = sim_p.load_module(PICO_SRC, "mpy_003_pico")
    pico_mod.setup()

    assert sim_p.get_pwm_freq(pico_mod.PIN_PWM) == 2500
    assert sim_p.get_pwm_duty(pico_mod.PIN_PWM) == 0

    sim_p.set_adc_u16(pico_mod.PIN_ADC, 19_859)  # 1.0 V -> duty 13107
    sim_p.advance_ms(19)
    assert pico_mod.loop() is None
    sim_p.advance_ms(1)  # crosses 2^30 -> 0 cleanly
    res = pico_mod.loop()
    assert res is not None and res[2] == 13_107 and res[3] == 0
    assert sim_p.get_pwm_duty(pico_mod.PIN_PWM) == 13_107

    sim_p.set_adc_u16(pico_mod.PIN_ADC, 65_535)  # 3.3 V -> OVER_RANGE, 65535
    sim_p.advance_ms(20)
    res2 = pico_mod.loop()
    assert res2 is not None and res2[2] == 65_535 and res2[3] == 2
    assert sim_p.pwm_events[-2][2] == 13_107 and sim_p.pwm_events[-1][2] == 65_535
    assert sim_p.sleep_calls == 0

    # 2. ESP32 (12-bit read + ATTN_11DB + duty_u16)
    sim_e = SimEnvironment(start_ms=0)
    esp_mod = sim_e.load_module(ESP32_SRC, "mpy_003_esp32")
    esp_mod.setup()

    assert sim_e.adc_atten[esp_mod.PIN_ADC] == SimADC.ATTN_11DB
    assert sim_e.adc_width[esp_mod.PIN_ADC] == SimADC.WIDTH_12BIT
    assert sim_e.get_pwm_freq(esp_mod.PIN_PWM) == 2500
    assert sim_e.get_pwm_duty(esp_mod.PIN_PWM) == 0

    sim_e.set_adc_raw(esp_mod.PIN_ADC, 500)  # ~0.403 V -> UNDER_RANGE -> 0
    sim_e.advance_ms(20)
    r_under = esp_mod.loop()
    assert r_under is not None and r_under[2] == 0 and r_under[3] == 1

    sim_e.set_adc_raw(esp_mod.PIN_ADC, 2_172)  # ~1.750 V -> ~50%
    sim_e.advance_ms(20)
    r_mid = esp_mod.loop()
    assert r_mid is not None and r_mid[3] == 0 and 32_750 <= r_mid[2] <= 32_790
    assert sim_e.get_pwm_duty(esp_mod.PIN_PWM) == r_mid[2]
    assert sim_e.sleep_calls == 0


def main() -> None:
    check_syntax_and_literals()
    check_reduce_ratio_and_core()
    check_board_adapters()


if __name__ == "__main__":
    main()
