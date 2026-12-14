#!/usr/bin/env python3
"""Verify the ST-001 source and executable diagrams against the checked-in trace."""

import argparse
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
from st_common import (ROOT, add_common_args, compose_or_verify, trace_scenarios,
                       validate_diagrams, roundtrip, translate, run, compile_native,
                       read_fbd, read_cfc, read_grafcet, execute_network, execute_grafcet)

CASE = ROOT / "docs/scripts/st/ST-001"
INPUT_COLUMNS = {"Now": "now_us", "AlarmRequest": "alarm_request", "ActiveHigh": "active_high",
                 "OnTime": "on_us", "OffTime": "off_us"}
OUTPUTS = ("LampOn", "LampLevel")

DRIVER = r"""
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>

extern uint8_t AlarmRequest, ActiveHigh, LampOn, LampLevel;
extern int64_t Now, OnTime, OffTime;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    unsigned request, active_high;
    int64_t now_us, on_us, off_us;
    int fields;

    while ((fields = scanf("%" SCNd64 " %u %u %" SCNd64 " %" SCNd64,
                           &now_us, &request, &active_high, &on_us, &off_us)) == 5) {
        Now = now_us * 1000;
        OnTime = on_us * 1000;
        OffTime = off_us * 1000;
        AlarmRequest = request != 0;
        ActiveHigh = active_high != 0;
        OB_MAIN(OB_MAIN_instance);
        printf("%u,%u\n", (unsigned)LampOn, (unsigned)LampLevel);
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
        name: (row[column] == "1" if name in ("AlarmRequest", "ActiveHigh") else int(row[column]))
        for name, column in INPUT_COLUMNS.items()
    }


def expect(label, row, outputs):
    wanted = tuple(row[key] == "1" for key in ("lamp_on", "lamp_level"))
    if outputs != wanted:
        raise ValueError(
            f"{label}: {row['scenario']}/{row['now_us']} us: "
            f"expected {wanted}, got {outputs}"
        )



def check_native(plc, cc, source, directory, scenarios, label):
    executable = compile_native(plc, cc, [source], DRIVER, directory, "andon")
    for _, rows in scenarios:
        samples = "\n".join(" ".join(row[key] for key in INPUT_COLUMNS.values()) for row in rows)
        lines = run([executable], samples + "\n").splitlines()
        for row, output in zip(rows, lines, strict=True):
            expect(label, row, tuple(value == "1" for value in output.split(",")))


def main():
    args = add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    st = compose_or_verify(CASE, ("andon",), CASE / "st/andon.st", args.compose)
    if args.compose:
        return
    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)
    validate_diagrams(args, CASE / "fbd/andon.xml", CASE / "cfc/andon.drawio",
                      CASE / "grafcet/andon.drawio")
    with TemporaryDirectory(prefix="st-001-") as temporary:
        directory = Path(temporary)
        for view, path in (("st", st), ("ladder", CASE / "ld/andon.ladder"),
                           ("sfc", CASE / "sfc/andon.sfc")):
            print(roundtrip(args.dendri.resolve(), view, path), flush=True)
            if view != "st":
                projected = directory / f"{view}.st"
                projected.write_text(translate(args.dendri.resolve(), view, "st", path), encoding="utf-8")
                path = projected
            check_native(args.plc, args.cc, path, directory, scenarios, view)
            print(f"{view}: RuSTy native output matches {count} scans")
    for label, model in (("FBD", read_fbd(CASE / "fbd/andon.xml", literal)),
                         ("CFC", read_cfc(CASE / "cfc/andon.drawio", literal))):
        execute_network(label, model, scenarios, input_values, expect, OUTPUTS, literal)
        print(f"{label}: editable model matches {count} scans")
    execute_grafcet(read_grafcet(CASE / "grafcet/andon.drawio"), scenarios,
                    input_values, expect, OUTPUTS,
                    initial_state={"PhaseStart": 0, "LampOn": False, "LampLevel": False})
    print(f"GRAFCET: editable model matches {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
