#!/usr/bin/env python3
"""Verify ST-003 analog scaling views and boundary probe against trace.csv."""

import argparse
import ctypes
import math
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
    stdlib_flags,
    trace_scenarios,
    translate,
    validate_diagrams,
)

CASE = ROOT / "docs/scripts/st/ST-003"
INPUTS = {"Enable": "enable", "Profile": "profile", "RawAdc": "raw_adc"}
OUTPUTS = (
    "OutputEnabled",
    "UnderRange",
    "OverRange",
    "VoltageMv",
    "OutMax",
    "DutyOut",
    "RatioNum",
    "RatioDen",
)
TRACE_KEYS = (
    "output_enabled",
    "under_range",
    "over_range",
    "voltage_mv",
    "out_max",
    "duty_out",
    "ratio_num",
    "ratio_den",
)
FC_SIGNATURES = {
    "ProfileOutMax": (("BoardKind", ctypes.c_int32),),
    "CalcUnderRange": (("En", ctypes.c_bool), ("BoardKind", ctypes.c_int32), ("Raw", ctypes.c_int32)),
    "CalcOverRange": (("En", ctypes.c_bool), ("BoardKind", ctypes.c_int32), ("Raw", ctypes.c_int32)),
    "CalcVoltageMv": (("En", ctypes.c_bool), ("BoardKind", ctypes.c_int32), ("Raw", ctypes.c_int32)),
    "CalcDutyOut": (("En", ctypes.c_bool), ("BoardKind", ctypes.c_int32), ("Raw", ctypes.c_int32)),
    "CalcRatioNum": (("En", ctypes.c_bool), ("DutyCount", ctypes.c_int32), ("MaxOut", ctypes.c_int32)),
    "CalcRatioDen": (("En", ctypes.c_bool), ("DutyCount", ctypes.c_int32), ("MaxOut", ctypes.c_int32)),
}
FC_RETURNS = {
    "ProfileOutMax": ctypes.c_int32,
    "CalcUnderRange": ctypes.c_bool,
    "CalcOverRange": ctypes.c_bool,
    "CalcVoltageMv": ctypes.c_int32,
    "CalcDutyOut": ctypes.c_int32,
    "CalcRatioNum": ctypes.c_int32,
    "CalcRatioDen": ctypes.c_int32,
}

