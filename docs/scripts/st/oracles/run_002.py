#!/usr/bin/env python3
"""Check all ST-002 views against the checked-in encoder trace."""

import argparse
import csv
import ctypes
from functools import reduce
from itertools import groupby
import operator
import platform
from pathlib import Path
import re
from struct import pack
import subprocess
from tempfile import TemporaryDirectory
import xml.etree.ElementTree as ET

from run_001 import OPERATIONS, PIN_NAMES, ROOT, TC6, diagram_nodes, read_cfc, read_fbd, run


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


def verify_network(label, model, scenarios, library):
    reads, operations, writes, initial = model
    methods = OPERATIONS | library
    signatures = PIN_NAMES | {name: tuple(port for port, _ in sig) for name, sig in FC_SIGNATURES.items()}
    for _, rows in scenarios:
        state = initial.copy()
        for row in rows:
            sample = state | read_inputs(row)
            values = {key: sample[var] if var in sample else decode(var) for key, var in reads.items()}
            for _, key, operator_name, wires in operations:
                expected_pins = signatures.get(operator_name, tuple(f"IN{i+1}" for i in range(len(wires))))
                if set(wires) != set(expected_pins):
                    raise ValueError(f"{label}: invalid pins on {key}: {wires}")
                values[key] = methods[operator_name](*(values[wires[pin]] for pin in expected_pins))
            state.update({var: values[source] for _, var, source in writes})
            expect(label, row, tuple(state[name] for name in OUTPUTS))


def read_fbd_helpers(path):
    for pou in ET.parse(path).findall(".//p:pou[@pouType='function']", TC6):
        name = pou.get("name")
        typ, = pou.find("p:interface/p:returnType", TC6)
        yield f"FUNCTION {name} : {typ.tag.rsplit('}', 1)[1]}\n"
        for section in pou.find("p:interface", TC6):
            if section.tag.endswith("returnType"):
                continue
            if section.tag.endswith("inputVars"):
                yield "VAR_INPUT\n"
            else:
                yield "VAR CONSTANT\n" if section.get("constant") == "true" else "VAR\n"
            for variable in section:
                var_type, = variable.find("p:type", TC6)
                init = variable.find("p:initialValue/p:simpleValue", TC6)
                suffix = "" if init is None else f" := {init.get('value')}"
                yield f"    {variable.get('name')} : {var_type.tag.rsplit('}', 1)[1]}{suffix};\n"
            yield "END_VAR\n"
        body = pou.find("p:body/p:ST", TC6)
        yield "".join(body.itertext()).strip() + "\nEND_FUNCTION\n\n"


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


def verify_grafcet(scenarios, library):
    nodes = diagram_nodes(CASE / "grafcet/encoder.drawio")
    by_id = {node.get("id"): node for node in nodes}
    initial, = (node.get("id") for node in nodes if node.get("initial") == "1")
    actions, edges = {}, []
    for node in nodes:
        kind = node.get("kind")
        if kind in ("sequence", "actionLink"):
            cell = node.find("mxCell")
            source, target = cell.get("source"), cell.get("target")
            if kind == "sequence":
                edges.append((source, target))
            else:
                actions[source] = by_id[target]
    transitions = []
    for item in nodes:
        if item.get("kind") == "transition":
            key = item.get("id")
            source, = (src for src, dst in edges if dst == key)
            target, = (dst for src, dst in edges if src == key)
            transitions.append((source, int(item.get("channelA")), target))

    for _, rows in scenarios:
        step, position, status, frame = initial, 0, 0, (0,) * 6
        for row in rows:
            sample = read_inputs(row)
            load, reverse = sample["LoadPosition"], sample["ChannelB"]
            visited = {step}
            while True:
                ready = [dst for src, a, dst in transitions if src == step and a == sample["ChannelA"]]
                if not ready:
                    break
                if len(ready) != 1 or ready[0] in visited:
                    raise ValueError(f"GRAFCET has no unique stable situation: {row}")
                step, = ready
                visited.add(step)
                action = actions[step].get("onEntry")
                if action == "SampleEdge" and not load:
                    status = library["StepStatus"](position, reverse, False)
                    position = library["StepPosition"](position, reverse)
                elif action not in ("", "SampleEdge"):
                    raise ValueError(f"GRAFCET unknown entry action {action}")
            if actions[step].get("scan") != "PresetAndTransmit":
                raise ValueError(f"GRAFCET missing scan action on {step}")
            if load:
                status = library["StepStatus"](position, reverse, True)
                position = library["LimitPosition"](sample["Preset"])
            if sample["Publish"]:
                frame = tuple(library["FrameOctet"](position, status, i) for i in range(6))
            expect("GRAFCET", row, (position, status, sample["Publish"], *frame))


