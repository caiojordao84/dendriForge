# MPY-017: Grain silo level control with hysteresis.
# Board: Pico (pull-up inputs GP2–GP6, outputs GP10–GP13).
# Use break-before-make switching for the feed conveyor and purge gate.

from micropython import const
from machine import Pin

from silo_core import SiloController

# Active-low digital inputs with pull-ups.
PIN_L_LOW = const(2)
PIN_L_HIGH = const(3)
PIN_L_CRIT = const(4)
PIN_MUTE_PB = const(5)
PIN_RESET_PB = const(6)

# Digital outputs.
PIN_FEED_CONVEYOR = const(10)
PIN_PURGE_GATE = const(11)
PIN_ALARM_HORN = const(12)
PIN_ALARM_LIGHT = const(13)

_hw = {
    "l_low": None,
    "l_high": None,
    "l_crit": None,
    "mute_pb": None,
    "reset_pb": None,
    "feed": None,
    "purge": None,
    "horn": None,
    "light": None,
    "ctrl": None,
}


def get_controller():
    return _hw["ctrl"]


def _apply_outputs(feed: bool, purge: bool, horn: bool, light: bool) -> None:
    # Switch off the outgoing actuator before switching on the other.
    if not feed:
        _hw["feed"].value(0)
    if not purge:
        _hw["purge"].value(0)

    if feed:
        _hw["feed"].value(1)
    if purge:
        _hw["purge"].value(1)

    _hw["horn"].value(1 if horn else 0)
    _hw["light"].value(1 if light else 0)


def setup() -> None:
    """Configure pull-ups and initialize the controller with all outputs off."""
    _hw["l_low"] = Pin(PIN_L_LOW, Pin.IN, Pin.PULL_UP)
    _hw["l_high"] = Pin(PIN_L_HIGH, Pin.IN, Pin.PULL_UP)
    _hw["l_crit"] = Pin(PIN_L_CRIT, Pin.IN, Pin.PULL_UP)
    _hw["mute_pb"] = Pin(PIN_MUTE_PB, Pin.IN, Pin.PULL_UP)
    _hw["reset_pb"] = Pin(PIN_RESET_PB, Pin.IN, Pin.PULL_UP)

    _hw["feed"] = Pin(PIN_FEED_CONVEYOR, Pin.OUT, value=0)
    _hw["purge"] = Pin(PIN_PURGE_GATE, Pin.OUT, value=0)
    _hw["horn"] = Pin(PIN_ALARM_HORN, Pin.OUT, value=0)
    _hw["light"] = Pin(PIN_ALARM_LIGHT, Pin.OUT, value=0)

    _hw["ctrl"] = SiloController()


def loop(enable_purge: bool = True) -> tuple[str, bool, bool, bool, bool]:
    """Read the sensors once and update the silo outputs."""
    ctrl = _hw["ctrl"]
    if ctrl is None:
        return ("IDLE", False, False, False, False)

    l_low = _hw["l_low"].value() == 0
    l_high = _hw["l_high"].value() == 0
    l_crit = _hw["l_crit"].value() == 0
    mute_pb = _hw["mute_pb"].value() == 0
    reset_pb = _hw["reset_pb"].value() == 0

    state, feed, purge, horn, light = ctrl.step_silo(
        l_low,
        l_high,
        l_crit,
        mute_pb=mute_pb,
        reset_pb=reset_pb,
        enable_purge=enable_purge,
    )
    _apply_outputs(feed, purge, horn, light)
    return (state, feed, purge, horn, light)
