#!/usr/bin/env python3
"""Host deterministic oracle for MPY-022 (Quantized Integer TinyML Inference)."""

import ast
import json
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, SimPin


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-022"
HTTP_CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-021"
CORE_SRC = CASE_DIR / "tinyml_core.py"
BOARD_SRC = CASE_DIR / "mpy-022-tinyml-inference.py"


def check_syntax_and_no_float_ast() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    board_text = BOARD_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        compile(ast.parse(board_text, filename=str(BOARD_SRC)), str(BOARD_SRC), "exec")

    # Zero float literals, zero float() calls, zero true division '/' in tinyml_core.py
    div_nodes = [n for n in ast.walk(core_tree) if isinstance(n, ast.Div)]
    float_consts = [
        n for n in ast.walk(core_tree) if isinstance(n, ast.Constant) and isinstance(n.value, float)
    ]
    float_calls = [
        n
        for n in ast.walk(core_tree)
        if isinstance(n, ast.Call) and isinstance(n.func, ast.Name) and n.func.id == "float"
    ]
    assert not div_nodes, div_nodes
    assert not float_consts, float_consts
    assert not float_calls, float_calls


def check_rounding_clamping_golden_and_extremes() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import tinyml_core as tc
    finally:
        sys.path.pop(0)

    # Immutable tuples for static tables and Golden Vectors
    assert isinstance(tc.W1, tuple) and all(isinstance(r, tuple) for r in tc.W1)
    assert isinstance(tc.B1, tuple) and isinstance(tc.B2, tuple)
    assert isinstance(tc.W2, tuple) and all(isinstance(r, tuple) for r in tc.W2)
    assert isinstance(tc.GOLDEN_VECTORS, tuple) and len(tc.GOLDEN_VECTORS) == 4

    # Symmetric Round-Half-Away-From-Zero at shift=7 (div=128, half=64)
    assert tc.requantize_round(63, 7) == 0
    assert tc.requantize_round(64, 7) == 1
    assert tc.requantize_round(-63, 7) == 0
    assert tc.requantize_round(-64, 7) == -1
    assert tc.requantize_round(191, 7) == 1
    assert tc.requantize_round(192, 7) == 2
    assert tc.requantize_round(-191, 7) == -1
    assert tc.requantize_round(-192, 7) == -2

    # Clamping checks
    assert [tc.clamp_relu_i8(v) for v in (-25, 0, 50, 180)] == [0, 0, 50, 127]
    assert [tc.clamp_i8(v) for v in (-200, -128, 127, 210)] == [-128, -128, 127, 127]

    # Bit-exact Golden Vectors matching CPP-022
    for x, exp_logits, exp_cls, exp_alert in tc.GOLDEN_VECTORS:
        res = tc.run_inference(x)
        assert res.logits == exp_logits, (res.logits, exp_logits)
        assert res.predicted == exp_cls
        assert res.alert_active is exp_alert

    # Extreme input boundaries keep logits in [-128, 127]
    for extreme_vec in ((-128,) * 8, (127,) * 8):
        res_ext = tc.run_inference(extreme_vec)
        assert len(res_ext.logits) == 4
        assert all(-128 <= val <= 127 for val in res_ext.logits), res_ext.logits
        assert res_ext.predicted in (0, 1, 2, 3)

    # Deterministic tie-breaking: strict '>' picks lowest index
    assert tc.classify((40, 40, 10, -5)) == 0
    assert tc.classify((-10, 25, 25, 0)) == 1
    assert tc.classify((5, 5, 5, 5)) == 0

    try:
        tc.run_inference((1, 2, 3))
    except ValueError:
        pass
    else:
        raise AssertionError("Expected ValueError for non-8-band input")


def check_adapter_gpio_and_status_integration() -> None:
    import tinyml_core as tc

    sim = SimEnvironment(start_ms=0)
    mod = sim.load_module(BOARD_SRC, "mpy_022")
    mod.setup()

    for p in (mod.PIN_CLASS_BIT0, mod.PIN_CLASS_BIT1, mod.PIN_ALERT_LED, mod.PIN_BUZZER):
        assert sim.get_pin_mode(p) == SimPin.OUT
        assert sim.get_pin(p) == 0

    for x, exp_logits, exp_cls, exp_alert in tc.GOLDEN_VECTORS:
        mod.queue_sample(x)
        res = mod.loop()
        assert res.logits == exp_logits
        assert sim.get_pin(mod.PIN_CLASS_BIT0) == (exp_cls & 0x01)
        assert sim.get_pin(mod.PIN_CLASS_BIT1) == ((exp_cls >> 1) & 0x01)
        assert sim.get_pin(mod.PIN_ALERT_LED) == (1 if exp_alert else 0)
        assert sim.get_pin(mod.PIN_BUZZER) == (1 if exp_alert else 0)

    # Confirm telemetry integrates cleanly with MPY-021 JSON encoder & /status contract
    sys.path.insert(0, str(HTTP_CASE_DIR))
    try:
        import http_server_core as hsc
    finally:
        sys.path.pop(0)

    mod.submit_sample(tc.GV_ANOMALY_1[0])
    telem = mod.get_status_telemetry()
    assert telem == {
        "acoustic_class": 1,
        "acoustic_label": "ANOMALY_1",
        "logits": [-31, 99, -15, -68],
        "alert_active": True,
    }
    resp = hsc.build_http_response(200, telem)
    _head, body = resp.split(b"\r\n\r\n", 1)
    assert json.loads(body.decode("utf-8")) == telem
    assert sim.sleep_calls == 0


def run() -> None:
    check_syntax_and_no_float_ast()
    check_rounding_clamping_golden_and_extremes()
    check_adapter_gpio_and_status_integration()


if __name__ == "__main__":
    run()
