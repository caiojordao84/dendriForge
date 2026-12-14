#!/usr/bin/env python3
"""Check all ST-002 views against the checked-in encoder trace."""

import argparse
import ctypes
from functools import reduce
import operator
from pathlib import Path
import re
from struct import pack
import subprocess
from tempfile import TemporaryDirectory
from st_common import (ROOT, add_common_args, compose_or_verify, stitch_fragments, run,
                       trace_scenarios, stdlib_flags, validate_diagrams, roundtrip,
                       compile_native, read_fbd, read_fbd_helpers, read_cfc,
                       read_grafcet, execute_network, execute_grafcet)

CASE = ROOT / "docs/scripts/st/ST-002"
HELPERS = ("limit-position", "step-position", "step-status", "frame-octet")
INPUTS = {"ChannelA": "a", "ChannelB": "b", "LoadPosition": "load", "Preset": "preset", "Publish": "publish"}
OCTETS = tuple(f"Tx{i}" for i in range(6))
OUTPUTS = ("Position", "Status", "FrameReady", *OCTETS)
FC_SIGNATURES = {
    "LimitPosition": (("Candidate", ctypes.c_int32),),
    "StepPosition": (("Current", ctypes.c_int32), ("Reverse", ctypes.c_bool)),
    "StepStatus": (("Current", ctypes.c_int32), ("Reverse", ctypes.c_bool), ("Rebase", ctypes.c_bool)),
    "FrameOctet": (("SamplePosition", ctypes.c_int32), ("SampleStatus", ctypes.c_uint16), ("Slot", ctypes.c_int16)),
}
FC_RETURNS = {
    "LimitPosition": ctypes.c_int32,
    "StepPosition": ctypes.c_int32,
    "StepStatus": ctypes.c_uint16,
    "FrameOctet": ctypes.c_uint8,
}
# DendriForge uses BIT_XOR for bit strings. The native harness binds that spelling to IEC XOR.
NATIVE_BIT_XOR = """\
FUNCTION BIT_XOR : BYTE
VAR_INPUT
    Left : BYTE;
    Right : BYTE;
END_VAR
    BIT_XOR := Left XOR Right;
END_FUNCTION
"""
DRIVER = r"""
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>

extern uint8_t ChannelA, ChannelB, LoadPosition, Publish, FrameReady;
extern int32_t Preset, Position;
extern uint16_t Status;
extern uint8_t Tx0, Tx1, Tx2, Tx3, Tx4, Tx5;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    unsigned a, b, load, publish;
    int fields;
    while ((fields = scanf("%u %u %u %" SCNd32 " %u", &a, &b, &load, &Preset, &publish)) == 5) {
        ChannelA = a != 0;
        ChannelB = b != 0;
        LoadPosition = load != 0;
        Publish = publish != 0;
        OB_MAIN(OB_MAIN_instance);
        printf("%" PRId32 ",%u,%u,%02X,%02X,%02X,%02X,%02X,%02X\n",
               Position, (unsigned)Status, (unsigned)FrameReady,
               (unsigned)Tx0, (unsigned)Tx1, (unsigned)Tx2,
               (unsigned)Tx3, (unsigned)Tx4, (unsigned)Tx5);
    }
    return fields == EOF ? 0 : 1;
}
"""


def decode(text):
    if text in ("TRUE", "FALSE"):
        return text == "TRUE"
    text = re.sub(r"^(?:BYTE|WORD|INT|UINT|DINT)#", "", text).replace("_", "")
    if "#" in text:
        base, digits = text.split("#", 1)
        return int(digits, int(base))
    return int(text)


def read_inputs(row):
    return {name: int(row[column]) for name, column in INPUTS.items()}


def expect(label, row, outputs):
    wanted = tuple(int(row[key]) for key in ("position", "status", "ready")) + tuple(
        int(row[key.lower()], 16) for key in OCTETS
    )
    if outputs != wanted:
        raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: expected {wanted}, got {outputs}")


def check_wire_protocol(scenarios):
    for _, rows in scenarios:
        expected = bytes(6)
        for row in rows:
            if row["publish"] == "1":
                fields = pack(">HhB", 0xAA55, int(row["position"]), int(row["status"]))
                expected = fields + bytes((reduce(operator.xor, fields),))
            actual = bytes(int(row[name.lower()], 16) for name in OCTETS)
            if actual != expected:
                raise ValueError(f"Trace does not encode the six-byte protocol: {row}")


