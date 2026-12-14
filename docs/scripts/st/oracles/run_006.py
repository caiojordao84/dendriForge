#!/usr/bin/env python3
"""Verify ST-006 multiplexed seven-segment display views and boundary probe against trace.csv."""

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
    stdlib_flags,
    trace_scenarios,
    translate,
    validate_diagrams,
)

CASE = ROOT / "docs/scripts/st/ST-006"
OUTPUTS = (
    "ActiveDigit",
    "CurrentGlyph",
    "SegmentMask",
    "DigitSelectMask",
    "HeartbeatOn",
    "OutOfRange",
)

NATIVE_BITS = """\
FUNCTION BIT_AND : BYTE
VAR_INPUT Left : BYTE; Right : BYTE; END_VAR
    BIT_AND := Left AND Right;
END_FUNCTION
FUNCTION BIT_OR : BYTE
VAR_INPUT Left : BYTE; Right : BYTE; END_VAR
    BIT_OR := Left OR Right;
END_FUNCTION
FUNCTION BIT_XOR : BYTE
VAR_INPUT Left : BYTE; Right : BYTE; END_VAR
    BIT_XOR := Left XOR Right;
END_FUNCTION
FUNCTION BIT_NOT : BYTE
VAR_INPUT Value : BYTE; END_VAR
    BIT_NOT := NOT Value;
END_FUNCTION
"""

FC_SIGNATURES = {
    "NextScanDigit": (
        ("En", ctypes.c_bool),
        ("WasEn", ctypes.c_bool),
        ("NowTime", ctypes.c_int64),
        ("LastScanTime", ctypes.c_int64),
        ("PrevDigit", ctypes.c_int32),
    ),
    "NextScanTime": (
        ("En", ctypes.c_bool),
        ("WasEn", ctypes.c_bool),
        ("NowTime", ctypes.c_int64),
        ("LastScanTime", ctypes.c_int64),
    ),
    "NextHeartbeatState": (
        ("En", ctypes.c_bool),
        ("WasEn", ctypes.c_bool),
        ("NowTime", ctypes.c_int64),
        ("LastHbTime", ctypes.c_int64),
        ("PrevHbState", ctypes.c_bool),
    ),
    "NextHeartbeatTime": (
        ("En", ctypes.c_bool),
        ("WasEn", ctypes.c_bool),
        ("NowTime", ctypes.c_int64),
        ("LastHbTime", ctypes.c_int64),
    ),
    "CalcOutOfRange": (("En", ctypes.c_bool), ("Candidate", ctypes.c_int32)),
    "ExtractDigit": (("Candidate", ctypes.c_int32), ("Pos", ctypes.c_int32)),
    "CalcCurrentGlyph": (("En", ctypes.c_bool), ("Candidate", ctypes.c_int32), ("DigitIdx", ctypes.c_int32)),
    "LookupDigitMask": (("GlyphVal", ctypes.c_int32),),
    "BlankSegmentMask": (("Invert", ctypes.c_bool),),
    "CalcSegmentOut": (
        ("En", ctypes.c_bool),
        ("Invert", ctypes.c_bool),
        ("RawMask", ctypes.c_uint8),
        ("DpPos", ctypes.c_int32),
        ("DigitIdx", ctypes.c_int32),
        ("HbState", ctypes.c_bool),
    ),
    "CalcSelectMask": (("En", ctypes.c_bool), ("DigitIdx", ctypes.c_int32)),
}
FC_RETURNS = {
    "NextScanDigit": ctypes.c_int32,
    "NextScanTime": ctypes.c_int64,
    "NextHeartbeatState": ctypes.c_bool,
    "NextHeartbeatTime": ctypes.c_int64,
    "CalcOutOfRange": ctypes.c_bool,
    "ExtractDigit": ctypes.c_int32,
    "CalcCurrentGlyph": ctypes.c_int32,
    "LookupDigitMask": ctypes.c_uint8,
    "BlankSegmentMask": ctypes.c_uint8,
    "CalcSegmentOut": ctypes.c_uint8,
    "CalcSelectMask": ctypes.c_uint8,
}

