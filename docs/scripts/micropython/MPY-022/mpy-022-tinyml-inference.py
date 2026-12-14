# MPY-022: Quantized TinyML inference for Desk Companion alerts.
# Raspberry Pi Pico: class bits on GP8/GP9, LED on GP10, and buzzer on GP15.
# Inference uses signed integer arithmetic.

from micropython import const
from machine import Pin

from tinyml_core import (
    CLASS_NORMAL,
    InferenceResult,
    run_inference,
)

PIN_CLASS_BIT0 = const(8)
PIN_CLASS_BIT1 = const(9)
PIN_ALERT_LED = const(10)
PIN_BUZZER = const(15)

_hw = {
    "bit0": None,
    "bit1": None,
    "alert_led": None,
    "buzzer": None,
    "last_result": InferenceResult((0, 0, 0, 0), CLASS_NORMAL),
    "pending_sample": None,
}


def _apply_outputs(res: InferenceResult) -> None:
    cls = res.predicted
    _hw["bit0"].value(1 if (cls & 0x01) != 0 else 0)
    _hw["bit1"].value(1 if (cls & 0x02) != 0 else 0)
    alert = 1 if res.alert_active else 0
    _hw["alert_led"].value(alert)
    _hw["buzzer"].value(alert)


def get_last_result() -> InferenceResult:
    return _hw["last_result"]


def get_status_telemetry() -> dict:
    """Export the class, logits, and alert state for the MPY-021 /status endpoint."""
    return _hw["last_result"].to_status_dict()


def queue_sample(bands: tuple) -> None:
    """Queue eight signed 8-bit bands for the next scan."""
    _hw["pending_sample"] = tuple(bands)


def submit_sample(bands: tuple) -> InferenceResult:
    """Run inference immediately and update the LEDs and alarm buzzer."""
    res = run_inference(tuple(bands))
    _hw["last_result"] = res
    if _hw["bit0"] is not None:
        _apply_outputs(res)
    return res


def setup() -> None:
    """Set the class and alert outputs to their initial levels and clear the last result."""
    _hw["bit0"] = Pin(PIN_CLASS_BIT0, Pin.OUT, value=0)
    _hw["bit1"] = Pin(PIN_CLASS_BIT1, Pin.OUT, value=0)
    _hw["alert_led"] = Pin(PIN_ALERT_LED, Pin.OUT, value=0)
    _hw["buzzer"] = Pin(PIN_BUZZER, Pin.OUT, value=0)
    _hw["last_result"] = InferenceResult((0, 0, 0, 0), CLASS_NORMAL)
    _hw["pending_sample"] = None
    _apply_outputs(_hw["last_result"])


def loop() -> InferenceResult:
    """Process the pending sample and return the current inference result."""
    sample = _hw["pending_sample"]
    if sample is not None:
        _hw["pending_sample"] = None
        return submit_sample(sample)
    return _hw["last_result"]
