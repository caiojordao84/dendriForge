"""Shared, executable models and toolchain helpers for the ST test bank."""

import argparse
import ast
import csv
from itertools import groupby
import operator
import os
from pathlib import Path
import platform
import re
import subprocess
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[4]
TC6 = {"p": "http://www.plcopen.org/xml/tc6_0201"}
PIN_NAMES = {"GT": ("IN1", "IN2"), "GE": ("IN1", "IN2"), "EQ": ("IN1", "IN2"),
             "ADD_TIME": ("IN1", "IN2"), "SUB_TIME": ("IN1", "IN2"), "NOT": ("IN",),
             "SEL": ("G", "IN0", "IN1")}
OPERATIONS = {"GT": operator.gt, "GE": operator.ge, "EQ": operator.eq,
              "ADD_TIME": operator.add, "SUB_TIME": operator.sub, "NOT": operator.not_,
              "SEL": lambda gate, a, b: b if gate else a,
              "AND": lambda *pins: all(pins), "OR": lambda *pins: any(pins), "XOR": operator.xor}


def add_common_args(parser):
    parser.add_argument("--plc", default="plc")
    parser.add_argument("--cc", default="cc")
    parser.add_argument("--dendri", type=Path, default=ROOT / "target/debug/dendri")
    parser.add_argument("--stdlib", type=Path, default=Path.home() / ".local/share/rusty-stdlib/stdlib")
    parser.add_argument("--stdlib-lib", type=Path)
    parser.add_argument("--tc6-schema", type=Path, default=os.environ.get("DENDRI_TC6_SCHEMA"))
    parser.add_argument("--drawio-schema", type=Path, default=os.environ.get("DENDRI_DRAWIO_SCHEMA"))
    parser.add_argument("--compose", action="store_true")
    return parser


def run(args, input_text=None):
    return subprocess.run([str(x) for x in args], cwd=ROOT, input=input_text, text=True,
                          capture_output=True, check=True, timeout=60).stdout


def trace_scenarios(path):
    with path.open(newline="", encoding="utf-8") as file:
        scenarios = [(key, list(rows)) for key, rows in groupby(csv.DictReader(file),
                                                                   key=lambda row: row["scenario"])]
    if not scenarios:
        raise ValueError(f"The reference trace contains no scans: {path}")
    return scenarios


def stitch_fragments(case, names):
    return b"\n".join(b"".join((case / f"st/{name}.{part}.st.inc").read_bytes()
                              for part in ("decl", "body")) for name in names)


def compose_or_verify(case, names, output, compose=False):
    composed = stitch_fragments(case, names)
    if compose:
        output.write_bytes(composed)
    elif output.read_bytes() != composed:
        raise ValueError(f"Recompose {output} with --compose")
    return output


def roundtrip(dendri, lang, path):
    return run([dendri, "roundtrip", "--lang", lang, path]).strip()


def translate(dendri, source_lang, target_lang, path):
    return run([dendri, "translate", "--from", source_lang, "--to", target_lang, path])


def stdlib_flags(args):
    stdlib = args.stdlib.resolve()
    lib = args.stdlib_lib.resolve() if args.stdlib_lib else stdlib / f"{platform.machine()}-linux-gnu/lib"
    includes = [part for name in ("num_conversion", "bit_num_conversion", "bit_conversion")
                for part in ("-i", stdlib / f"include/{name}.st")]
    for item in includes[1::2] + [lib / "libiec61131std.a"]:
        if not item.is_file():
            raise ValueError(f"Missing RuSTy stdlib component: {item}")
    return includes, lib


def compile_native(plc, cc, sources, driver_text, directory, name, includes=(), library=None):
    obj = directory / f"{name}.o"
    driver = directory / "driver.c"
    driver.write_text(driver_text, encoding="utf-8")
    run([plc, *includes, "-c", "-o", obj, *sources])
    exe = directory / name
    run([cc, "-no-pie", "-o", exe, driver, obj, *([library] if library else []), "-lm"])
    return exe


def validate_diagrams(args, fbd, *drawio):
    if args.tc6_schema:
        run(["xmllint", "--noout", "--schema", Path(args.tc6_schema).resolve(), fbd])
    if args.drawio_schema:
        for path in drawio:
            run(["xmllint", "--noout", "--schema", Path(args.drawio_schema).resolve(), path])