DRIVER = r"""
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>

extern uint8_t DisplayEnable, CommonAnode, SegmentMask, DigitSelectMask, HeartbeatOn, OutOfRange;
extern int32_t DisplayValue, DpDigit, ActiveDigit, CurrentGlyph;
extern int64_t Now;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    int64_t now_us;
    unsigned en, anode;
    int32_t val, dp;
    int fields;
    while ((fields = scanf("%" SCNd64 " %u %u %d %d", &now_us, &en, &anode, &val, &dp)) == 5) {
        Now = now_us * 1000LL;
        DisplayEnable = en != 0;
        CommonAnode = anode != 0;
        DisplayValue = val;
        DpDigit = dp;
        OB_MAIN(OB_MAIN_instance);
        printf("%d,%d,%02X,%02X,%u,%u\n",
               ActiveDigit, CurrentGlyph, (unsigned)SegmentMask, (unsigned)DigitSelectMask,
               (unsigned)HeartbeatOn, (unsigned)OutOfRange);
    }
    return fields == EOF ? 0 : 1;
}
"""


def decode(text):
    if text in ("TRUE", "FALSE"):
        return text == "TRUE"
    if text.startswith("T#"):
        return 0
    text = re.sub(r"^(?:BYTE|DINT)#", "", text).replace("_", "")
    if "#" in text:
        base, digits = text.split("#", 1)
        return int(digits, int(base))
    return int(text)


def read_inputs_ns(row):
    return {
        "Now": int(row["now_us"]) * 1000,
        "DisplayEnable": row["display_enable"] == "1",
        "CommonAnode": row["common_anode"] == "1",
        "DisplayValue": int(row["display_value"]),
        "DpDigit": int(row["dp_digit"]),
    }


def read_inputs_us(row):
    return {
        "Now": int(row["now_us"]),
        "DisplayEnable": row["display_enable"] == "1",
        "CommonAnode": row["common_anode"] == "1",
        "DisplayValue": int(row["display_value"]),
        "DpDigit": int(row["dp_digit"]),
    }


def expect(label, row, outputs):
    active, glyph, seg_mask, sel_mask, hb, oor = outputs
    got = (int(active), int(glyph), int(seg_mask), int(sel_mask), int(bool(hb)), int(bool(oor)))
    wanted = (
        int(row["active_digit"]),
        int(row["current_glyph"]),
        int(row["segment_mask"], 16),
        int(row["digit_select_mask"], 16),
        int(row["heartbeat_on"]),
        int(row["out_of_range"]),
    )
    if got != wanted:
        raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: expected {wanted}, got {got}")
    if bin(got[3]).count("1") > 1:
        raise ValueError(f"{label}: anti-ghosting invariant violated, DigitSelectMask=0x{got[3]:02X}")


def load_functions(plc, directory, source, includes, library_dir):
    sourcefile = directory / "helpers.st"
    sourcefile.write_text(source, encoding="utf-8")
    bits = directory / "bits.st"
    bits.write_text(NATIVE_BITS, encoding="utf-8")
    shared = directory / "helpers.so"
    run([plc, *includes, "--shared", "-L", library_dir, "-l:libiec61131std.a", "-o", shared, sourcefile, bits])
    image = ctypes.CDLL(str(shared))
    functions = {}
    for name, signature in FC_SIGNATURES.items():
        native = getattr(image, name)
        native.argtypes = tuple(typ for _, typ in signature)
        native.restype = FC_RETURNS[name]
        functions[name] = native
    return functions


def check_native(plc, cc, st_path, directory, label, includes, lib, scenarios):
    bits = directory / f"bits_{label}.st"
    bits.write_text(NATIVE_BITS, encoding="utf-8")
    program = compile_native(plc, cc, [st_path, bits], DRIVER, directory, f"sevenseg_{label}",
                             includes, lib / "libiec61131std.a")
    for _, rows in scenarios:
        samples = "\n".join(
            f"{r['now_us']} {r['display_enable']} {r['common_anode']} {r['display_value']} {r['dp_digit']}"
            for r in rows
        ) + "\n"
        lines = run([program], samples).splitlines()
        for row, line in zip(rows, lines, strict=True):
            parts = line.split(",")
            vals = (int(parts[0]), int(parts[1]), int(parts[2], 16), int(parts[3], 16), int(parts[4]), int(parts[5]))
            expect(label, row, vals)


