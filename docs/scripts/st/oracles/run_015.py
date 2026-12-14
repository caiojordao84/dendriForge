#!/usr/bin/env python3
"""Verify ST-015 pneumatic station source and executable diagrams against trace.csv."""

import argparse
import ctypes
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
    read_fbd_helpers,
    read_grafcet,
    roundtrip,
    run,
    trace_scenarios,
    validate_diagrams,
)

CASE = ROOT / "docs/scripts/st/ST-015"
FRAGMENTS = ("decode-recipe", "step-targets-met", "is-last-step", "coil-demand", "pneumatic")
BOOL_INPUTS = {
    "SensorA0": "a0",
    "SensorA1": "a1",
    "SensorB0": "b0",
    "SensorB1": "b1",
    "StartPb": "start_pb",
    "StopPb": "stop_pb",
    "EmergencyOk": "emg_ok",
    "ResetPb": "reset_pb",
}
TIME_INPUTS = {"Now": "now_us", "MoveTimeout": "timeout_us"}
INT_INPUTS = {"RecipeSelect": "recipe_sel"}
OUTPUTS = (
    "Phase",
    "Fault",
    "LastFault",
    "ActiveRecipe",
    "RetainedCycles",
    "ValveAExt",
    "ValveARet",
    "ValveBExt",
    "ValveBRet",
    "RunLight",
    "FaultLight",
    "TimeoutLight",
)
TRACE_INT_KEYS = ("phase", "fault", "last_fault", "active_recipe", "cycles")
TRACE_BOOL_KEYS = (
    "va_ext",
    "va_ret",
    "vb_ext",
    "vb_ret",
    "run_light",
    "fault_light",
    "timeout_light",
)

FC_SIGNATURES = {
    "DecodeRecipe": (("SelectCode", ctypes.c_int32),),
    "StepTargetsMet": (
        ("Recipe", ctypes.c_int32),
        ("CurrentPhase", ctypes.c_int32),
        ("A0", ctypes.c_bool),
        ("A1", ctypes.c_bool),
        ("B0", ctypes.c_bool),
        ("B1", ctypes.c_bool),
    ),
    "IsLastStep": (("Recipe", ctypes.c_int32), ("CurrentPhase", ctypes.c_int32)),
    "CoilDemand": (
        ("Recipe", ctypes.c_int32),
        ("CurrentPhase", ctypes.c_int32),
        ("CoilSlot", ctypes.c_int32),
    ),
    "IsCycleActive": (("CurrentPhase", ctypes.c_int32),),
    "StepTimedOut": (
        ("CycleActive", ctypes.c_bool),
        ("Elapsed", ctypes.c_int64),
        ("Limit", ctypes.c_int64),
        ("StepDone", ctypes.c_bool),
    ),
    "EvalPhase": (
        ("Emergency", ctypes.c_bool),
        ("Conflict", ctypes.c_bool),
        ("CurrentPhase", ctypes.c_int32),
        ("ResetEdge", ctypes.c_bool),
        ("CycleActive", ctypes.c_bool),
        ("Stop", ctypes.c_bool),
        ("StartEdge", ctypes.c_bool),
        ("Home", ctypes.c_bool),
        ("SelectCode", ctypes.c_int32),
        ("TimedOut", ctypes.c_bool),
        ("StepDone", ctypes.c_bool),
        ("Recipe", ctypes.c_int32),
    ),
    "EvalFault": (
        ("Emergency", ctypes.c_bool),
        ("Conflict", ctypes.c_bool),
        ("CurrentPhase", ctypes.c_int32),
        ("CurrentFault", ctypes.c_int32),
        ("ResetEdge", ctypes.c_bool),
        ("CycleActive", ctypes.c_bool),
        ("Stop", ctypes.c_bool),
        ("StartEdge", ctypes.c_bool),
        ("Home", ctypes.c_bool),
        ("SelectCode", ctypes.c_int32),
        ("TimedOut", ctypes.c_bool),
    ),
    "EvalLastFault": (
        ("Emergency", ctypes.c_bool),
        ("Conflict", ctypes.c_bool),
        ("CurrentPhase", ctypes.c_int32),
        ("PreviousLast", ctypes.c_int32),
        ("CycleActive", ctypes.c_bool),
        ("Stop", ctypes.c_bool),
        ("StartEdge", ctypes.c_bool),
        ("Home", ctypes.c_bool),
        ("SelectCode", ctypes.c_int32),
        ("TimedOut", ctypes.c_bool),
    ),
    "EvalRecipe": (
        ("Emergency", ctypes.c_bool),
        ("Conflict", ctypes.c_bool),
        ("CurrentPhase", ctypes.c_int32),
        ("CurrentRecipe", ctypes.c_int32),
        ("StartEdge", ctypes.c_bool),
        ("Stop", ctypes.c_bool),
        ("Home", ctypes.c_bool),
        ("SelectCode", ctypes.c_int32),
    ),
    "EvalCycles": (
        ("Emergency", ctypes.c_bool),
        ("Conflict", ctypes.c_bool),
        ("CurrentPhase", ctypes.c_int32),
        ("Stop", ctypes.c_bool),
        ("TimedOut", ctypes.c_bool),
        ("StepDone", ctypes.c_bool),
        ("Recipe", ctypes.c_int32),
        ("Cycles", ctypes.c_int32),
    ),
    "EvalStepStart": (
        ("Emergency", ctypes.c_bool),
        ("Conflict", ctypes.c_bool),
        ("CurrentPhase", ctypes.c_int32),
        ("StartEdge", ctypes.c_bool),
        ("Stop", ctypes.c_bool),
        ("Home", ctypes.c_bool),
        ("SelectCode", ctypes.c_int32),
        ("TimedOut", ctypes.c_bool),
        ("StepDone", ctypes.c_bool),
        ("Recipe", ctypes.c_int32),
        ("PrevStepStart", ctypes.c_int64),
        ("CurrentNow", ctypes.c_int64),
    ),
}