def load_functions(plc, directory, source, includes, library_dir):
    sourcefile = directory / "helpers.st"
    sourcefile.write_text(source, encoding="utf-8")
    binding = directory / "bit_xor.st"
    binding.write_text(NATIVE_BIT_XOR, encoding="utf-8")
    shared = directory / "helpers.so"
    run([plc, *includes, "--shared", "-L", library_dir, "-l:libiec61131std.a", "-o", shared, sourcefile, binding])
    image = ctypes.CDLL(str(shared))
    functions = {}
    for name, signature in FC_SIGNATURES.items():
        native = getattr(image, name)
        native.argtypes = tuple(typ for _, typ in signature)
        native.restype = FC_RETURNS[name]
        functions[name] = native
    return functions



def check_native(plc, cc, directory, includes, library_dir, scenarios):
    binding = directory / "bit_xor.st"
    binding.write_text(NATIVE_BIT_XOR, encoding="utf-8")
    program = compile_native(plc, cc, [CASE / "st/encoder.st", binding], DRIVER,
                             directory, "encoder", includes, library_dir / "libiec61131std.a")
    for _, rows in scenarios:
        samples = "\n".join(" ".join(row[key] for key in INPUTS.values()) for row in rows)
        lines = run([program], samples + "\n").splitlines()
        for row, output in zip(rows, lines, strict=True):
            fields = output.split(",")
            values = tuple(map(int, fields[:3])) + tuple(int(field, 16) for field in fields[3:])
            expect("RuSTy ST", row, values)


def grafcet_helpers(state, sample, library):
    def sample_edge():
        if not sample["LoadPosition"]:
            state["Status"] = library["StepStatus"](state["Position"], sample["ChannelB"], False)
            state["Position"] = library["StepPosition"](state["Position"], sample["ChannelB"])
    def preset_and_transmit():
        if sample["LoadPosition"]:
            state["Status"] = library["StepStatus"](state["Position"], sample["ChannelB"], True)
            state["Position"] = library["LimitPosition"](sample["Preset"])
        if sample["Publish"]:
            state.update({name: library["FrameOctet"](state["Position"], state["Status"], i)
                          for i, name in enumerate(OCTETS)})
        state["FrameReady"] = sample["Publish"]
    return {"SampleEdge": sample_edge, "PresetAndTransmit": preset_and_transmit}


def main():
    args = add_common_args(argparse.ArgumentParser(description=__doc__)).parse_args()
    source = compose_or_verify(CASE, (*HELPERS, "encoder"), CASE / "st/encoder.st", args.compose)
    if args.compose:
        return
    includes, lib = stdlib_flags(args)
    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)
    check_wire_protocol(scenarios)
    fbd, cfc, grafcet = (CASE / "fbd/encoder.xml", CASE / "cfc/encoder.drawio",
                          CASE / "grafcet/encoder.drawio")
    validate_diagrams(args, fbd, cfc, grafcet)
    for view, path in (("st", source), ("ladder", CASE / "ld/encoder.ladder"),
                       ("sfc", CASE / "sfc/encoder.sfc")):
        print(roundtrip(args.dendri.resolve(), view, path), flush=True)
    signatures = {name: tuple(port for port, _ in sig) for name, sig in FC_SIGNATURES.items()}
    with TemporaryDirectory(prefix="st-002-") as temporary:
        directory = Path(temporary)
        check_native(args.plc, args.cc, directory, includes, lib, scenarios)
        print(f"ST: RuSTy native output matches {count} scans")
        work = directory / "fbd"
        work.mkdir()
        embedded = load_functions(args.plc, work, "".join(read_fbd_helpers(fbd)), includes, lib)
        execute_network("FBD", read_fbd(fbd, decode), scenarios, read_inputs, expect,
                        OUTPUTS, decode, functions=embedded, signatures=signatures)
        print(f"FBD: PLCopen connections and embedded FCs match {count} scans")
        work = directory / "cfc"
        work.mkdir()
        helpers = load_functions(args.plc, work, stitch_fragments(CASE, HELPERS).decode(), includes, lib)
        execute_network("CFC", read_cfc(cfc, decode), scenarios, read_inputs, expect,
                        OUTPUTS, decode, functions=helpers, signatures=signatures)
        print(f"CFC: editable model matches {count} scans")
        initial = {"Position": 0, "Status": 0, "FrameReady": False, **{name: 0 for name in OCTETS}}
        execute_grafcet(read_grafcet(grafcet), scenarios, read_inputs, expect, OUTPUTS,
                        initial_state=initial, helpers_factory=lambda state, sample: grafcet_helpers(state, sample, helpers))
        print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