DRIVER = r"""
#include <stdint.h>
#include <stdio.h>

extern uint8_t Enable, OutputEnabled, UnderRange, OverRange;
extern int32_t Profile, RawAdc, VoltageMv, OutMax, DutyOut, RatioNum, RatioDen;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    unsigned en;
    int32_t prof, raw;
    int fields;
    while ((fields = scanf("%u %d %d", &en, &prof, &raw)) == 3) {
        Enable = en != 0;
        Profile = prof;
        RawAdc = raw;
        OB_MAIN(OB_MAIN_instance);
        printf("%u,%u,%u,%d,%d,%d,%d,%d\n",
               (unsigned)OutputEnabled, (unsigned)UnderRange, (unsigned)OverRange,
               VoltageMv, OutMax, DutyOut, RatioNum, RatioDen);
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
        "Enable": row["enable"] == "1",
        "Profile": int(row["profile"]),
        "RawAdc": int(row["raw_adc"]),
    }


def expect(label, row, outputs):
    values = tuple(int(v) if isinstance(v, bool) else v for v in outputs)
    wanted = tuple(int(row[k]) for k in TRACE_KEYS)
    if values != wanted:
        raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: expected {wanted}, got {values}")
    duty, num, den = values[5], values[6], values[7]
    if duty == 0 and (num, den) != (0, 1):
        raise ValueError(f"{label}: zero duty must yield 0/1, got {num}/{den}")
    if duty > 0 and math.gcd(num, den) != 1:
        raise ValueError(f"{label}: ratio {num}/{den} is not reduced")


def load_functions(plc, directory, source, includes, library_dir):
    sourcefile = directory / "helpers.st"
    sourcefile.write_text(source, encoding="utf-8")
    shared = directory / "helpers.so"
    run([plc, *includes, "--shared", "-L", library_dir, "-l:libiec61131std.a", "-o", shared, sourcefile])
    image = ctypes.CDLL(str(shared))
    functions = {}
    for name, signature in FC_SIGNATURES.items():
        native = getattr(image, name)
        native.argtypes = tuple(typ for _, typ in signature)
        native.restype = FC_RETURNS[name]
        functions[name] = native
    return functions


def check_native(plc, cc, st_path, directory, label, includes, lib, scenarios):
    program = compile_native(plc, cc, [st_path], DRIVER, directory, f"analog_{label}",
                             includes, lib / "libiec61131std.a")
    for _, rows in scenarios:
        samples = "\n".join(f"{r['enable']} {r['profile']} {r['raw_adc']}" for r in rows) + "\n"
        lines = run([program], samples).splitlines()
        for row, line in zip(rows, lines, strict=True):
            expect(label, row, tuple(map(int, line.split(","))))


def check_probe(dendri, plc):
    probe = CASE / "st/probe_float_dialects.st"
    r1 = subprocess.run([str(dendri), "roundtrip", "--lang", "st", str(probe)],
                        cwd=ROOT, capture_output=True, text=True)
    if r1.returncode == 0 or "Dot" not in (r1.stdout + r1.stderr):
        raise ValueError(f"Expected probe rejection on `.5` in DendriForge, got rc={r1.returncode}: {r1.stderr}")
    r2 = subprocess.run([plc, "--check", str(probe)], cwd=ROOT, capture_output=True, text=True)
    if r2.returncode == 0:
        raise ValueError("Expected probe rejection on `1.` in RuSTy")


def main():
    parser = add_common_args(argparse.ArgumentParser(description=__doc__))
    parser.add_argument("--stdlib-selectors", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    source = compose_or_verify(CASE, ("analog-scale",), CASE / "st/analog-scale.st", args.compose)
    if args.compose:
        return
    base_includes, lib = stdlib_flags(args)
    includes = ["-i", str(args.stdlib.resolve() / "include/selectors.st"), *base_includes]
    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)

    fbd = CASE / "fbd/analog-scale.xml"
    cfc = CASE / "cfc/analog-scale.drawio"
    grafcet = CASE / "grafcet/analog-scale.drawio"
    validate_diagrams(args, fbd, cfc, grafcet)

    for view, path in (("st", source), ("ladder", CASE / "ld/analog-scale.ladder"),
                       ("sfc", CASE / "sfc/analog-scale.sfc")):
        print(roundtrip(args.dendri.resolve(), view, path), flush=True)

    ld_st_text = translate(args.dendri.resolve(), "ladder", "st", CASE / "ld/analog-scale.ladder")
    signatures = {name: tuple(port for port, _ in sig) for name, sig in FC_SIGNATURES.items()}

    with TemporaryDirectory(prefix="st-003-") as temporary:
        directory = Path(temporary)
        ld_st = directory / "ld_as_st.st"
        ld_st.write_text(ld_st_text, encoding="utf-8")
        print(roundtrip(args.dendri.resolve(), "st", ld_st), flush=True)

        rusty_st = directory / "rusty_st.st"
        rusty_st.write_text(re.sub(r"^USING\s+std\.iec\.math;\s*\n?", "", source.read_text(encoding="utf-8"), flags=re.MULTILINE),
                            encoding="utf-8")
        rusty_ld_st = directory / "rusty_ld_st.st"
        rusty_ld_st.write_text(re.sub(r"^USING\s+std\.iec\.math;\s*\n?", "", ld_st_text, flags=re.MULTILINE),
                               encoding="utf-8")
        check_native(args.plc, args.cc, rusty_st, directory, "st", includes, lib, scenarios)
        check_native(args.plc, args.cc, rusty_ld_st, directory, "ld_st", includes, lib, scenarios)
        print(f"ST & LD->ST: RuSTy native output matches {count} scans")

        fbd_work = directory / "fbd"
        fbd_work.mkdir()
        helpers = load_functions(args.plc, fbd_work, "".join(read_fbd_helpers(fbd)), includes, lib)
        execute_network("FBD", read_fbd(fbd, decode), scenarios, read_inputs, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"FBD: PLCopen connections and embedded FCs match {count} scans")

        execute_network("CFC", read_cfc(cfc, decode), scenarios, read_inputs, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"CFC: editable model matches {count} scans")

        initial = {
            "OutputEnabled": False,
            "UnderRange": False,
            "OverRange": False,
            "VoltageMv": 0,
            "OutMax": 65535,
            "DutyOut": 0,
            "RatioNum": 0,
            "RatioDen": 1,
        }
        execute_grafcet(read_grafcet(grafcet), scenarios, read_inputs, expect, OUTPUTS,
                        initial_state=initial,
                        helpers_factory=lambda _state, _sample: helpers)
        print(f"GRAFCET: stable situations match {count} scans")

    check_probe(args.dendri.resolve(), args.plc)
    print("Probe: float shorthand dialect boundary verified")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
