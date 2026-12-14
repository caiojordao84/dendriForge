#!/usr/bin/env python3
"""Verify ST-004 star-delta source and executable diagrams against trace.csv."""

import argparse
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
from st_common import (
    ROOT,
    add_common_args,
    compile_native,
    compose_or_verify,
    execute_grafcet,
    execute_network,
    read_cfc,
    read_fbd,
    read_grafcet,
    roundtrip,
    run,
    trace_scenarios,
    translate,
    validate_diagrams,
)

CASE = ROOT / "docs/scripts/st/ST-004"
INPUT_COLUMNS = {
    "Now": "now_us",
    "StartCmd": "start_cmd",
    "EmergencyOk": "emergency_ok",
    "HornTime": "horn_us",
    "StarTime": "star_us",
    "DeadTime": "dead_us",
    "FanTime": "fan_us",
}
BOOL_OUTPUTS = ("MainContactor", "StarContactor", "DeltaContactor", "WarningHorn", "CoolingFan")
TIME_OUTPUTS = ("HornElapsed", "StarElapsed", "DeltaElapsed", "FanElapsed")
OUTPUTS = (*BOOL_OUTPUTS, *TIME_OUTPUTS)
TRACE_BOOL_KEYS = ("main", "star", "delta", "horn", "fan")
TRACE_TIME_KEYS = ("horn_et_us", "star_et_us", "delta_et_us", "fan_et_us")

# RuSTy's libiec61131std timers sample wall-clock time; bind a virtual clock for deterministic native scan tests.
VIRTUAL_TIMERS = """\
VAR_GLOBAL
    __VirtualNow : TIME := T#0ms;
END_VAR

FUNCTION_BLOCK TON
    VAR_INPUT
        IN : BOOL;
        PT : TIME;
    END_VAR
    VAR_OUTPUT
        Q : BOOL;
        ET : TIME;
    END_VAR
    VAR
        _prev_in : BOOL := FALSE;
        _start : TIME := T#0ms;
    END_VAR
    IF NOT IN THEN
        Q := FALSE;
        ET := T#0ms;
        _start := __VirtualNow;
    ELSE
        IF NOT _prev_in THEN
            _start := __VirtualNow;
        END_IF;
        IF PT <= T#0ms THEN
            ET := T#0ms;
            Q := TRUE;
        ELSE
            ET := __VirtualNow - _start;
            IF ET < T#0ms THEN
                ET := T#0ms;
            ELSIF ET > PT THEN
                ET := PT;
            END_IF;
            Q := ET >= PT;
        END_IF;
    END_IF;
    _prev_in := IN;
END_FUNCTION_BLOCK

FUNCTION_BLOCK TOF
    VAR_INPUT
        IN : BOOL;
        PT : TIME;
    END_VAR
    VAR_OUTPUT
        Q : BOOL;
        ET : TIME;
    END_VAR
    VAR
        _prev_in : BOOL := FALSE;
        _seen_true : BOOL := FALSE;
        _start : TIME := T#0ms;
    END_VAR
    IF IN THEN
        _seen_true := TRUE;
        Q := TRUE;
        ET := T#0ms;
        _start := __VirtualNow;
    ELSIF (NOT _seen_true) OR (PT <= T#0ms) THEN
        Q := FALSE;
        ET := T#0ms;
        _start := __VirtualNow;
    ELSE
        IF _prev_in THEN
            _start := __VirtualNow;
        END_IF;
        ET := __VirtualNow - _start;
        IF ET < T#0ms THEN
            ET := T#0ms;
        ELSIF ET > PT THEN
            ET := PT;
        END_IF;
        Q := ET < PT;
    END_IF;
    _prev_in := IN;
END_FUNCTION_BLOCK

FUNCTION_BLOCK TP
    VAR_INPUT
        IN : BOOL;
        PT : TIME;
    END_VAR
    VAR_OUTPUT
        Q : BOOL;
        ET : TIME;
    END_VAR
    VAR
        _prev_in : BOOL := FALSE;
        _running : BOOL := FALSE;
        _start : TIME := T#0ms;
    END_VAR
    IF _running THEN
        ET := __VirtualNow - _start;
        IF ET < T#0ms THEN
            ET := T#0ms;
        ELSIF ET > PT THEN
            ET := PT;
        END_IF;
        IF ET >= PT THEN
            _running := FALSE;
            Q := FALSE;
            IF NOT IN THEN
                ET := T#0ms;
            END_IF;
        ELSE
            Q := TRUE;
        END_IF;
    ELSIF IN AND (NOT _prev_in) AND (PT > T#0ms) THEN
        _running := TRUE;
        _start := __VirtualNow;
        ET := T#0ms;
        Q := TRUE;
    ELSIF NOT IN THEN
        Q := FALSE;
        ET := T#0ms;
    ELSE
        Q := FALSE;
    END_IF;
    _prev_in := IN;
END_FUNCTION_BLOCK
"""

