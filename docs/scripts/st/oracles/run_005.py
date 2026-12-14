#!/usr/bin/env python3
"""Verify ST-005 latch, edge-trigger, CTU, and retained counter views against trace.csv."""

import argparse
import ctypes
from pathlib import Path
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
    read_fbd_helpers,
    read_grafcet,
    roundtrip,
    run,
    trace_scenarios,
    translate,
    validate_diagrams,
)

CASE = ROOT / "docs/scripts/st/ST-005"
BOOL_INPUTS = {
    "StartBtn": "start_btn",
    "StopBtn": "stop_btn",
    "AlarmTrip": "alarm_trip",
    "AlarmAck": "alarm_ack",
    "PartSensor": "part_sensor",
    "CountReset": "count_reset",
}
INT_INPUTS = {"BatchLimit": "batch_limit"}
OUTPUTS = (
    "AlarmActive",
    "MotorRun",
    "CountPulse",
    "ReleasePulse",
    "BatchReached",
    "BatchCount",
    "RetainedTotal",
    "ReleaseCount",
)
TRACE_BOOL_KEYS = ("alarm_active", "motor_run", "count_pulse", "release_pulse", "batch_reached")
TRACE_INT_KEYS = ("batch_count", "retained_total", "release_count")
FC_SIGNATURES = {"IncIf": (("Current", ctypes.c_int32), ("Enable", ctypes.c_bool))}
FC_RETURNS = {"IncIf": ctypes.c_int32}

# Standard IEC 61131-3 FB definitions matching DendriForge pin names (S1/R, S/R1, CLK, CU/R/PV:DINT).
IEC_FBS = """\
FUNCTION_BLOCK R_TRIG
    VAR_INPUT
        CLK : BOOL;
    END_VAR
    VAR_OUTPUT
        Q : BOOL;
    END_VAR
    VAR
        M : BOOL := FALSE;
    END_VAR
    Q := CLK AND (NOT M);
    M := CLK;
END_FUNCTION_BLOCK

FUNCTION_BLOCK F_TRIG
    VAR_INPUT
        CLK : BOOL;
    END_VAR
    VAR_OUTPUT
        Q : BOOL;
    END_VAR
    VAR
        M : BOOL := FALSE;
    END_VAR
    Q := (NOT CLK) AND M;
    M := CLK;
END_FUNCTION_BLOCK

FUNCTION_BLOCK SR
    VAR_INPUT
        S1 : BOOL;
        R : BOOL;
    END_VAR
    VAR_OUTPUT
        Q1 : BOOL;
    END_VAR
    Q1 := S1 OR (Q1 AND (NOT R));
END_FUNCTION_BLOCK

FUNCTION_BLOCK RS
    VAR_INPUT
        S : BOOL;
        R1 : BOOL;
    END_VAR
    VAR_OUTPUT
        Q1 : BOOL;
    END_VAR
    Q1 := (NOT R1) AND (S OR Q1);
END_FUNCTION_BLOCK

FUNCTION_BLOCK CTU
    VAR_INPUT
        CU : BOOL;
        R : BOOL;
        PV : DINT;
    END_VAR
    VAR_OUTPUT
        Q : BOOL;
        CV : DINT;
    END_VAR
    VAR
        M : BOOL := FALSE;
    END_VAR
    IF R THEN
        CV := 0;
    ELSIF CU AND (NOT M) THEN
        CV := CV + 1;
    END_IF;
    M := CU;
    Q := CV >= PV;
END_FUNCTION_BLOCK
"""

DRIVER = r"""
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>

extern uint8_t StartBtn, StopBtn, AlarmTrip, AlarmAck, PartSensor, CountReset;
extern int32_t BatchLimit, BatchCount, RetainedTotal, ReleaseCount;
extern uint8_t AlarmActive, MotorRun, CountPulse, ReleasePulse, BatchReached;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    unsigned start_btn, stop_btn, alarm_trip, alarm_ack, part_sensor, count_reset;
    int32_t batch_limit;
    int fields;

    while ((fields = scanf("%u %u %u %u %u %u %" SCNd32,
                           &start_btn, &stop_btn, &alarm_trip, &alarm_ack,
                           &part_sensor, &count_reset, &batch_limit)) == 7) {
        StartBtn = start_btn != 0;
        StopBtn = stop_btn != 0;
        AlarmTrip = alarm_trip != 0;
        AlarmAck = alarm_ack != 0;
        PartSensor = part_sensor != 0;
        CountReset = count_reset != 0;
        BatchLimit = batch_limit;
        OB_MAIN(OB_MAIN_instance);
        printf("%u,%u,%u,%u,%u,%" PRId32 ",%" PRId32 ",%" PRId32 "\n",
               (unsigned)AlarmActive, (unsigned)MotorRun,
               (unsigned)CountPulse, (unsigned)ReleasePulse, (unsigned)BatchReached,
               BatchCount, RetainedTotal, ReleaseCount);
    }

    return fields == EOF ? 0 : 1;
}
"""


