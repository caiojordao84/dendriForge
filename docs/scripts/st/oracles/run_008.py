#!/usr/bin/env python3
"""Verify ST-008 8x8 SPI LED matrix bay panel views and ROL/ROR boundary probe against trace.csv."""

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

CASE = ROOT / "docs/scripts/st/ST-008"
OUTPUTS = (
    "SpiValid",
    "ActiveDigit",
    "RowIndex",
    "TxAddr",
    "TxMask",
    "SpiWord",
    "InvalidDigit",
    "FrameCount",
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
"""

FC_SIGNATURES = {
    "PackRow": (("HiNib", ctypes.c_uint8), ("LoNib", ctypes.c_uint8)),
    "RotLeft8": (("Val", ctypes.c_uint8),),
    "RotRight8": (("Val", ctypes.c_uint8),),
    "ApplyRotate": (("Val", ctypes.c_uint8), ("Mode", ctypes.c_int32)),
    "PackSpiWord": (("Addr", ctypes.c_uint8), ("Mask", ctypes.c_uint8)),
    "ExtractTxAddr": (("WordVal", ctypes.c_uint16),),
    "ExtractTxMask": (("WordVal", ctypes.c_uint16),),
    "IsValidDigit": (("Candidate", ctypes.c_int32),),
    "NextPendingDigit": (("Candidate", ctypes.c_int32), ("PrevPending", ctypes.c_int32)),
    "SelectDint": (("Gate", ctypes.c_bool), ("WhenFalse", ctypes.c_int32), ("WhenTrue", ctypes.c_int32)),
    "AdvanceNextRow": (("RowIdx", ctypes.c_int32),),
    "CalcFrameCount": (("RowIdx", ctypes.c_int32), ("PrevFrames", ctypes.c_int32)),
    "GlyphRow": (("DigitIdx", ctypes.c_int32), ("RowPos", ctypes.c_int32)),
    "ShouldEmitRow": (
        ("En", ctypes.c_bool),
        ("WasEn", ctypes.c_bool),
        ("NowTime", ctypes.c_int64),
        ("PrevRowTime", ctypes.c_int64),
    ),
    "CalcRowToEmit": (("WasEn", ctypes.c_bool), ("PrevNextRow", ctypes.c_int32)),
    "NextActiveDigit": (
        ("En", ctypes.c_bool),
        ("Emit", ctypes.c_bool),
        ("RowToEmit", ctypes.c_int32),
        ("Pending", ctypes.c_int32),
        ("PrevActive", ctypes.c_int32),
    ),
    "NextRowIndex": (
        ("En", ctypes.c_bool),
        ("Emit", ctypes.c_bool),
        ("RowToEmit", ctypes.c_int32),
        ("PrevRow", ctypes.c_int32),
    ),
    "NextSpiWord": (
        ("En", ctypes.c_bool),
        ("Emit", ctypes.c_bool),
        ("PrevWord", ctypes.c_uint16),
        ("ActiveDig", ctypes.c_int32),
        ("RowToEmit", ctypes.c_int32),
        ("Mode", ctypes.c_int32),
    ),
    "NextLastRowTime": (
        ("En", ctypes.c_bool),
        ("Emit", ctypes.c_bool),
        ("NowTime", ctypes.c_int64),
        ("PrevTime", ctypes.c_int64),
    ),
    "NextFrameCount": (
        ("En", ctypes.c_bool),
        ("Emit", ctypes.c_bool),
        ("RowToEmit", ctypes.c_int32),
        ("PrevFrames", ctypes.c_int32),
    ),
    "NextRowCursor": (
        ("En", ctypes.c_bool),
        ("Emit", ctypes.c_bool),
        ("RowToEmit", ctypes.c_int32),
        ("PrevNext", ctypes.c_int32),
    ),
}
FC_RETURNS = {
    "PackRow": ctypes.c_uint8,
    "RotLeft8": ctypes.c_uint8,
    "RotRight8": ctypes.c_uint8,
    "ApplyRotate": ctypes.c_uint8,
    "PackSpiWord": ctypes.c_uint16,
    "ExtractTxAddr": ctypes.c_uint8,
    "ExtractTxMask": ctypes.c_uint8,
    "IsValidDigit": ctypes.c_bool,
    "NextPendingDigit": ctypes.c_int32,
    "SelectDint": ctypes.c_int32,
    "AdvanceNextRow": ctypes.c_int32,
    "CalcFrameCount": ctypes.c_int32,
    "GlyphRow": ctypes.c_uint8,
    "ShouldEmitRow": ctypes.c_bool,
    "CalcRowToEmit": ctypes.c_int32,
    "NextActiveDigit": ctypes.c_int32,
    "NextRowIndex": ctypes.c_int32,
    "NextSpiWord": ctypes.c_uint16,
    "NextLastRowTime": ctypes.c_int64,
    "NextFrameCount": ctypes.c_int32,
    "NextRowCursor": ctypes.c_int32,
}

DRIVER = r"""
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>

extern uint8_t Enable, SpiValid, TxAddr, TxMask, InvalidDigit;
extern int32_t RequestedDigit, RotateMode, ActiveDigit, RowIndex, FrameCount;
extern uint16_t SpiWord;
extern int64_t Now;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    int64_t now_us;
    unsigned en;
    int32_t req, mode;
    int fields;
    while ((fields = scanf("%" SCNd64 " %u %d %d", &now_us, &en, &req, &mode)) == 4) {
        Now = now_us * 1000LL;
        Enable = en != 0;
        RequestedDigit = req;
        RotateMode = mode;
        OB_MAIN(OB_MAIN_instance);
        printf("%u,%d,%d,%02X,%02X,%04X,%u,%d\n",
               (unsigned)SpiValid, ActiveDigit, RowIndex,
               (unsigned)TxAddr, (unsigned)TxMask, (unsigned)SpiWord,
               (unsigned)InvalidDigit, FrameCount);
    }
    return fields == EOF ? 0 : 1;
}
"""


def decode(text):
    if text in ("TRUE", "FALSE"):
        return text == "TRUE"
    if text.startswith("T#"):
        return 0
    text = re.sub(r"^(?:BYTE|WORD|DINT)#", "", text).replace("_", "")
    if "#" in text:
        base, digits = text.split("#", 1)
        return int(digits, int(base))
    return int(text)


def read_inputs_ns(row):
    return {
        "Now": int(row["now_us"]) * 1000,
        "Enable": row["enable"] == "1",
        "RequestedDigit": int(row["requested_digit"]),
        "RotateMode": int(row["rotate_mode"]),
    }


def read_inputs_us(row):
    return {
        "Now": int(row["now_us"]),
        "Enable": row["enable"] == "1",
        "RequestedDigit": int(row["requested_digit"]),
        "RotateMode": int(row["rotate_mode"]),
    }


def expect(label, row, outputs):
    spi_valid, active, row_idx, tx_addr, tx_mask, spi_word, invalid, fcount = outputs
    got = (
        int(bool(spi_valid)),
        int(active),
        int(row_idx),
        int(tx_addr),
        int(tx_mask),
        int(spi_word),
        int(bool(invalid)),
        int(fcount),
    )
    wanted = (
        int(row["spi_valid"]),
        int(row["active_digit"]),
        int(row["row_index"]),
        int(row["tx_addr"], 16),
        int(row["tx_mask"], 16),
        int(row["spi_word"], 16),
        int(row["invalid_digit"]),
        int(row["frame_count"]),
    )
    if got != wanted:
        raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: expected {wanted}, got {got}")
    if got[0] == 1:
        if got[5] != ((got[3] << 8) | got[4]):
            raise ValueError(f"{label}: SpiWord 0x{got[5]:04X} != ({got[3]:02X} << 8) | {got[4]:02X}")
        if got[3] != got[2] + 1:
            raise ValueError(f"{label}: TxAddr 0x{got[3]:02X} != RowIndex + 1 ({got[2] + 1})")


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
    program = compile_native(plc, cc, [st_path, bits], DRIVER, directory, f"matrix_{label}",
                             includes, lib / "libiec61131std.a")
    for _, rows in scenarios:
        samples = "\n".join(
            f"{r['now_us']} {r['enable']} {r['requested_digit']} {r['rotate_mode']}"
            for r in rows
        ) + "\n"
        lines = run([program], samples).splitlines()
        for row, line in zip(rows, lines, strict=True):
            parts = line.split(",")
            vals = (
                int(parts[0]),
                int(parts[1]),
                int(parts[2]),
                int(parts[3], 16),
                int(parts[4], 16),
                int(parts[5], 16),
                int(parts[6]),
                int(parts[7]),
            )
            expect(label, row, vals)


def check_probe(dendri, plc, stdlib):
    probe = CASE / "st/probe_rol_ror.st"
    r1 = subprocess.run([str(dendri), "roundtrip", "--lang", "st", str(probe)],
                        cwd=ROOT, capture_output=True, text=True)
    if r1.returncode == 0 or "ERR_UNRESOLVED_FUNCTION" not in (r1.stdout + r1.stderr):
        raise ValueError(f"Expected ERR_UNRESOLVED_FUNCTION on ROL/ROR probe, got rc={r1.returncode}: {r1.stderr}")
    run([plc, "--check", "-i", stdlib / "include/bit_shift_functions.st", str(probe)])


def main():
    args = add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    source = compose_or_verify(CASE, ("led-matrix",), CASE / "st/led-matrix.st", args.compose)
    if args.compose:
        return
    includes, lib = stdlib_flags(args)
    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)

    fbd = CASE / "fbd/led-matrix.xml"
    cfc = CASE / "cfc/led-matrix.drawio"
    grafcet = CASE / "grafcet/led-matrix.drawio"
    validate_diagrams(args, fbd, cfc, grafcet)

    for view, path in (("st", source), ("ladder", CASE / "ld/led-matrix.ladder"),
                       ("sfc", CASE / "sfc/led-matrix.sfc")):
        print(roundtrip(args.dendri.resolve(), view, path), flush=True)

    ld_st_text = translate(args.dendri.resolve(), "ladder", "st", CASE / "ld/led-matrix.ladder")
    signatures = {name: tuple(port for port, _ in sig) for name, sig in FC_SIGNATURES.items()}

    with TemporaryDirectory(prefix="st-008-") as temporary:
        directory = Path(temporary)
        ld_st = directory / "ld_as_st.st"
        ld_st.write_text(ld_st_text, encoding="utf-8")
        print(roundtrip(args.dendri.resolve(), "st", ld_st), flush=True)

        check_native(args.plc, args.cc, source, directory, "st", includes, lib, scenarios)
        print(f"ST: RuSTy native output matches {count} scans")

        fbd_work = directory / "fbd"
        fbd_work.mkdir()
        helpers = load_functions(args.plc, fbd_work, "".join(read_fbd_helpers(fbd)), includes, lib)
        if helpers["RotLeft8"](0x81) != 0x03 or helpers["RotRight8"](0x81) != 0xC0:
            raise ValueError("8-bit circular rotation helper wraparound check failed")
        execute_network("FBD", read_fbd(fbd, decode), scenarios, read_inputs_ns, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"FBD: PLCopen connections and embedded FCs match {count} scans")

        execute_network("CFC", read_cfc(cfc, decode), scenarios, read_inputs_ns, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"CFC: editable model matches {count} scans")

        initial = {
            "SpiValid": False,
            "ActiveDigit": 9,
            "RowIndex": 0,
            "TxAddr": 0,
            "TxMask": 0,
            "SpiWord": 0,
            "InvalidDigit": False,
            "FrameCount": 0,
            "WasEnabled": False,
            "PendingDigit": 9,
            "NextRow": 0,
            "LastRowTime": 0,
        }
        execute_grafcet(read_grafcet(grafcet), scenarios, read_inputs_us, expect, OUTPUTS,
                        initial_state=initial,
                        helpers_factory=lambda _state, _sample: helpers)
        print(f"GRAFCET: stable situations match {count} scans")

    check_probe(args.dendri.resolve(), args.plc, args.stdlib.resolve())
    print("Probe: ROL/ROR boundary verified")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
