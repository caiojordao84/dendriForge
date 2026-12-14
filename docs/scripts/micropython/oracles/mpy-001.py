#!/usr/bin/env python3
"""Host deterministic oracle for MPY-001 (Configurable Industrial Beacon)."""

from pathlib import Path
import runpy
import tokenize
import warnings

from mpy_shim import SimEnvironment, SimPin, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-001"
CORE_SRC = CASE_DIR / "beacon_core.py"
ESP32_SRC = CASE_DIR / "mpy-001-configurable-blink.py"
PICO_SRC = CASE_DIR / "mpy-001-pico-beacon-profile-b.py"


def check_syntax_eol_and_comments() -> None:
    for path, expect_crlf in ((ESP32_SRC, False), (PICO_SRC, True)):
        raw = path.read_bytes()
        with warnings.catch_warnings():
            warnings.simplefilter("error", SyntaxWarning)
            compile(raw, str(path), "exec")

        if expect_crlf:
            assert b"\r\n" in raw, path.name
            stripped = raw.replace(b"\r\n", b"")
            assert b"\n" not in stripped and b"\r" not in stripped, path.name
        else:
            assert b"\r" not in raw and b"\n" in raw, path.name

        # No stray ASCII control bytes outside TAB/LF/CR.
        for byte in raw:
            assert byte >= 0x20 or byte in (0x09, 0x0A, 0x0D), (path.name, hex(byte))

        with tokenize.open(path) as fh:
            comments = [tok.string for tok in tokenize.generate_tokens(fh.readline)
                        if tok.type == tokenize.COMMENT]
        assert len(comments) >= 4, (path.name, comments)


def check_profile_a() -> None:
    sim = SimEnvironment(start_ms=0)
    mod = sim.load_module(ESP32_SRC, "mpy_001_a")
    mod.setup(mod.PROFILE_A)

    assert sim.get_pin_mode(mod.PIN_OUT) == SimPin.OUT
    assert sim.pin_events == [(0, 2, 0)]

    for t in range(1, 2001):
        sim.advance_ms(1)
        toggled = mod.loop()
        expected_toggle = t in (500, 1000, 1500, 2000)
        assert toggled == expected_toggle, (t, toggled)

    assert sim.pin_events == [
        (0, 2, 0),
        (500, 2, 1),
        (1000, 2, 0),
        (1500, 2, 1),
        (2000, 2, 0),
    ]
    assert sim.sleep_calls == 0


def check_profile_b_and_pico_crlf() -> None:
    for label, path, setup_arg, expected_pin in (
        ("esp32-B", ESP32_SRC, 2, 2),
        ("pico-B", PICO_SRC, None, 15),
    ):
        sim = SimEnvironment(start_ms=0)
        mod = sim.load_module(path, f"mpy_001_{label}")
        if setup_arg is not None:
            mod.setup(setup_arg)
        else:
            mod.setup()

        assert sim.get_pin_mode(mod.PIN_OUT) == SimPin.OUT
        assert sim.pin_events == [(0, expected_pin, 1)], (label, sim.pin_events)

        for t in range(1, 801):
            sim.advance_ms(1)
            toggled = mod.loop()
            expected_toggle = t in (200, 400, 600, 800)
            assert toggled == expected_toggle, (label, t, toggled)

        assert sim.pin_events == [
            (0, expected_pin, 1),
            (200, expected_pin, 0),
            (400, expected_pin, 1),
            (600, expected_pin, 0),
            (800, expected_pin, 1),
        ], (label, sim.pin_events)
        assert sim.sleep_calls == 0


def check_30bit_wraparound_and_invalid_profile() -> None:
    start = TICKS_MAX - 100
    for profile, half_period, exp_start, exp_first in (
        (1, 500, 0, 1),
        (2, 200, 1, 0),
    ):
        sim = SimEnvironment(start_ms=start)
        mod = sim.load_module(ESP32_SRC, f"mpy_001_wrap_{profile}")
        mod.setup(profile)
        assert sim.pin_events == [(start, 2, exp_start)]

        for dt in range(1, half_period):
            sim.advance_ms(1)
            assert not mod.loop()
        sim.advance_ms(1)
        assert mod.loop()
        assert sim.pin_events == [
            (start, 2, exp_start),
            (start + half_period, 2, exp_first),
        ]
        assert sim.sleep_calls == 0

    sim = SimEnvironment(start_ms=0)
    mod = sim.load_module(ESP32_SRC, "mpy_001_invalid")
    try:
        mod.setup(99)
    except ValueError:
        pass
    else:
        raise AssertionError("setup(99) must raise ValueError")
    assert not sim.pin_events


def check_agnostic_and_late_scans() -> None:
    Beacon = runpy.run_path(str(CORE_SRC))["Beacon"]
    for profile, half_period, idle in ((1, 500, 0), (2, 200, 1)):
        beacon = Beacon(profile, 0)
        assert beacon.level() == idle
        assert not beacon.advance(half_period - 1, int.__sub__, int.__add__)
        assert beacon.advance(half_period + 10, int.__sub__, int.__add__)
        assert beacon.level() == 1 - idle
        assert beacon.advance(2 * half_period, int.__sub__, int.__add__)
        assert beacon.level() == idle  # A late scan did not delay the next edge.
        assert not beacon.advance(4 * half_period + 50, int.__sub__, int.__add__)
        assert beacon.level() == idle  # Two missed edges cancel out.
        assert beacon.advance(5 * half_period, int.__sub__, int.__add__)
        assert beacon.level() == 1 - idle

    sim = SimEnvironment(start_ms=TICKS_MAX - 100)
    mod = sim.load_module(PICO_SRC, "mpy_001_pico_wrap")
    mod.setup()
    sim.advance_ms(610)
    assert mod.loop()
    sim.advance_ms(190)
    assert mod.loop()
    assert [level for _, _, level in sim.pin_events] == [1, 0, 1]


def main() -> None:
    check_syntax_eol_and_comments()
    check_profile_a()
    check_profile_b_and_pico_crlf()
    check_30bit_wraparound_and_invalid_profile()
    check_agnostic_and_late_scans()


if __name__ == "__main__":
    main()