FC_RETURNS = {
    "DecodeRecipe": ctypes.c_int32,
    "StepTargetsMet": ctypes.c_bool,
    "IsLastStep": ctypes.c_bool,
    "CoilDemand": ctypes.c_bool,
    "IsCycleActive": ctypes.c_bool,
    "StepTimedOut": ctypes.c_bool,
    "EvalPhase": ctypes.c_int32,
    "EvalFault": ctypes.c_int32,
    "EvalLastFault": ctypes.c_int32,
    "EvalRecipe": ctypes.c_int32,
    "EvalCycles": ctypes.c_int32,
    "EvalStepStart": ctypes.c_int64,
}

DRIVER = r"""
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>

extern uint8_t SensorA0, SensorA1, SensorB0, SensorB1;
extern uint8_t StartPb, StopPb, EmergencyOk, ResetPb;
extern int32_t RecipeSelect, Phase, Fault, LastFault, ActiveRecipe, RetainedCycles;
extern int64_t Now, MoveTimeout;
extern uint8_t ValveAExt, ValveARet, ValveBExt, ValveBRet;
extern uint8_t RunLight, FaultLight, TimeoutLight;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    unsigned a0, a1, b0, b1, start_pb, stop_pb, emg_ok, reset_pb;
    int32_t recipe_sel;
    int64_t now_us, timeout_us;
    int fields;

    while ((fields = scanf("%" SCNd64 " %u %u %u %u %u %u %u %u %" SCNd32 " %" SCNd64,
                           &now_us, &a0, &a1, &b0, &b1,
                           &start_pb, &stop_pb, &emg_ok, &reset_pb,
                           &recipe_sel, &timeout_us)) == 11) {
        Now = now_us * 1000;
        MoveTimeout = timeout_us * 1000;
        SensorA0 = a0 != 0;
        SensorA1 = a1 != 0;
        SensorB0 = b0 != 0;
        SensorB1 = b1 != 0;
        StartPb = start_pb != 0;
        StopPb = stop_pb != 0;
        EmergencyOk = emg_ok != 0;
        ResetPb = reset_pb != 0;
        RecipeSelect = recipe_sel;
        OB_MAIN(OB_MAIN_instance);
        printf("%" PRId32 ",%" PRId32 ",%" PRId32 ",%" PRId32 ",%" PRId32 ",%u,%u,%u,%u,%u,%u,%u\n",
               Phase, Fault, LastFault, ActiveRecipe, RetainedCycles,
               (unsigned)ValveAExt, (unsigned)ValveARet,
               (unsigned)ValveBExt, (unsigned)ValveBRet,
               (unsigned)RunLight, (unsigned)FaultLight, (unsigned)TimeoutLight);
    }

    return fields == EOF ? 0 : 1;
}
"""


def decode(text):
    if text in ("TRUE", "FALSE"):
        return text == "TRUE"
    match = re.fullmatch(r"T#(-?[0-9]+)(us|ms|s)", text)
    if match:
        magnitude, unit = match.groups()
        return int(magnitude) * {"us": 1, "ms": 1000, "s": 1000000}[unit]
    return int(text)


def read_inputs(row):
    values = {name: row[col] == "1" for name, col in BOOL_INPUTS.items()}
    values.update({name: int(row[col]) for name, col in (TIME_INPUTS | INT_INPUTS).items()})
    return values


