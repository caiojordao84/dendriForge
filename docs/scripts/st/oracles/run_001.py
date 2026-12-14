#!/usr/bin/env python3
"""Verify the ST-001 source and executable diagrams against the checked-in trace."""

import argparse
import csv
from itertools import groupby
import operator
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
import xml.etree.ElementTree as ET


CASE = Path(__file__).resolve().parents[1] / "ST-001"
ROOT = CASE.parents[3]
TC6 = {"p": "http://www.plcopen.org/xml/tc6_0201"}
INPUT_COLUMNS = {
    "Now": "now_us",
    "AlarmRequest": "alarm_request",
    "ActiveHigh": "active_high",
    "OnTime": "on_us",
    "OffTime": "off_us",
}
OUTPUTS = ("LampOn", "LampLevel")
PIN_NAMES = {
    "GT": ("IN1", "IN2"),
    "GE": ("IN1", "IN2"),
    "SUB_TIME": ("IN1", "IN2"),
    "NOT": ("IN",),
    "SEL": ("G", "IN0", "IN1"),
}
OPERATIONS = {
    "GT": operator.gt,
    "GE": operator.ge,
    "EQ": operator.eq,
    "SUB_TIME": operator.sub,
    "NOT": operator.not_,
    "SEL": lambda gate, a, b: b if gate else a,
    "AND": lambda *pins: all(pins),
    "OR": lambda *pins: any(pins),
    "XOR": operator.xor,
}

DRIVER = r"""
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>

extern uint8_t AlarmRequest, ActiveHigh, LampOn, LampLevel;
extern int64_t Now, OnTime, OffTime;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    unsigned request, active_high;
    int64_t now_us, on_us, off_us;
    int fields;

    while ((fields = scanf("%" SCNd64 " %u %u %" SCNd64 " %" SCNd64,
                           &now_us, &request, &active_high, &on_us, &off_us)) == 5) {
        Now = now_us * 1000;
        OnTime = on_us * 1000;
        OffTime = off_us * 1000;
        AlarmRequest = request != 0;
        ActiveHigh = active_high != 0;
        OB_MAIN(OB_MAIN_instance);
        printf("%u,%u\n", (unsigned)LampOn, (unsigned)LampLevel);
    }

    return fields == EOF ? 0 : 1;
}
"""


def run(args, input_text=None):
    return subprocess.run(
        args, cwd=ROOT, input=input_text, text=True, capture_output=True,
        check=True, timeout=30,
    ).stdout


def literal(text):
    if text in ("TRUE", "FALSE"):
        return text == "TRUE"
    match = re.fullmatch(r"T#(-?[0-9]+)(us|ms|s)", text)
    if not match:
        raise ValueError(f"Unknown literal: {text}")
    magnitude, unit = match.groups()
    return int(magnitude) * {"us": 1, "ms": 1000, "s": 1000000}[unit]


def input_values(row):
    return {
        name: (row[column] == "1" if name in ("AlarmRequest", "ActiveHigh") else int(row[column]))
        for name, column in INPUT_COLUMNS.items()
    }


def expect(label, row, outputs):
    wanted = tuple(row[key] == "1" for key in ("lamp_on", "lamp_level"))
    if outputs != wanted:
        raise ValueError(
            f"{label}: {row['scenario']}/{row['now_us']} us: "
            f"expected {wanted}, got {outputs}"
        )


def execute_network(label, reads, operations, writes, initial, scenarios):
    for _, rows in scenarios:
        state = initial.copy()
        for row in rows:
            inputs = state | input_values(row)
            values = {
                node: inputs[var] if var in inputs else literal(var)
                for node, var in reads.items()
            }
            for _, node, kind, wires in operations:
                names = PIN_NAMES.get(kind, tuple(f"IN{i + 1}" for i in range(len(wires))))
                if set(names) != set(wires):
                    raise ValueError(f"{label}: invalid pins on {node}: {wires}")
                values[node] = OPERATIONS[kind](*(values[wires[pin]] for pin in names))
            state.update({var: values[source] for _, var, source in writes})
            expect(label, row, tuple(state[name] for name in OUTPUTS))


