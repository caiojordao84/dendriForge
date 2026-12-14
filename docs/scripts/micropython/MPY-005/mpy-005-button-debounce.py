# MPY-005: Manual inspection counter with button debounce and a uint16 count.
# Normally open buttons with pull-ups (LOW when pressed): ADD GP14, UNDO GP15.
# Update state through object references.

from micropython import const
from machine import Pin
import time

from debounce_core import (
    ButtonState,
    CounterState,
    DEBOUNCE_MS,
    debounce_update,
    update_counter,
)

PIN_ADD = const(14)
PIN_UNDO = const(15)


class InspectionStation:
    """Hold the station's pin and state references."""

    def __init__(self):
        self.btn_add_pin = None
        self.btn_undo_pin = None
        self.btn_add_state = ButtonState(DEBOUNCE_MS)
        self.btn_undo_state = ButtonState(DEBOUNCE_MS)
        self.counter = CounterState()
        self.ready = False


_station = InspectionStation()


def get_state() -> tuple:
    """Return (count, total_clicks, undo_clicks)."""
    return (
        _station.counter.count,
        _station.counter.total_clicks,
        _station.counter.undo_clicks,
    )


def setup() -> None:
    """Configure pull-ups and initialize the counter and filters."""
    now_ms = time.ticks_ms()
    _station.btn_add_pin = Pin(PIN_ADD, Pin.IN, Pin.PULL_UP)
    _station.btn_undo_pin = Pin(PIN_UNDO, Pin.IN, Pin.PULL_UP)
    _station.btn_add_state.reset(now_ms)
    _station.btn_undo_state.reset(now_ms)
    _station.counter.reset()
    _station.ready = True


def loop():
    """Read the active-low buttons and count debounced presses."""
    if not _station.ready:
        return None

    now_ms = time.ticks_ms()
    raw_add = _station.btn_add_pin.value() == 0
    raw_undo = _station.btn_undo_pin.value() == 0

    add_click = debounce_update(_station.btn_add_state, raw_add, now_ms, time.ticks_diff)
    undo_click = debounce_update(_station.btn_undo_state, raw_undo, now_ms, time.ticks_diff)
    update_counter(_station.counter, add_click, undo_click)
    return (add_click, undo_click, _station.counter.count)
