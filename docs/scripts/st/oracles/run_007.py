#!/usr/bin/env python3
"""Replay the shared loading dock trace on ST-007 and its five editable views."""

import argparse
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
from st_common import (
    ROOT, add_common_args, compile_native, compose_or_verify, execute_grafcet,
    execute_network, read_cfc, read_fbd, read_grafcet, roundtrip, run,
    trace_scenarios, translate, validate_diagrams,
)

CASE = ROOT / "docs/scripts/st/ST-007"
INPUTS = {"Now": "now_us", "ReqIn": "req_in", "ReqOut": "req_out", "Occupied": "occupied"}
OUTPUTS = {
    "InGreen": "in_green", "OutGreen": "out_green", "InRed": "in_red", "OutRed": "out_red",
    "WaitIn": "wait_in", "WaitOut": "wait_out", "PreferOut": "prefer_out",
    "GuardCalls": "guard_calls", "PhaseStart": "phase_start_us",
}

DRIVER = r"""
#include <inttypes.h>
#include <stdio.h>

extern uint8_t ReqIn, ReqOut, Occupied, InGreen, OutGreen, InRed, OutRed;
extern uint8_t WaitIn, WaitOut, PreferOut;
extern int16_t GuardCalls;
extern int64_t Now, PhaseStart;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    unsigned in, out, busy;
    int64_t now_us;
    int fields;
    while ((fields = scanf("%" SCNd64 " %u %u %u", &now_us, &in, &out, &busy)) == 4) {
        Now = now_us * 1000;
        ReqIn = in;
        ReqOut = out;
        Occupied = busy;
        OB_MAIN(OB_MAIN_instance);
        printf("%d,%d,%d,%d,%d,%d,%d,%d,%" PRId64 "\n",
               InGreen, OutGreen, InRed, OutRed, WaitIn, WaitOut, PreferOut,
               GuardCalls, PhaseStart / 1000);
    }
    return fields == EOF ? 0 : 1;
}
"""


def literal(text):
    if text in ("TRUE", "FALSE"):
        return text == "TRUE"
    match = re.fullmatch(r"T#(\d+)(us|ms|s)", text)
    if match:
        value, unit = match.groups()
        return int(value) * {"us": 1, "ms": 1000, "s": 1000000}[unit]
    return int(text)


def inputs(row):
    return {name: int(row[key]) if name == "Now" else row[key] == "1"
            for name, key in INPUTS.items()}


def expect(label, row, values):
    for (name, key), actual in zip(OUTPUTS.items(), values, strict=True):
        if actual != int(row[key]):
            raise ValueError(f"{label}: {row['scenario']}/{row['now_us']} us: "
                             f"{name} expected {row[key]}, got {actual}")


def verify_trace(scenarios):
    """Check the CSV independently using a set of unserved directions and deadlines."""
    directions = ("in", "out")
    for scenario, rows in scenarios:
        active, preferred = None, "in"
        previous, waiting = set(), set()
        start = last = int(rows[0]["now_us"])
        for row in rows:
            now = int(row["now_us"])
            if now < last or any(row[key] not in ("0", "1") for key in ("req_in", "req_out", "occupied")):
                raise ValueError(f"Invalid dock stimulus in {scenario}: {row}")
            last = now
            buttons = {side for side in directions if row[f"req_{side}"] == "1"}
            waiting.update(buttons - previous)
            previous = buttons
            calls = 0
            if active is not None:
                deadline = start + (1_000_000 if waiting - {active} else 3_000_000)
                if now >= deadline:
                    active, start = None, now
            elif waiting and now >= start + 250_000:
                calls = 1
                if row["occupied"] == "0":
                    active = preferred if preferred in waiting else next(iter(waiting))
                    preferred = "out" if active == "in" else "in"
                    start = now
            waiting.discard(active)
            expect("trace", row, (active == "in", active == "out", active != "in", active != "out",
                                  "in" in waiting, "out" in waiting, preferred == "out", calls, start))


def check_native(args, source, directory, scenarios, label):
    executable = compile_native(args.plc, args.cc, [source], DRIVER, directory, f"dock_{label}")
    for _, rows in scenarios:
        samples = "\n".join(" ".join(row[key] for key in INPUTS.values()) for row in rows)
        lines = run([executable], samples + "\n").splitlines()
        for row, output in zip(rows, lines, strict=True):
            expect(label, row, map(int, output.split(",")))


def grafcet_helpers(state, _sample):
    """Count actual probe calls, including calls that deny admission."""
    def check_clear(busy):
        state["Probes"] += 1
        return not busy

    return {"CheckClear": check_clear}


def main():
    args = add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    st = compose_or_verify(CASE, ("check-clear", "dock"), CASE / "st/dock.st", args.compose)
    if args.compose:
        return
    scenarios = trace_scenarios(CASE / "trace.csv")
    verify_trace(scenarios)
    count = sum(len(rows) for _, rows in scenarios)
    probes = sum(int(row["guard_calls"]) for _, rows in scenarios for row in rows)
    print(f"ST-007: {len(scenarios)} scenarios, {count} scans, {probes} occupancy checks")
    dendri = args.dendri.resolve()
    with TemporaryDirectory(prefix="st-007-") as temporary:
        directory = Path(temporary)
        check_native(args, st, directory, scenarios, "source")
        print(f"ST source: RuSTy native output matches {count} scans")
        for label, path in (("st", st), ("ladder", CASE / "ld/dock.ladder"),
                            ("sfc", CASE / "sfc/dock.sfc")):
            print(roundtrip(dendri, label, path), flush=True)
            projected = directory / f"{label}.st"
            projected.write_text(translate(dendri, label, "st", path), encoding="utf-8")
            check_native(args, projected, directory, scenarios, label)
            print(f"{label} -> ST: RuSTy native output matches {count} scans")

    fbd, cfc, grafcet = CASE / "fbd/dock.xml", CASE / "cfc/dock.drawio", CASE / "grafcet/dock.drawio"
    validate_diagrams(args, fbd, cfc, grafcet)
    for label, model in (("FBD", read_fbd(fbd, literal)), ("CFC", read_cfc(cfc, literal))):
        execute_network(label, model, scenarios, inputs, expect, OUTPUTS, literal)
        print(f"{label}: editable model matches {count} scans")
    initial = {"WaitIn": False, "WaitOut": False, "PrevIn": False, "PrevOut": False,
               "PreferOut": False, "Probes": 0}
    execute_grafcet(read_grafcet(grafcet), scenarios, inputs, expect, OUTPUTS,
                    initial_state=initial, helpers_factory=grafcet_helpers)
    print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