def diagram_nodes(path):
    return ET.parse(path).findall("diagram/mxGraphModel/root/object")


def _reference(node):
    return node.get("refLocalId"), node.get("formalParameter") or node.get("refFormalParameter")


def _check_orders(operations, writes, label):
    orders = [op[0] for op in operations] + [item[0] for item in writes]
    if len(orders) != len(set(orders)) or orders != sorted(orders):
        raise ValueError(f"{label}: block/write execution order must be unique and monotonic")
    if operations and writes and max(op[0] for op in operations) >= min(w[0] for w in writes):
        raise ValueError(f"{label}: state writes must follow function blocks")


def read_fbd(path, decode):
    root = ET.parse(path)
    pou, = (p for p in root.findall(".//p:pou", TC6) if p.find("p:body/p:FBD", TC6) is not None)
    initial = {}
    for var in pou.findall("p:interface/p:localVars/p:variable", TC6):
        value = var.find("p:initialValue/p:simpleValue", TC6)
        initial[var.get("name")] = decode(value.get("value")) if value is not None else 0
    reads, operations, writes = {}, [], []
    for node in pou.findall("p:body/p:FBD/*", TC6):
        kind = node.tag.rsplit("}", 1)[-1]
        key = node.get("localId")
        order = int(node.get("executionOrderId"))
        if kind == "inVariable":
            reads[key] = node.findtext("p:expression", namespaces=TC6)
        elif kind == "outVariable":
            wire = node.find("p:connectionPointIn/p:connection", TC6)
            writes.append((order, node.findtext("p:expression", namespaces=TC6), _reference(wire)))
        elif kind == "block":
            wires = {}
            for port in node.findall("p:inputVariables/p:variable", TC6):
                connection = port.find("p:connectionPointIn/p:connection", TC6)
                if connection is not None:
                    wires[port.get("formalParameter")] = _reference(connection)
            outputs = tuple(port.get("formalParameter") for port in node.findall("p:outputVariables/p:variable", TC6))
            operations.append((order, key, node.get("typeName"), wires, node.get("instanceName"), outputs))
        else:
            raise ValueError(f"Unexpected FBD element {kind}")
    _check_orders(operations, writes, "FBD")
    return reads, operations, writes, initial


def read_fbd_helpers(path):
    for pou in ET.parse(path).findall(".//p:pou[@pouType='function']", TC6):
        name = pou.get("name")
        typ, = pou.find("p:interface/p:returnType", TC6)
        yield f"FUNCTION {name} : {typ.tag.rsplit('}', 1)[1]}\n"
        for section in pou.find("p:interface", TC6):
            if section.tag.endswith("returnType"):
                continue
            yield ("VAR_INPUT\n" if section.tag.endswith("inputVars") else
                   "VAR CONSTANT\n" if section.get("constant") == "true" else "VAR\n")
            for variable in section:
                var_type, = variable.find("p:type", TC6)
                init = variable.find("p:initialValue/p:simpleValue", TC6)
                suffix = "" if init is None else f" := {init.get('value')}"
                yield f"    {variable.get('name')} : {var_type.tag.rsplit('}', 1)[1]}{suffix};\n"
            yield "END_VAR\n"
        yield "".join(pou.find("p:body/p:ST", TC6).itertext()).strip() + "\nEND_FUNCTION\n\n"


def read_cfc(path, decode):
    nodes = diagram_nodes(path)
    by_id = {node.get("id"): node for node in nodes}
    reads, operations, writes, initial, feedback, wires = {}, [], [], {}, set(), {}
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
                if by_id[source].get("kind") != "sink" or by_id[target].get("kind") != "source" or var != by_id[target].get("variable"):
                    raise ValueError(f"Invalid feedback {key}")
                feedback.add(var)
            else:
                port = node.get("port", "IN")
                if port in wires.setdefault(target, {}):
                    raise ValueError(f"Multiple drivers on {target}.{port}")
                wires[target][port] = (source, node.get("outPort"))
    for node in nodes:
        kind, key = node.get("kind"), node.get("id")
        if kind == "block":
            operations.append((int(node.get("order")), key, node.get("operator"), wires.get(key, {}),
                               node.get("instance"), tuple(node.get("outputs", "").split(",")) if node.get("outputs") else ()))
        elif kind == "sink":
            writes.append((int(node.get("order")), node.get("variable"), wires[key]["IN"]))
    if feedback != set(reads.values()) & {var for _, var, _ in writes}:
        raise ValueError("CFC feedback does not match the state read on the next scan")
    _check_orders(operations, writes, "CFC")
    return reads, operations, writes, initial