def check_probe(dendri, plc):
    probe = CASE / "st/probe_array_bounds_init.st"
    r1 = subprocess.run([str(dendri), "roundtrip", "--lang", "st", str(probe)],
                        cwd=ROOT, capture_output=True, text=True)
    if r1.returncode == 0 or "ERR_ARRAY_BOUNDS_CONST" not in (r1.stdout + r1.stderr):
        raise ValueError(f"Expected probe rejection ERR_ARRAY_BOUNDS_CONST, got rc={r1.returncode}: {r1.stderr}")
    run([plc, "--check", str(probe)])


def main():
    args = add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    source = compose_or_verify(CASE, ("seven-seg",), CASE / "st/seven-seg.st", args.compose)
    if args.compose:
        return
    includes, lib = stdlib_flags(args)
    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)

    fbd = CASE / "fbd/seven-seg.xml"
    cfc = CASE / "cfc/seven-seg.drawio"
    grafcet = CASE / "grafcet/seven-seg.drawio"
    validate_diagrams(args, fbd, cfc, grafcet)

    for view, path in (("st", source), ("ladder", CASE / "ld/seven-seg.ladder"),
                       ("sfc", CASE / "sfc/seven-seg.sfc")):
        print(roundtrip(args.dendri.resolve(), view, path), flush=True)

    ld_st_text = translate(args.dendri.resolve(), "ladder", "st", CASE / "ld/seven-seg.ladder")
    signatures = {name: tuple(port for port, _ in sig) for name, sig in FC_SIGNATURES.items()}

    with TemporaryDirectory(prefix="st-006-") as temporary:
        directory = Path(temporary)
        ld_st = directory / "ld_as_st.st"
        ld_st.write_text(ld_st_text, encoding="utf-8")
        print(roundtrip(args.dendri.resolve(), "st", ld_st), flush=True)

        check_native(args.plc, args.cc, source, directory, "st", includes, lib, scenarios)
        print(f"ST: RuSTy native output matches {count} scans")

        fbd_work = directory / "fbd"
        fbd_work.mkdir()
        helpers = load_functions(args.plc, fbd_work, "".join(read_fbd_helpers(fbd)), includes, lib)
        execute_network("FBD", read_fbd(fbd, decode), scenarios, read_inputs_ns, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"FBD: PLCopen connections and embedded FCs match {count} scans")

        execute_network("CFC", read_cfc(cfc, decode), scenarios, read_inputs_ns, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"CFC: editable model matches {count} scans")

        grafcet_helpers = dict(helpers)
        grafcet_helpers["NextHeartbeatState"] = (
            lambda en, was, now_u, lhb_u, prev: helpers["NextHeartbeatState"](en, was, now_u * 1000, lhb_u * 1000, prev)
        )
        grafcet_helpers["NextHeartbeatTime"] = (
            lambda en, was, now_u, lhb_u: helpers["NextHeartbeatTime"](en, was, now_u * 1000, lhb_u * 1000) // 1000
        )
        initial = {
            "ActiveDigit": 0,
            "CurrentGlyph": 0,
            "SegmentMask": 0,
            "DigitSelectMask": 0,
            "HeartbeatOn": False,
            "OutOfRange": False,
            "WasEnabled": False,
            "LastScan": 0,
            "LastHeartbeat": 0,
        }
        execute_grafcet(read_grafcet(grafcet), scenarios, read_inputs_us, expect, OUTPUTS,
                        initial_state=initial,
                        helpers_factory=lambda _state, _sample: grafcet_helpers)
        print(f"GRAFCET: stable situations match {count} scans")

    check_probe(args.dendri.resolve(), args.plc)
    print("Probe: 1-based array bounds and literal initializer boundary verified")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