def read_fbd(path, decode):
    root = ET.parse(path)
    pou, = (pou for pou in root.findall(".//p:pou", TC6) if pou.find("p:body/p:FBD", TC6) is not None)
    nodes = pou.findall("p:body/p:FBD/*", TC6)
    initial = {
        var.get("name"): decode(var.find("p:initialValue/p:simpleValue", TC6).get("value"))
        for var in pou.findall("p:interface/p:localVars/p:variable", TC6)
    }
    reads, operations, writes = {}, [], []
    for node in nodes:
        kind = node.tag.removeprefix("{" + TC6["p"] + "}")
        key = node.get("localId")
        order = int(node.get("executionOrderId"))
        if kind == "inVariable":
            reads[key] = node.findtext("p:expression", namespaces=TC6)
        elif kind == "outVariable":
            var = node.findtext("p:expression", namespaces=TC6)
            wire = node.find("p:connectionPointIn/p:connection", TC6)
            writes.append((order, var, wire.get("refLocalId")))
        elif kind == "block":
            wires = {
                port.get("formalParameter"): port.find(
                    "p:connectionPointIn/p:connection", TC6
                ).get("refLocalId")
                for port in node.findall("p:inputVariables/p:variable", TC6)
            }
            operations.append((order, key, node.get("typeName"), wires))
        else:
            raise ValueError(f"Unexpected FBD element {kind}")
    if max(op[0] for op in operations) >= min(write[0] for write in writes):
        raise ValueError("FBD state writes must follow the function blocks")
    return reads, sorted(operations), sorted(writes), initial


def check_fbd(scenarios):
    execute_network("FBD", *read_fbd(CASE / "fbd/andon.xml", literal), scenarios)


def diagram_nodes(path):
    return ET.parse(path).findall("diagram/mxGraphModel/root/object")


def read_cfc(path, decode):
    nodes = diagram_nodes(path)
    by_id = {node.get("id"): node for node in nodes}
    reads, operations, writes = {}, [], []
    initial, feedback, wires = {}, set(), {}
    for node in nodes:
        kind, key = node.get("kind"), node.get("id")
        if kind == "source":
            var = node.get("variable")
            reads[key] = var
            initial[var] = decode(node.get("initial"))
        elif kind in ("wire", "feedback"):
            cell = node.find("mxCell")
            source, target = cell.get("source"), cell.get("target")
            if kind == "feedback":
                var = by_id[source].get("variable")
                if by_id[source].get("kind") != "sink" or by_id[target].get("kind") != "source":
                    raise ValueError(f"Feedback {key} must link a state write to its read")
                if var != by_id[target].get("variable"):
                    raise ValueError(f"Feedback {key} connects different variables")
                feedback.add(var)
            else:
                port = node.get("port")
                if port in wires.setdefault(target, {}):
                    raise ValueError(f"Multiple drivers on {target}.{port}")
                wires[target][port] = source
    for node in nodes:
        kind, key = node.get("kind"), node.get("id")
        if kind == "block":
            operations.append((int(node.get("order")), key, node.get("operator"), wires[key]))
        elif kind == "sink":
            writes.append((int(node.get("order")), node.get("variable"), wires[key]["IN"]))
    if feedback != set(reads.values()) & {var for _, var, _ in writes}:
        raise ValueError("CFC feedback does not match the state read on the next scan")
    if max(op[0] for op in operations) >= min(write[0] for write in writes):
        raise ValueError("CFC state writes must follow the function blocks")
    return reads, sorted(operations), sorted(writes), initial


def check_cfc(scenarios):
    execute_network("CFC", *read_cfc(CASE / "cfc/andon.drawio", literal), scenarios)