def _fb(kind, pins, state):
    """Evaluate one IEC block scan; TIME values and now are microseconds."""
    old = state.copy()
    if kind in ("R_TRIG", "F_TRIG"):
        clk = bool(pins["CLK"])
        q = clk and not old.get("clk", False) if kind == "R_TRIG" else not clk and old.get("clk", False)
        state["clk"] = clk
        return {"Q": q}
    if kind in ("SR", "RS"):
        set_pin = bool(pins.get("S1", pins.get("S", False)))
        reset = bool(pins.get("R1", pins.get("R", False)))
        q = (set_pin or old.get("q", False)) and not reset if kind == "RS" else set_pin or (old.get("q", False) and not reset)
        state["q"] = q
        return {"Q1": q, "Q": q}
    if kind in ("TON", "TOF", "TP"):
        now = int(pins.get("Now", pins.get("NOW", state.get("now", 0))))
        pt = max(0, int(pins["PT"]))
        active = bool(pins["IN"])
        rising = active and not old.get("in", False)
        falling = not active and old.get("in", False)
        if kind == "TON":
            start = old.get("start", now) if active and not rising else now
            et = min(pt, max(0, now - start)) if active else 0
            q = active and (pt <= 0 or et >= pt)
            state.update({"in": active, "start": start, "q": q, "now": now})
            return {"Q": q, "ET": et}
        if kind == "TOF":
            seen_true = old.get("seen_true", False) or active
            if active:
                start, et, q = now, 0, True
            elif not seen_true or pt <= 0:
                start, et, q = now, 0, False
            else:
                start = now if falling else old.get("start", now)
                et = min(pt, max(0, now - start))
                q = et < pt
            state.update({"in": active, "start": start, "q": q, "now": now, "seen_true": seen_true})
            return {"Q": q, "ET": et}
        running = old.get("running", False)
        start = old.get("start", now)
        et = old.get("et", 0)
        if running:
            et = min(pt, max(0, now - start))
            if et >= pt:
                running = False
                q = False
                if not active:
                    et = 0
            else:
                q = True
        elif rising and pt > 0:
            running = True
            start = now
            et = 0
            q = True
        elif not active:
            q = False
            et = 0
        else:
            q = False
        state.update({"in": active, "start": start, "q": q, "now": now, "running": running, "et": et})
        return {"Q": q, "ET": et}
    if kind in ("CTU", "CTD", "CTUD"):
        cv = int(old.get("cv", 0))
        if kind in ("CTU", "CTUD"):
            cu = bool(pins["CU"])
            if cu and not old.get("cu", False):
                cv += 1
            state["cu"] = cu
        if kind in ("CTD", "CTUD"):
            cd = bool(pins["CD"])
            if cd and not old.get("cd", False):
                cv -= 1
            state["cd"] = cd
        if pins.get("R", False):
            cv = 0
        if pins.get("LD", False):
            cv = int(pins["PV"])
        state["cv"] = cv
        pv = int(pins["PV"])
        return {"CV": cv, "Q": cv >= pv if kind == "CTU" else cv <= 0 if kind == "CTD" else cv >= pv,
                "QU": cv >= pv, "QD": cv <= 0}
    raise ValueError(f"Unknown function block {kind}")

FB_KINDS = {"TON", "TOF", "TP", "R_TRIG", "F_TRIG", "SR", "RS", "CTU", "CTD", "CTUD"}