def decode(text):
    if text in ("TRUE", "FALSE"):
        return text == "TRUE"
    return int(text)


def read_inputs(row):
    values = {name: row[col] == "1" for name, col in BOOL_INPUTS.items()}
    values.update({name: int(row[col]) for name, col in INT_INPUTS.items()})
    return values


def expect(label, row, outputs):
    wanted = tuple(row[k] == "1" for k in TRACE_BOOL_KEYS) + tuple(
        int(row[k]) for k in TRACE_INT_KEYS
    )
    if outputs != wanted:
        raise ValueError(
            f"{label}: {row['scenario']}/{row['scan']}: expected {wanted}, got {outputs}"
        )


def load_functions(plc, directory, source):
    sourcefile = directory / "helpers.st"
    sourcefile.write_text(source, encoding="utf-8")
    shared = directory / "helpers.so"
    run([plc, "--shared", "-o", shared, sourcefile])
    image = ctypes.CDLL(str(shared))
    functions = {}
    for name, signature in FC_SIGNATURES.items():
        native = getattr(image, name)
        native.argtypes = tuple(typ for _, typ in signature)
        native.restype = FC_RETURNS[name]
        functions[name] = native
    return functions


def check_native(plc, cc, source, directory, scenarios, label):
    fbs = directory / "iec_fbs.st"
    fbs.write_text(IEC_FBS, encoding="utf-8")
    executable = compile_native(plc, cc, [source, fbs], DRIVER, directory, f"latch_{label}")
    columns = ("start_btn", "stop_btn", "alarm_trip", "alarm_ack", "part_sensor", "count_reset", "batch_limit")
    for _, rows in scenarios:
        samples = "\n".join(" ".join(row[key] for key in columns) for row in rows)
        lines = run([executable], samples + "\n").splitlines()
        for row, output in zip(rows, lines, strict=True):
            parts = output.split(",")
            values = tuple(v == "1" for v in parts[:5]) + tuple(int(v) for v in parts[5:])
            expect(label, row, values)


def main():
    args = add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    st = compose_or_verify(CASE, ("latch-counter",), CASE / "st/latch-counter.st", args.compose)
    if args.compose:
        return
    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)

    fbd = CASE / "fbd/latch-counter.xml"
    cfc = CASE / "cfc/latch-counter.drawio"
    grafcet = CASE / "grafcet/latch-counter.drawio"
    validate_diagrams(args, fbd, cfc, grafcet)

    dendri = args.dendri.resolve()
    for view, path in (("st", st), ("ladder", CASE / "ld/latch-counter.ladder"),
                       ("sfc", CASE / "sfc/latch-counter.sfc")):
        print(roundtrip(dendri, view, path), flush=True)

    signatures = {name: tuple(port for port, _ in sig) for name, sig in FC_SIGNATURES.items()}
    with TemporaryDirectory(prefix="st-005-") as temporary:
        directory = Path(temporary)
        check_native(args.plc, args.cc, st, directory, scenarios, "st")
        print(f"st: RuSTy native output matches {count} scans")
        projected = directory / "ladder.st"
        projected.write_text(translate(dendri, "ladder", "st", CASE / "ld/latch-counter.ladder"),
                             encoding="utf-8")
        check_native(args.plc, args.cc, projected, directory, scenarios, "ladder")
        print(f"ladder: RuSTy native output matches {count} scans")
        work = directory / "fbd"
        work.mkdir()
        helpers = load_functions(args.plc, work, "".join(read_fbd_helpers(fbd)))
        execute_network("FBD", read_fbd(fbd, decode), scenarios, read_inputs, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"FBD: PLCopen connections and embedded FC match {count} scans")
        execute_network("CFC", read_cfc(cfc, decode), scenarios, read_inputs, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"CFC: editable model matches {count} scans")

    initial = {
        "AlarmActive": False,
        "MotorRun": False,
        "CountPulse": False,
        "ReleasePulse": False,
        "BatchReached": False,
        "BatchCount": 0,
        "RetainedTotal": 0,
        "ReleaseCount": 0,
        "PrevPart": False,
    }
    execute_grafcet(read_grafcet(grafcet), scenarios, read_inputs, expect, OUTPUTS,
                    initial_state=initial)
    print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
