# MPY-014: Desk companion with periodic check-ins and a deep-sleep state.
# Board: Raspberry Pi Pico (pull-up button GP14, buzzer GP15).
# Check in hourly and issue up to three warnings, 30 seconds apart.

from micropython import const
import machine
from machine import Pin
import time

from companion_core import (
    CHECKIN_INTERVAL_MS as _CORE_CHECKIN_MS,
    DeskCompanion,
    STATE_DEEP_SLEEP,
    UNLOCK_PASSWORD,
    WARN_TIMEOUT_MS as _CORE_WARN_MS,
)

PIN_BTN = const(14)
PIN_BUZZER = const(15)

# Default bench timings and optional hardware deep sleep.
CHECKIN_INTERVAL_MS = const(3_600_000)
WARN_TIMEOUT_MS = const(30_000)
ENABLE_HW_DEEPSLEEP = False

assert _CORE_CHECKIN_MS == CHECKIN_INTERVAL_MS
assert _CORE_WARN_MS == WARN_TIMEOUT_MS

_btn = None
_buzzer = None
_ctrl = None
_hw_deepsleep = False
_prev_state = 0


def get_controller():
    return _ctrl


def unlock(password: str) -> bool:
    """Unlock the companion when the password matches."""
    if _ctrl is None:
        return False
    ok = _ctrl.unlock(password, time.ticks_ms())
    if _buzzer is not None:
        _buzzer.value(1 if _ctrl.buzzer_on else 0)
    return ok


def setup(
    checkin_interval_ms: int = CHECKIN_INTERVAL_MS,
    warn_timeout_ms: int = WARN_TIMEOUT_MS,
    enable_hw_deepsleep: bool = ENABLE_HW_DEEPSLEEP,
    password: str = UNLOCK_PASSWORD,
) -> None:
    """Configure the button, silence the buzzer and start in IDLE."""
    global _btn, _buzzer, _ctrl, _hw_deepsleep, _prev_state

    _btn = Pin(PIN_BTN, Pin.IN, Pin.PULL_UP)
    _buzzer = Pin(PIN_BUZZER, Pin.OUT, value=0)
    _hw_deepsleep = bool(enable_hw_deepsleep)
    _ctrl = DeskCompanion(
        now_ms=time.ticks_ms(),
        checkin_interval_ms=checkin_interval_ms,
        warn_timeout_ms=warn_timeout_ms,
        password=password,
    )
    _prev_state = _ctrl.state


def loop() -> tuple:
    """Advance animation and check-in logic by one scan."""
    global _prev_state
    if _ctrl is None:
        return (0, 0, [], False, 0)

    btn_pressed = _btn.value() == 0
    state, frame_idx, frame, buzzer_on, warn_cnt = _ctrl.step(
        time.ticks_ms(), btn_pressed, time.ticks_diff
    )
    _buzzer.value(1 if buzzer_on else 0)

    if _hw_deepsleep and (state == STATE_DEEP_SLEEP) and (_prev_state != STATE_DEEP_SLEEP):
        _prev_state = state
        machine.deepsleep()
    else:
        _prev_state = state

    return (state, frame_idx, frame, buzzer_on, warn_cnt)