def check_native(plc, cc, directory, includes, library_dir, scenarios):
    obj = directory / "encoder.o"
    binding = directory / "bit_xor.st"
    binding.write_text(NATIVE_BIT_XOR, encoding="utf-8")
    run([plc, *includes, "-c", "-o", obj, CASE / "st/encoder.st", binding])
    driver = directory / "driver.c"
    driver.write_text(DRIVER, encoding="utf-8")
    program = directory / "encoder"
    run([cc, "-no-pie", "-o", program, driver, obj, library_dir / "libiec61131std.a", "-lm"])
    for _, rows in scenarios:
        samples = "\n".join(" ".join(row[key] for key in INPUTS.values()) for row in rows)
        lines = run([program], samples + "\n").splitlines()
        for row, output in zip(rows, lines, strict=True):
            fields = output.split(",")
            values = tuple(map(int, fields[:3])) + tuple(int(field, 16) for field in fields[3:])
            expect("RuSTy ST", row, values)


def stitch(names):
    return "\n".join(
        "".join((CASE / f"st/{name}.{part}.st.inc").read_text(encoding="utf-8") for part in ("decl", "body"))
        for name in names
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--plc", default="plc", help="RuSTy compiler")
    parser.add_argument("--cc", default="cc", help="C linker for the native ST oracle")
    parser.add_argument("--dendri", type=Path, default=ROOT / "target/debug/dendri")
    parser.add_argument("--stdlib", type=Path, default=Path.home() / ".local/share/rusty-stdlib/stdlib")
    parser.add_argument("--stdlib-lib", type=Path, help="Override the directory of the RuSTy libraries")
    parser.add_argument("--tc6-schema", type=Path, help="PLCopen TC6 2.01 schema for xmllint")
    parser.add_argument("--drawio-schema", type=Path, help="draw.io mxfile schema for xmllint")
    parser.add_argument("--compose", action="store_true", help="Compose the checked-in ST source and exit")
    args = parser.parse_args()
    source = CASE / "st/encoder.st"
    composed = stitch((*HELPERS, "encoder"))
    if args.compose:
        source.write_text(composed, encoding="utf-8")
        return
    if source.read_text(encoding="utf-8") != composed:
        raise ValueError("Recompose encoder.st with --compose")

    stdlib = args.stdlib.resolve()
    lib = args.stdlib_lib.resolve() if args.stdlib_lib else stdlib / f"{platform.machine()}-linux-gnu/lib"
    includes = [part for name in ("num_conversion", "bit_num_conversion", "bit_conversion") for part in ("-i", stdlib / f"include/{name}.st")]
    for item in includes[1::2] + [lib / "libiec61131std.a"]:
        if not item.is_file():
            raise ValueError(f"Missing RuSTy stdlib component: {item}")
    with (CASE / "trace.csv").open(newline="", encoding="utf-8") as file:
        scenarios = [(key, list(rows)) for key, rows in groupby(csv.DictReader(file), key=lambda row: row["scenario"])]
    count = sum(len(rows) for _, rows in scenarios)
    if not count:
        raise ValueError("The reference trace contains no scans")
    check_wire_protocol(scenarios)

    fbd = CASE / "fbd/encoder.xml"
    cfc = CASE / "cfc/encoder.drawio"
    grafcet = CASE / "grafcet/encoder.drawio"
    if args.tc6_schema:
        run(["xmllint", "--noout", "--schema", args.tc6_schema.resolve(), fbd])
    if args.drawio_schema:
        run(["xmllint", "--noout", "--schema", args.drawio_schema.resolve(), cfc, grafcet])
    for view, path in (("st", source), ("ladder", CASE / "ld/encoder.ladder"), ("sfc", CASE / "sfc/encoder.sfc")):
        print(run([args.dendri.resolve(), "roundtrip", "--lang", view, path]).strip(), flush=True)

    with TemporaryDirectory(prefix="st-002-") as directory:
        directory = Path(directory)
        check_native(args.plc, args.cc, directory, includes, lib, scenarios)
        print(f"ST: RuSTy native output matches {count} scans")
        work = directory / "fbd"
        work.mkdir()
        embedded = load_functions(args.plc, work, "".join(read_fbd_helpers(fbd)), includes, lib)
        verify_network("FBD", read_fbd(fbd, decode), scenarios, embedded)
        print(f"FBD: PLCopen connections and embedded FCs match {count} scans")
        work = directory / "cfc"
        work.mkdir()
        helpers = load_functions(args.plc, work, stitch(HELPERS), includes, lib)
        verify_network("CFC", read_cfc(cfc, decode), scenarios, helpers)
        print(f"CFC: editable model matches {count} scans")
        verify_grafcet(scenarios, helpers)
        print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
