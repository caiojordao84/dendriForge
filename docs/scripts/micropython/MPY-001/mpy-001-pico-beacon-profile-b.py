# MPY-001: Industrial beacon for Raspberry Pi Pico (CRLF).
# Profile B is fixed: active-low output, 200 ms off and 200 ms on.
# GP15 starts high to keep the relay inactive.
# Timing and polarity are provided by the shared MCU-agnostic controller.

from micropython import const
from machine import Pin
import time

from beacon_core import Beacon, PROFILE_B

PIN_OUT = const(15)

_beacon = None
_relay_pin = None


def setup() -> None:
    """Configure GP15 with the inactive level for profile B."""
    global _beacon, _relay_pin

    _beacon = Beacon(PROFILE_B, time.ticks_ms())
    _relay_pin = Pin(PIN_OUT, Pin.OUT, value=_beacon.level())


def loop() -> bool:
    """Sample the clock without sleeping and write only when the level changes."""
    if not _beacon:
        return False

    if _beacon.advance(time.ticks_ms(), time.ticks_diff, time.ticks_add):
        _relay_pin.value(_beacon.level())
        return True
    return False
