#!/usr/bin/env python3
"""Verify ST-012 conveyor batch counter views against trace.csv."""

import argparse
import ctypes
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
from st_common import (
    ROOT,
    _fb,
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

CASE = ROOT / "docs/scripts/st/ST-012"
OUTPUTS = (
    "State",
    "Motor1",
    "Motor2",
    "GreenLight",
    "RedLight",
    "AlarmLight",
    "ActiveParts",
    "BatchFull",
    "BeltEmpty",
    "CompletedBatches",
)

IEC_FBS = """\
FUNCTION_BLOCK R_TRIG
    VAR_INPUT CLK : BOOL; END_VAR
    VAR_OUTPUT Q : BOOL; END_VAR
    VAR M : BOOL := FALSE; END_VAR
    Q := CLK AND (NOT M);
    M := CLK;
END_FUNCTION_BLOCK
FUNCTION_BLOCK CTU
    VAR_INPUT CU : BOOL; R : BOOL; PV : DINT; END_VAR
    VAR_OUTPUT Q : BOOL; CV : DINT; END_VAR
    VAR M : BOOL := FALSE; END_VAR
    IF R THEN CV := 0; ELSIF CU AND (NOT M) THEN CV := CV + 1; END_IF;
    M := CU;
    Q := CV >= PV;
END_FUNCTION_BLOCK
FUNCTION_BLOCK CTUD
    VAR_INPUT CU : BOOL; CD : BOOL; R : BOOL; LD : BOOL; PV : DINT; END_VAR
    VAR_OUTPUT QU : BOOL; QD : BOOL; CV : DINT; END_VAR
    VAR MU : BOOL := FALSE; MD : BOOL := FALSE; END_VAR
    IF R THEN
        CV := 0;
    ELSIF LD THEN
        CV := PV;
    ELSE
        IF CU AND (NOT MU) THEN CV := CV + 1; END_IF;
        IF CD AND (NOT MD) THEN CV := CV - 1; END_IF;
    END_IF;
    MU := CU;
    MD := CD;
    QU := CV >= PV;
    QD := CV <= 0;
END_FUNCTION_BLOCK
"""

FC_SIGNATURES = {
    "NextConveyorState": (
        ("CurState", ctypes.c_int32),
        ("StartPulse", ctypes.c_bool),
        ("StopOk", ctypes.c_bool),
        ("EmergOk", ctypes.c_bool),
        ("ResetPulse", ctypes.c_bool),
        ("IsBatchFull", ctypes.c_bool),
    ),
    "CalcMotor1": (("CurState", ctypes.c_int32),),
    "CalcMotor2": (("CurState", ctypes.c_int32), ("IsEmpty", ctypes.c_bool)),
    "CalcGreenLight": (("CurState", ctypes.c_int32),),
    "CalcRedLight": (("CurState", ctypes.c_int32),),
    "CalcAlarmLight": (("CurState", ctypes.c_int32),),
}
FC_RETURNS = {
    "NextConveyorState": ctypes.c_int32,
    "CalcMotor1": ctypes.c_bool,
    "CalcMotor2": ctypes.c_bool,
    "CalcGreenLight": ctypes.c_bool,
    "CalcRedLight": ctypes.c_bool,
    "CalcAlarmLight": ctypes.c_bool,
}

DRIVER = r"""
#include <stdint.h>
#include <stdio.h>

extern uint8_t StartPb, StopPb, EmergencyOk, ResetPb, EntrySensor, ExitSensor;
extern uint8_t Motor1, Motor2, GreenLight, RedLight, AlarmLight, BatchFull, BeltEmpty;
extern int32_t BatchTarget, State, ActiveParts, CompletedBatches;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    unsigned start, stop, emerg, rst, ent, ex;
    int32_t target;
    int fields;
    while ((fields = scanf("%u %u %u %u %u %u %d", &start, &stop, &emerg, &rst, &ent, &ex, &target)) == 7) {
        StartPb = start != 0;
        StopPb = stop != 0;
        EmergencyOk = emerg != 0;
        ResetPb = rst != 0;
        EntrySensor = ent != 0;
        ExitSensor = ex != 0;
        BatchTarget = target;
        OB_MAIN(OB_MAIN_instance);
        printf("%d,%u,%u,%u,%u,%u,%d,%u,%u,%d\n",
               State, (unsigned)Motor1, (unsigned)Motor2,
               (unsigned)GreenLight, (unsigned)RedLight, (unsigned)AlarmLight,
               ActiveParts, (unsigned)BatchFull, (unsigned)BeltEmpty, CompletedBatches);
    }
    return fields == EOF ? 0 : 1;
}
"""


def decode(text):
    if text in ("TRUE", "FALSE"):
        return text == "TRUE"
    text = re.sub(r"^DINT#", "", text).replace("_", "")
    return int(text)


def read_inputs(row):
    return {
        "StartPb": row["start_pb"] == "1",
        "StopPb": row["stop_pb"] == "1",
        "EmergencyOk": row["emergency_ok"] == "1",
        "ResetPb": row["reset_pb"] == "1",
        "EntrySensor": row["entry_sensor"] == "1",
        "ExitSensor": row["exit_sensor"] == "1",
        "BatchTarget": int(row["batch_target"]),
    }


def expect(label, row, outputs):
    state, m1, m2, grn, red, alm, parts, full, empty, done = outputs
    got = (
        int(state), int(bool(m1)), int(bool(m2)), int(bool(grn)),
        int(bool(red)), int(bool(alm)), int(parts), int(bool(full)),
        int(bool(empty)), int(done),
    )
    wanted = (
        int(row["state"]),
        int(row["motor1"]),
        int(row["motor2"]),
        int(row["green_light"]),
        int(row["red_light"]),
        int(row["alarm_light"]),
        int(row["active_parts"]),
        int(row["batch_full"]),
        int(row["belt_empty"]),
        int(row["completed_batches"]),
    )
    if got != wanted:
        raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: expected {wanted}, got {got}")
    if got[6] < 0:
        raise ValueError(f"{label}: ActiveParts became negative: {got[6]}")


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


def check_native(plc, cc, st_path, directory, label, scenarios):
    fbs = directory / f"fbs_{label}.st"
    fbs.write_text(IEC_FBS, encoding="utf-8")
    program = compile_native(plc, cc, [st_path, fbs], DRIVER, directory, f"conveyor_{label}")
    for _, rows in scenarios:
        samples = "\n".join(
            f"{r['start_pb']} {r['stop_pb']} {r['emergency_ok']} {r['reset_pb']} "
            f"{r['entry_sensor']} {r['exit_sensor']} {r['batch_target']}"
            for r in rows
        ) + "\n"
        lines = run([program], samples).splitlines()
        for row, line in zip(rows, lines, strict=True):
            expect(label, row, tuple(map(int, line.split(","))))


def grafcet_helpers_factory(base_helpers):
    def factory(state, _sample):
        se = state.setdefault("_se", {})
        re_st = state.setdefault("_re", {})
        ee = state.setdefault("_ee", {})
        xe = state.setdefault("_xe", {})
        sc = state.setdefault("_sc", {"cv": 0})
        tb = state.setdefault("_tb", {})

        def step_conveyor(start, stop, emerg, rst, ent, ex, target):
            sq = _fb("R_TRIG", {"CLK": start}, se)["Q"]
            rq = _fb("R_TRIG", {"CLK": rst}, re_st)["Q"]
            eq = _fb("R_TRIG", {"CLK": ent}, ee)["Q"]
            xq = _fb("R_TRIG", {"CLK": ex}, xe)["Q"]
            prev = state["State"]
            rst_pulse = (prev == 3) and emerg and rq
            cin = emerg and stop and (prev == 1) and eq and (not state["BatchFull"])
            cout = emerg and stop and (prev in (1, 2)) and xq and (not state["BeltEmpty"])
            sc_out = _fb("CTUD", {"CU": cin, "CD": cout, "R": rst_pulse, "LD": False, "PV": target}, sc)
            bd = emerg and stop and (prev == 1) and sc_out["QU"]
            tb_out = _fb("CTU", {"CU": bd, "R": False, "PV": 100}, tb)
            new_state = base_helpers["NextConveyorState"](prev, sq, stop, emerg, rq, sc_out["QU"])
            state["State"] = new_state
            state["ActiveParts"] = sc_out["CV"]
            state["BatchFull"] = sc_out["QU"]
            state["BeltEmpty"] = sc_out["QD"]
            state["CompletedBatches"] = tb_out["CV"]
            state["Motor1"] = base_helpers["CalcMotor1"](new_state)
            state["Motor2"] = base_helpers["CalcMotor2"](new_state, sc_out["QD"])
            state["GreenLight"] = base_helpers["CalcGreenLight"](new_state)
            state["RedLight"] = base_helpers["CalcRedLight"](new_state)
            state["AlarmLight"] = base_helpers["CalcAlarmLight"](new_state)
            return new_state

        return {"StepConveyor": step_conveyor}
    return factory


def main():
    args = add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    source = compose_or_verify(CASE, ("conveyor",), CASE / "st/conveyor.st", args.compose)
    if args.compose:
        return
    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)

    fbd = CASE / "fbd/conveyor.xml"
    cfc = CASE / "cfc/conveyor.drawio"
    grafcet = CASE / "grafcet/conveyor.drawio"
    validate_diagrams(args, fbd, cfc, grafcet)

    for view, path in (("st", source), ("ladder", CASE / "ld/conveyor.ladder"),
                       ("sfc", CASE / "sfc/conveyor.sfc")):
        print(roundtrip(args.dendri.resolve(), view, path), flush=True)

    ld_st_text = translate(args.dendri.resolve(), "ladder", "st", CASE / "ld/conveyor.ladder")
    signatures = {name: tuple(port for port, _ in sig) for name, sig in FC_SIGNATURES.items()}

    with TemporaryDirectory(prefix="st-012-") as temporary:
        directory = Path(temporary)
        ld_st = directory / "ld_as_st.st"
        ld_st.write_text(ld_st_text, encoding="utf-8")
        print(roundtrip(args.dendri.resolve(), "st", ld_st), flush=True)

        check_native(args.plc, args.cc, source, directory, "st", scenarios)
        check_native(args.plc, args.cc, ld_st, directory, "ld_st", scenarios)
        print(f"ST & LD->ST: RuSTy native output matches {count} scans")

        helpers = load_functions(args.plc, directory, "".join(read_fbd_helpers(fbd)))
        execute_network("FBD", read_fbd(fbd, decode), scenarios, read_inputs, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"FBD: PLCopen connections and CTUD/CTU/R_TRIG blocks match {count} scans")

        execute_network("CFC", read_cfc(cfc, decode), scenarios, read_inputs, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"CFC: editable model matches {count} scans")

        initial = {
            "State": 0,
            "Motor1": False,
            "Motor2": False,
            "GreenLight": False,
            "RedLight": True,
            "AlarmLight": False,
            "ActiveParts": 0,
            "BatchFull": False,
            "BeltEmpty": True,
            "CompletedBatches": 0,
        }
        execute_grafcet(read_grafcet(grafcet), scenarios, read_inputs, expect, OUTPUTS,
                        initial_state=initial, helpers_factory=grafcet_helpers_factory(helpers))
        print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
