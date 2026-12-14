#!/usr/bin/env python3
"""Verify ST-011 cold-room thermostat views against trace.csv."""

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

CASE = ROOT / "docs/scripts/st/ST-011"
OUTPUTS = (
    "CompressorOn",
    "SensorFault",
    "RunLockout",
    "RestartBlocked",
    "FaultCount",
    "OffElapsed",
    "RunElapsed",
)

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
"""

FC_SIGNATURES = {
    "CheckSensorFault": (("TempVal", ctypes.c_int32),),
    "NextFaultCount": (("FaultNow", ctypes.c_bool), ("PrevFault", ctypes.c_bool), ("PrevCount", ctypes.c_int32)),
    "NextRunLockout": (
        ("En", ctypes.c_bool),
        ("CurLockout", ctypes.c_bool),
        ("Rst", ctypes.c_bool),
        ("FaultNow", ctypes.c_bool),
        ("MaxRunQ", ctypes.c_bool),
    ),
    "WantCooling": (("TempVal", ctypes.c_int32), ("PrevComp", ctypes.c_bool), ("Blocked", ctypes.c_bool)),
    "CalcRestartBlocked": (
        ("En", ctypes.c_bool),
        ("WantCool", ctypes.c_bool),
        ("PrevComp", ctypes.c_bool),
        ("HadRunVal", ctypes.c_bool),
        ("RestartQ", ctypes.c_bool),
    ),
}
FC_RETURNS = {
    "CheckSensorFault": ctypes.c_bool,
    "NextFaultCount": ctypes.c_int32,
    "NextRunLockout": ctypes.c_bool,
    "WantCooling": ctypes.c_bool,
    "CalcRestartBlocked": ctypes.c_bool,
}

DRIVER = r"""
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>