def check_grafcet(scenarios):
    nodes = diagram_nodes(CASE / "grafcet/andon.drawio")
    by_id = {node.get("id"): node for node in nodes}
    initial, = (node.get("id") for node in nodes if node.get("initial") == "1")
    actions = {}
    edges = []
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
    for node in nodes:
        if node.get("kind") == "transition":
            key = node.get("id")
            source, = (fst for fst, snd in edges if snd == key)
            target, = (snd for fst, snd in edges if fst == key)
            transitions.append((source, target, node.get("request"), node.get("elapsed")))

    for _, rows in scenarios:
        step, phase_start = initial, 0
        for row in rows:
            inputs = input_values(row)
            ready = inputs["AlarmRequest"] and min(inputs["OnTime"], inputs["OffTime"]) > 0
            now = inputs["Now"]
            visited = {step}
            while True:
                enabled = [
                    target for source, target, request, elapsed in transitions
                    if source == step and {"ready": ready, "stopped": not ready}[request]
                    and (not elapsed or now - phase_start >= inputs[elapsed])
                ]
                if not enabled:
                    break
                if len(enabled) != 1 or enabled[0] in visited:
                    raise ValueError(f"GRAFCET cannot reach a unique stable situation: {row}")
                step, = enabled
                visited.add(step)
                if actions[step].get("stamp") == "1":
                    phase_start = now
            lamp = actions[step].get("lamp") == "1"
            expect("GRAFCET", row, (lamp, lamp == inputs["ActiveHigh"]))


def check_native(plc, cc, source, directory, scenarios, label):
    program = directory / "andon.o"
    driver = directory / "driver.c"
    executable = directory / "andon"
    driver.write_text(DRIVER, encoding="utf-8")
    run([plc, "-c", "-o", program, source])
    run([cc, "-o", executable, driver, program, "-lm"])
    for _, rows in scenarios:
        samples = "\n".join(
            " ".join(row[key] for key in INPUT_COLUMNS.values()) for row in rows
        )
        lines = run([executable], samples + "\n").splitlines()
        for row, output in zip(rows, lines, strict=True):
            expect(label, row, tuple(value == "1" for value in output.split(",")))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--plc", default="plc", help="RuSTy compiler")
    parser.add_argument("--cc", default="cc", help="C linker for the native ST oracle")
    parser.add_argument("--dendri", type=Path, default=ROOT / "target/debug/dendri")
    parser.add_argument("--tc6-schema", type=Path, help="PLCopen TC6 2.01 schema for xmllint")
    parser.add_argument("--drawio-schema", type=Path, help="draw.io mxfile schema for xmllint")
    args = parser.parse_args()
    dendri = args.dendri.resolve()
    with (CASE / "trace.csv").open(newline="", encoding="utf-8") as file:
        rows_by_scenario = groupby(csv.DictReader(file), key=lambda row: row["scenario"])
        scenarios = [(case, list(rows)) for case, rows in rows_by_scenario]
    if not scenarios:
        raise ValueError("The reference trace contains no scans")
    count = sum(len(rows) for _, rows in scenarios)

    st = CASE / "st/andon.st"
    composed = b"".join((CASE / f"st/andon.{part}.st.inc").read_bytes() for part in ("decl", "body"))
    if st.read_bytes() != composed:
        raise ValueError(f"Compose {st} from the current VAR and body fragments")

    if args.tc6_schema:
        run(["xmllint", "--noout", "--schema", args.tc6_schema.resolve(), CASE / "fbd/andon.xml"])
    if args.drawio_schema:
        for view in ("cfc", "grafcet"):
            run(["xmllint", "--noout", "--schema", args.drawio_schema.resolve(), CASE / view / "andon.drawio"])

    with TemporaryDirectory(prefix="st-001-") as directory:
        directory = Path(directory)
        for view, path in (("st", st), ("ladder", CASE / "ld/andon.ladder"), ("sfc", CASE / "sfc/andon.sfc")):
            print(run([dendri, "roundtrip", "--lang", view, path]).strip(), flush=True)
            if view != "st":
                projected = directory / f"{view}.st"
                projected.write_text(run([dendri, "translate", "--from", view, "--to", "st", path]), encoding="utf-8")
                path = projected
            check_native(args.plc, args.cc, path, directory, scenarios, view)
            print(f"{view}: RuSTy native output matches {count} scans")

    for label, check in (("FBD", check_fbd), ("CFC", check_cfc), ("GRAFCET", check_grafcet)):
        check(scenarios)
        print(f"{label}: editable model matches {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