DRIVER = r"""
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>

extern uint8_t StartCmd, EmergencyOk;
extern uint8_t MainContactor, StarContactor, DeltaContactor, WarningHorn, CoolingFan;
extern int64_t __VirtualNow, HornTime, StarTime, DeadTime, FanTime;
extern int64_t HornElapsed, StarElapsed, DeltaElapsed, FanElapsed;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    unsigned start_cmd, emergency_ok;
    int64_t now_us, horn_us, star_us, dead_us, fan_us;
    int fields;

    while ((fields = scanf("%" SCNd64 " %u %u %" SCNd64 " %" SCNd64 " %" SCNd64 " %" SCNd64,
                           &now_us, &start_cmd, &emergency_ok,
                           &horn_us, &star_us, &dead_us, &fan_us)) == 7) {
        __VirtualNow = now_us * 1000;
        StartCmd = start_cmd != 0;
        EmergencyOk = emergency_ok != 0;
        HornTime = horn_us * 1000;
        StarTime = star_us * 1000;
        DeadTime = dead_us * 1000;
        FanTime = fan_us * 1000;
        OB_MAIN(OB_MAIN_instance);
        printf("%u,%u,%u,%u,%u,%" PRId64 ",%" PRId64 ",%" PRId64 ",%" PRId64 "\n",
               (unsigned)MainContactor, (unsigned)StarContactor, (unsigned)DeltaContactor,
               (unsigned)WarningHorn, (unsigned)CoolingFan,
               HornElapsed / 1000, StarElapsed / 1000, DeltaElapsed / 1000, FanElapsed / 1000);
    }

    return fields == EOF ? 0 : 1;
}
"""


def literal(text):
    if text in ("TRUE", "FALSE"):
        return text == "TRUE"
    match = re.fullmatch(r"T#(-?[0-9]+)(us|ms|s)", text)
    if not match:
        raise ValueError(f"Unknown literal: {text}")
    magnitude, unit = match.groups()
    return int(magnitude) * {"us": 1, "ms": 1000, "s": 1000000}[unit]


def input_values(row):
    return {
        name: (row[column] == "1" if name in ("StartCmd", "EmergencyOk") else int(row[column]))
        for name, column in INPUT_COLUMNS.items()
    }


def expect(label, row, outputs):
    wanted = tuple(row[key] == "1" for key in TRACE_BOOL_KEYS) + tuple(
        int(row[key]) for key in TRACE_TIME_KEYS
    )
    if outputs != wanted:
        raise ValueError(
            f"{label}: {row['scenario']}/{row['now_us']} us: expected {wanted}, got {outputs}"
        )


def check_trace_invariants(scenarios):
    for _, rows in scenarios:
        for row in rows:
            if row["star"] == "1" and row["delta"] == "1":
                raise ValueError(f"Contactor mutual exclusion violated in trace: {row}")


def check_native(plc, cc, source, directory, scenarios, label):
    timers = directory / "timers_virtual.st"
    timers.write_text(VIRTUAL_TIMERS, encoding="utf-8")
    executable = compile_native(plc, cc, [source, timers], DRIVER, directory, f"star_delta_{label}")
    for _, rows in scenarios:
        samples = "\n".join(" ".join(row[key] for key in INPUT_COLUMNS.values()) for row in rows)
        lines = run([executable], samples + "\n").splitlines()
        for row, output in zip(rows, lines, strict=True):
            parts = output.split(",")
            values = tuple(v == "1" for v in parts[:5]) + tuple(int(v) for v in parts[5:])
            expect(label, row, values)


def main():
    args = add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    st = compose_or_verify(CASE, ("star-delta",), CASE / "st/star-delta.st", args.compose)
    if args.compose:
        return
    stdlib = args.stdlib.resolve()
    timers_hdr = stdlib / "include/timers.st"
    if not timers_hdr.is_file():
        raise ValueError(f"Missing RuSTy stdlib timers header: {timers_hdr}")

    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)
    check_trace_invariants(scenarios)

    fbd = CASE / "fbd/star-delta.xml"
    cfc = CASE / "cfc/star-delta.drawio"
    grafcet = CASE / "grafcet/star-delta.drawio"
    validate_diagrams(args, fbd, cfc, grafcet)

    dendri = args.dendri.resolve()
    for view, path in (("st", st), ("ladder", CASE / "ld/star-delta.ladder"),
                       ("sfc", CASE / "sfc/star-delta.sfc")):
        print(roundtrip(dendri, view, path), flush=True)

    run([args.plc, "--check", "-i", timers_hdr, st])
    print("ST: RuSTy stdlib timers.st typecheck OK")

    with TemporaryDirectory(prefix="st-004-") as temporary:
        directory = Path(temporary)
        check_native(args.plc, args.cc, st, directory, scenarios, "st")
        print(f"st: RuSTy virtual-clock output matches {count} scans")
        projected = directory / "ladder.st"
        projected.write_text(translate(dendri, "ladder", "st", CASE / "ld/star-delta.ladder"),
                             encoding="utf-8")
        check_native(args.plc, args.cc, projected, directory, scenarios, "ladder")
        print(f"ladder: RuSTy virtual-clock output matches {count} scans")

    for label, model in (("FBD", read_fbd(fbd, literal)),
                         ("CFC", read_cfc(cfc, literal))):
        execute_network(label, model, scenarios, input_values, expect, OUTPUTS, literal)
        print(f"{label}: editable model matches {count} scans")

    initial = {
        "MainContactor": False,
        "StarContactor": False,
        "DeltaContactor": False,
        "WarningHorn": False,
        "CoolingFan": False,
        "HornElapsed": 0,
        "StarElapsed": 0,
        "DeltaElapsed": 0,
        "FanElapsed": 0,
        "StarStart": 0,
        "DeadStart": 0,
        "HornStart": 0,
        "FanStart": 0,
    }
    execute_grafcet(read_grafcet(grafcet), scenarios, input_values, expect, OUTPUTS,
                    initial_state=initial)
    print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