extern uint8_t Enable, FaultReset, CompressorOn, SensorFault, RunLockout, RestartBlocked;
extern int32_t TempTenths, FaultCount;
extern int64_t __VirtualNow, OffElapsed, RunElapsed;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    int64_t now_us;
    unsigned en, rst;
    int32_t temp;
    int fields;
    while ((fields = scanf("%" SCNd64 " %u %d %u", &now_us, &en, &temp, &rst)) == 4) {
        __VirtualNow = now_us * 1000LL;
        Enable = en != 0;
        TempTenths = temp;
        FaultReset = rst != 0;
        OB_MAIN(OB_MAIN_instance);
        printf("%u,%u,%u,%u,%d,%" PRId64 ",%" PRId64 "\n",
               (unsigned)CompressorOn, (unsigned)SensorFault, (unsigned)RunLockout,
               (unsigned)RestartBlocked, FaultCount, OffElapsed / 1000, RunElapsed / 1000);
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
    text = re.sub(r"^DINT#", "", text).replace("_", "")
    return int(text)


def read_inputs(row):
    return {
        "Now": int(row["now_us"]),
        "Enable": row["enable"] == "1",
        "TempTenths": int(row["temp_tenths"]),
        "FaultReset": row["fault_reset"] == "1",
    }


def expect(label, row, outputs):
    comp, fault, lockout, blk, fcnt, off_us, run_us = outputs
    got = (int(bool(comp)), int(bool(fault)), int(bool(lockout)), int(bool(blk)), int(fcnt), int(off_us), int(run_us))
    wanted = (
        int(row["compressor_on"]),
        int(row["sensor_fault"]),
        int(row["run_lockout"]),
        int(row["restart_blocked"]),
        int(row["fault_count"]),
        int(row["off_elapsed_us"]),
        int(row["run_elapsed_us"]),
    )
    if got != wanted:
        raise ValueError(f"{label}: {row['scenario']}/{row['now_us']}: expected {wanted}, got {got}")
    if got[1] == 1 and got[0] == 1:
        raise ValueError(f"{label}: compressor active during sensor fault")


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
    timers = directory / f"timers_{label}.st"
    timers.write_text(VIRTUAL_TIMERS, encoding="utf-8")
    program = compile_native(plc, cc, [st_path, timers], DRIVER, directory, f"cold_{label}")
    for _, rows in scenarios:
        samples = "\n".join(
            f"{r['now_us']} {r['enable']} {r['temp_tenths']} {r['fault_reset']}"
            for r in rows
        ) + "\n"
        lines = run([program], samples).splitlines()
        for row, line in zip(rows, lines, strict=True):
            expect(label, row, tuple(map(int, line.split(","))))


def grafcet_helpers_factory(base_helpers):
    def factory(state, sample):
        rg_mem = state.setdefault("_rg_mem", {})
        mr_mem = state.setdefault("_mr_mem", {})
        res = dict(base_helpers)

        def step_restart_ton(sig, pt):
            out = _fb("TON", {"IN": sig, "PT": pt, "Now": sample["Now"]}, rg_mem)
            state["_rg_q"] = out["Q"]
            return out["ET"]

        def step_max_run_ton(sig, pt):
            out = _fb("TON", {"IN": sig, "PT": pt, "Now": sample["Now"]}, mr_mem)
            state["_mr_q"] = out["Q"]
            return out["ET"]

        res["StepRestartTon"] = step_restart_ton
        res["StepMaxRunTon"] = step_max_run_ton
        res["RestartDone"] = lambda: state.get("_rg_q", False)
        res["MaxRunDone"] = lambda: state.get("_mr_q", False)
        return res
    return factory


def main():
    args = add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    source = compose_or_verify(CASE, ("cold-room",), CASE / "st/cold-room.st", args.compose)
    if args.compose:
        return
    timers_hdr = args.stdlib.resolve() / "include/timers.st"
    if not timers_hdr.is_file():
        raise ValueError(f"Missing RuSTy stdlib timers header: {timers_hdr}")

    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)

    fbd = CASE / "fbd/cold-room.xml"
    cfc = CASE / "cfc/cold-room.drawio"
    grafcet = CASE / "grafcet/cold-room.drawio"
    validate_diagrams(args, fbd, cfc, grafcet)

    for view, path in (("st", source), ("ladder", CASE / "ld/cold-room.ladder"),
                       ("sfc", CASE / "sfc/cold-room.sfc")):
        print(roundtrip(args.dendri.resolve(), view, path), flush=True)

    run([args.plc, "--check", "-i", timers_hdr, source])
    print("ST: RuSTy stdlib timers.st typecheck OK")

    ld_st_text = translate(args.dendri.resolve(), "ladder", "st", CASE / "ld/cold-room.ladder")
    signatures = {name: tuple(port for port, _ in sig) for name, sig in FC_SIGNATURES.items()}

    with TemporaryDirectory(prefix="st-011-") as temporary:
        directory = Path(temporary)
        ld_st = directory / "ld_as_st.st"
        ld_st.write_text(ld_st_text, encoding="utf-8")
        print(roundtrip(args.dendri.resolve(), "st", ld_st), flush=True)

        check_native(args.plc, args.cc, source, directory, "st", scenarios)
        check_native(args.plc, args.cc, ld_st, directory, "ld_st", scenarios)
        print(f"ST & LD->ST: RuSTy virtual-clock output matches {count} scans")

        helpers = load_functions(args.plc, directory, "".join(read_fbd_helpers(fbd)))
        execute_network("FBD", read_fbd(fbd, decode), scenarios, read_inputs, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"FBD: PLCopen connections and TON guards match {count} scans")

        execute_network("CFC", read_cfc(cfc, decode), scenarios, read_inputs, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"CFC: editable model matches {count} scans")

        initial = {
            "CompressorOn": False,
            "SensorFault": False,
            "RunLockout": False,
            "RestartBlocked": False,
            "FaultCount": 0,
            "OffElapsed": 0,
            "RunElapsed": 0,
            "HadRun": False,
            "PrevSensorFault": False,
        }
        execute_grafcet(read_grafcet(grafcet), scenarios, read_inputs, expect, OUTPUTS,
                        initial_state=initial, helpers_factory=grafcet_helpers_factory(helpers))
        print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