def expect(label, row, outputs):
    wanted = tuple(int(row[k]) for k in TRACE_INT_KEYS) + tuple(
        row[k] == "1" for k in TRACE_BOOL_KEYS
    )
    if outputs != wanted:
        raise ValueError(
            f"{label}: {row['scenario']}/{row['now_us']} us: expected {wanted}, got {outputs}"
        )


def check_trace_invariants(scenarios):
    for _, rows in scenarios:
        for row in rows:
            if row["va_ext"] == "1" and row["va_ret"] == "1":
                raise ValueError(f"Cylinder A interlock violated in trace: {row}")
            if row["vb_ext"] == "1" and row["vb_ret"] == "1":
                raise ValueError(f"Cylinder B interlock violated in trace: {row}")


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


def check_native(plc, cc, directory, source, scenarios):
    executable = compile_native(plc, cc, [source], DRIVER, directory, "pneumatic")
    columns = (
        "now_us",
        "a0",
        "a1",
        "b0",
        "b1",
        "start_pb",
        "stop_pb",
        "emg_ok",
        "reset_pb",
        "recipe_sel",
        "timeout_us",
    )
    for _, rows in scenarios:
        samples = "\n".join(" ".join(row[key] for key in columns) for row in rows)
        lines = run([executable], samples + "\n").splitlines()
        for row, output in zip(rows, lines, strict=True):
            parts = output.split(",")
            values = tuple(int(v) for v in parts[:5]) + tuple(v == "1" for v in parts[5:])
            expect("RuSTy ST", row, values)


def latch_fault(emergency, a0, a1, b0, b1, current_phase, current_fault):
    if not emergency:
        return 1
    if (a0 and a1) or (b0 and b1):
        return 2
    if current_phase == 5:
        return current_fault
    if current_phase == 0:
        return 4
    return 3


def next_cycles(emergency, a0, a1, b0, b1, stop, targets_met, cycles):
    if emergency and not ((a0 and a1) or (b0 and b1)) and stop and targets_met:
        return cycles + 1
    return cycles


def main():
    args = add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    st = compose_or_verify(CASE, FRAGMENTS, CASE / "st/pneumatic.st", args.compose)
    if args.compose:
        return
    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)
    check_trace_invariants(scenarios)

    fbd = CASE / "fbd/pneumatic.xml"
    cfc = CASE / "cfc/pneumatic.drawio"
    grafcet = CASE / "grafcet/pneumatic.drawio"
    validate_diagrams(args, fbd, cfc, grafcet)

    dendri = args.dendri.resolve()
    for view, path in (("st", st), ("ladder", CASE / "ld/pneumatic.ladder"),
                       ("sfc", CASE / "sfc/pneumatic.sfc")):
        print(roundtrip(dendri, view, path), flush=True)
    probe = CASE / "st/probe_enum.st"
    print(f"probe_enum: {roundtrip(dendri, 'st', probe)}", flush=True)
    run([args.plc, "--check", probe])
    print("probe_enum: RuSTy check OK")

    signatures = {name: tuple(port for port, _ in sig) for name, sig in FC_SIGNATURES.items()}
    with TemporaryDirectory(prefix="st-015-") as temporary:
        directory = Path(temporary)
        check_native(args.plc, args.cc, directory, st, scenarios)
        print(f"ST: RuSTy native output matches {count} scans")
        work = directory / "fbd"
        work.mkdir()
        helpers = load_functions(args.plc, work, "".join(read_fbd_helpers(fbd)))
        execute_network("FBD", read_fbd(fbd, decode), scenarios, read_inputs, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"FBD: PLCopen connections and embedded FCs match {count} scans")
        execute_network("CFC", read_cfc(cfc, decode), scenarios, read_inputs, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"CFC: editable model matches {count} scans")

    initial = {
        "Phase": 0,
        "Fault": 0,
        "LastFault": 0,
        "ActiveRecipe": 0,
        "RetainedCycles": 0,
        "StepStart": 0,
        "PrevStart": False,
        "PrevReset": False,
        "ValveAExt": False,
        "ValveARet": False,
        "ValveBExt": False,
        "ValveBRet": False,
        "RunLight": False,
        "FaultLight": False,
        "TimeoutLight": False,
    }
    execute_grafcet(
        read_grafcet(grafcet),
        scenarios,
        read_inputs,
        expect,
        OUTPUTS,
        initial_state=initial,
        helpers_factory=lambda _state, _sample: {
            "LatchFault": latch_fault,
            "NextCycles": next_cycles,
        },
    )
    print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
