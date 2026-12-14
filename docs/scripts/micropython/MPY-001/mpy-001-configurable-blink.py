# MPY-001: Configurable industrial beacon (LF).
# Profile A: active-high output, 500 ms off and 500 ms on.
# Profile B: active-low output, 200 ms off and 200 ms on.
# GPIO2 is the default output for the ESP32 fixture.

from micropython import const
from machine import Pin
import time

from beacon_core import Beacon, PROFILE_A, PROFILE_B

PIN_OUT = const(2)
ACTIVE_PROFILE = const(1)

_beacon = None
_beacon_pin = None


def setup(profile: int = ACTIVE_PROFILE) -> None:
    """Configure the output with the inactive level for the selected profile."""
    global _beacon, _beacon_pin

    _beacon = Beacon(profile, time.ticks_ms())
    _beacon_pin = Pin(PIN_OUT, Pin.OUT, value=_beacon.level())


def loop() -> bool:
    """Sample the clock without sleeping and write only when the level changes."""
    if not _beacon:
        return False

    if _beacon.advance(time.ticks_ms(), time.ticks_diff, time.ticks_add):
        _beacon_pin.value(_beacon.level())
        return True
    return False