def execute_network(label, model, scenarios, read_inputs, expect, outputs, decode,
                    functions=None, function_blocks=None, signatures=None):
    reads, operations, writes, initial = model
    methods = OPERATIONS | (functions or {})
    signatures = PIN_NAMES | (signatures or {})
    for _, rows in scenarios:
        state, instances = initial.copy(), {}
        for row in rows:
            sample = state | read_inputs(row)
            values = {key: {"OUT": sample[var] if var in sample else decode(var)} for key, var in reads.items()}
            for _, key, kind, wires, instance, declared_outputs in operations:
                pins = {name: _resolve(values, ref) for name, ref in wires.items()}
                if instance or kind in FB_KINDS or kind in (function_blocks or {}):
                    if not instance:
                        raise ValueError(f"{label}: FB {key} has no instance")
                    memory = instances.setdefault(instance, {})
                    if kind in ("TON", "TOF", "TP") and "Now" not in pins and "NOW" not in pins and "Now" in sample:
                        pins["Now"] = sample["Now"]
                    enabled = bool(pins.pop("EN", True))
                    if enabled:
                        result = ((function_blocks or {}).get(kind) or _fb)(kind, pins, memory)
                    else:
                        result = memory.get("outputs", {})
                    result = dict(result) | {"ENO": enabled}
                    primary = next((name for name in declared_outputs if name != "ENO" and name in result), None)
                    if primary:
                        result.setdefault("OUT", result[primary])
                    memory["outputs"] = result
                else:
                    expected = signatures.get(kind, tuple(f"IN{i+1}" for i in range(len(pins))))
                    enabled = bool(pins.pop("EN", True))
                    if set(pins) != set(expected):
                        raise ValueError(f"{label}: invalid pins on {key}: {pins}")
                    result = {"OUT": methods[kind](*(pins[pin] for pin in expected)) if enabled else None,
                              "ENO": enabled}
                if declared_outputs and not set(declared_outputs) <= set(result):
                    raise ValueError(f"{label}: missing outputs on {key}: {declared_outputs}")
                values[key] = result
            state.update({var: _resolve(values, ref) for _, var, ref in writes})
            expect(label, row, tuple(state[name] for name in outputs))


def _resolve(values, ref):
    key, port = ref
    available = values[key]
    if port is None:
        if "OUT" in available:
            port = "OUT"
        elif "Q" in available:
            port = "Q"
        elif "QU" in available:
            port = "QU"
        elif "Q1" in available:
            port = "Q1"
        else:
            candidates = [p for p in available if p != "ENO"]
            if len(candidates) != 1:
                raise ValueError(f"Ambiguous output port on {key}: {candidates}")
            port, = candidates
    return available[port]


_ALLOWED_BIN = {ast.Add: operator.add, ast.Sub: operator.sub, ast.Mult: operator.mul,
                ast.Div: operator.truediv, ast.FloorDiv: operator.floordiv, ast.Mod: operator.mod}
_ALLOWED_CMP = {ast.Eq: operator.eq, ast.NotEq: operator.ne, ast.Lt: operator.lt,
                ast.LtE: operator.le, ast.Gt: operator.gt, ast.GtE: operator.ge}


def safe_expr(expression, scope, helpers=None):
    """Evaluate a restricted expression tree without Python attribute or indexing access."""
    all_helpers = {"MIN": min, "MAX": max} | (helpers or {})
    normalized = expression.replace("<>", "!=")
    normalized = re.sub(r"(?<![<>=!:])=(?!=)", "==", normalized)
    keywords = {"TRUE": "True", "FALSE": "False", "AND": "and", "OR": "or",
                "NOT": "not", "MOD": "%", "DIV": "//", "XOR": "!="}
    normalized = re.sub(r"\b(TRUE|FALSE|AND|OR|NOT|MOD|DIV|XOR)\b",
                        lambda match: keywords[match.group().upper()], normalized,
                        flags=re.IGNORECASE)
    tree = ast.parse(normalized, mode="eval")
    def visit(node):
        if isinstance(node, ast.Constant) and isinstance(node.value, (bool, int, float, str)):
            return node.value
        if isinstance(node, ast.Name) and node.id in scope:
            return scope[node.id]
        if isinstance(node, ast.UnaryOp) and isinstance(node.op, (ast.Not, ast.USub)):
            return not visit(node.operand) if isinstance(node.op, ast.Not) else -visit(node.operand)
        if isinstance(node, ast.BoolOp) and isinstance(node.op, (ast.And, ast.Or)):
            return all(visit(x) for x in node.values) if isinstance(node.op, ast.And) else any(visit(x) for x in node.values)
        if isinstance(node, ast.BinOp) and type(node.op) in _ALLOWED_BIN:
            return _ALLOWED_BIN[type(node.op)](visit(node.left), visit(node.right))
        if isinstance(node, ast.Compare) and all(type(x) in _ALLOWED_CMP for x in node.ops):
            left = visit(node.left)
            for op, right_node in zip(node.ops, node.comparators):
                right = visit(right_node)
                if not _ALLOWED_CMP[type(op)](left, right):
                    return False
                left = right
            return True
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id in all_helpers and not node.keywords:
            return all_helpers[node.func.id](*(visit(x) for x in node.args))
        raise ValueError(f"Unsafe or unknown GRAFCET expression: {expression}")
    return visit(tree.body)


def read_grafcet(path):
    nodes = diagram_nodes(path)
    by_id = {node.get("id"): node for node in nodes}
    steps = {key: node for key, node in by_id.items() if node.get("kind") == "step"}
    transitions = {}
    edges, actions = [], {}
    for node in nodes:
        kind = node.get("kind")
        if kind in ("sequence", "actionLink"):
            cell = node.find("mxCell")
            pair = cell.get("source"), cell.get("target")
            if kind == "sequence":
                edges.append(pair)
            else:
                actions.setdefault(pair[0], []).append(by_id[pair[1]])
    for key, node in steps.items():
        if any(node.get(name) for name in ("onEntry", "onScan", "onExit")):
            actions.setdefault(key, []).append(node)
    for key, node in by_id.items():
        if node.get("kind") == "transition":
            incoming = {src for src, dst in edges if dst == key}
            outgoing = {dst for src, dst in edges if src == key}
            if not incoming or not outgoing or not incoming <= steps.keys() or not outgoing <= steps.keys():
                raise ValueError(f"Invalid transition {key}")
            transitions[key] = (incoming, outgoing, node.get("receptivity", "TRUE"))
    return {key for key, node in steps.items() if node.get("initial") == "1"}, transitions, actions


def execute_grafcet(model, scenarios, read_inputs, expect, outputs, initial_state=None, helpers_factory=None):
    initial, transitions, actions = model
    for _, rows in scenarios:
        active_steps, state = set(initial), (initial_state or {}).copy()
        for row in rows:
            inputs = read_inputs(row)
            helpers = helpers_factory(state, inputs) if helpers_factory else {}
            seen = set()
            for _ in range(100):
                fingerprint = (frozenset(active_steps), repr(sorted(state.items())))
                if fingerprint in seen:
                    raise ValueError("GRAFCET did not reach stability")
                seen.add(fingerprint)
                scope = inputs | state
                enabled = [(key, src, dst) for key, (src, dst, expr) in transitions.items()
                           if src <= active_steps and safe_expr(expr, scope, helpers)]
                if not enabled:
                    break
                consumed = set().union(*(src for _, src, _ in enabled))
                entering = set().union(*(dst for _, _, dst in enabled))
                old_active = set(active_steps)
                leaving = consumed - entering
                for step in sorted(leaving):
                    _actions(actions.get(step, ()), "onExit", inputs, state, helpers)
                active_steps = (active_steps - consumed) | entering
                for step in sorted(entering - (old_active - consumed)):
                    _actions(actions.get(step, ()), "onEntry", inputs, state, helpers)
            else:
                raise ValueError("GRAFCET evolution limit reached")
            for step in sorted(active_steps):
                _actions(actions.get(step, ()), "onScan", inputs, state, helpers)
            expect("GRAFCET", row, tuple(state[name] for name in outputs))


def _actions(nodes, attribute, inputs, state, helpers):
    for node in nodes:
        for instruction in filter(None, (part.strip() for part in node.get(attribute, "").split(";"))):
            if ":=" in instruction:
                name, expression = map(str.strip, instruction.split(":=", 1))
                if not re.fullmatch(r"[A-Za-z_][A-Za-z_0-9]*", name):
                    raise ValueError(f"Invalid action target: {name}")
                state[name] = safe_expr(expression, inputs | state, helpers)
            else:
                safe_expr(instruction, inputs | state, helpers)
