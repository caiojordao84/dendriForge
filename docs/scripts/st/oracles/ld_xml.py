#!/usr/bin/env python3
"""Generate and verify IEC 61131-10 / PLCopen TC6 XML v2.01 (<LD>) mirrors from .ladder files."""

from dataclasses import dataclass, field
from pathlib import Path
import re
import xml.etree.ElementTree as ET
from st_common import ROOT, run

NS = "http://www.plcopen.org/xml/tc6_0201"
XHTML_NS = "http://www.w3.org/1999/xhtml"
ET.register_namespace("", NS)
ET.register_namespace("xhtml", XHTML_NS)

FB_POWER_PINS = {
    "TON": ("IN", "Q"),
    "TOF": ("IN", "Q"),
    "TP": ("IN", "Q"),
    "CTU": ("CU", "Q"),
    "CTUD": ("CU", "QU"),
    "CTD": ("CD", "Q"),
    "R_TRIG": ("CLK", "Q"),
    "F_TRIG": ("CLK", "Q"),
    "SR": ("S1", "Q1"),
    "RS": ("S", "Q1"),
    "UART_SEND": ("REQ", "DONE"),
    "I2C_XFER": ("REQ", "DONE"),
    "SPI_XFER": ("REQ", "DONE"),
    "MB_CLIENT": ("REQ", "DONE"),
    "UART_RECV": ("EN_R", "NDR"),
    "MB_SERVER": ("ENABLE", "NDR"),
}


@dataclass
class VarDecl:
    name: str
    typ: str
    section: str
    initial: str | None = None
    constant: bool = False
    retain: bool = False


@dataclass
class StructDef:
    name: str
    fields: list[VarDecl] = field(default_factory=list)


@dataclass
class StructuredPou:
    name: str
    kind: str  # "FC" or "FB"
    return_type: str | None
    vars: list[VarDecl]
    body: str


@dataclass
class ContactCell:
    modifier: str  # "| |", "|/|", "|P|", "|N|"
    target: str
    pos: tuple[int, int]


@dataclass
class CoilCell:
    modifier: str  # "( )", "(/)", "(S)", "(R)", "(P)", "(N)"
    target: str
    pos: tuple[int, int]


@dataclass
class BranchCell:
    branches: list[list[object]]
    pos: tuple[int, int]


@dataclass
class CompareCell:
    op: str
    left: str
    right: str
    pos: tuple[int, int]


@dataclass
class FbCell:
    kind: str
    instance: str
    args: list[tuple[str, str]]
    pos: tuple[int, int]


@dataclass
class CallCell:
    callee: str
    args: list[tuple[str | None, str]]
    output: str | None
    pos: tuple[int, int]


@dataclass
class WireCell:
    empty: bool
    pos: tuple[int, int]


@dataclass
class LadderRung:
    order: int
    node_id: str
    cells: list[object]


@dataclass
class LadderModule:
    imports: list[str]
    structs: list[StructDef]
    globals: list[VarDecl]
    pous: list[StructuredPou]
    network_name: str
    locals: list[VarDecl]
    rungs: list[LadderRung]


def strip_comments(source: str) -> str:
    """Strip (* ... *) (nested) and // ... comments while preserving string literals."""
    out = []
    i, n = 0, len(source)
    paren_depth = 0
    in_dq = False
    in_sq = False
    while i < n:
        ch = source[i]
        nxt = source[i + 1] if i + 1 < n else ""
        if paren_depth > 0:
            if ch == "(" and nxt == "*":
                paren_depth += 1
                i += 2
            elif ch == "*" and nxt == ")":
                paren_depth -= 1
                i += 2
            else:
                if ch == "\n":
                    out.append("\n")
                i += 1
            continue
        if in_dq:
            out.append(ch)
            if ch == "\\" and i + 1 < n:
                out.append(source[i + 1])
                i += 2
            else:
                if ch == '"':
                    in_dq = False
                i += 1
            continue
        if in_sq:
            out.append(ch)
            if ch == "$" and i + 1 < n:
                out.append(source[i + 1])
                i += 2
            else:
                if ch == "'":
                    in_sq = False
                i += 1
            continue
        if ch == '"':
            in_dq = True
            out.append(ch)
            i += 1
        elif ch == "'":
            in_sq = True
            out.append(ch)
            i += 1
        elif ch == "(" and nxt == "*":
            paren_depth = 1
            i += 2
        elif ch == "/" and nxt == "/":
            while i < n and source[i] != "\n":
                i += 1
        else:
            out.append(ch)
            i += 1
    return "".join(out)


def _find_matching(text: str, start: int, open_ch: str, close_ch: str) -> int:
    """Return index of matching close_ch starting from open_ch at text[start]."""
    depth = 0
    i, n = start, len(text)
    in_dq = False
    while i < n:
        ch = text[i]
        if in_dq:
            if ch == "\\" and i + 1 < n:
                i += 2
                continue
            if ch == '"':
                in_dq = False
            i += 1
            continue
        if ch == '"':
            in_dq = True
        elif ch == open_ch:
            depth += 1
        elif ch == close_ch:
            depth -= 1
            if depth == 0:
                return i
        i += 1
    raise ValueError(f"Unclosed {open_ch} at offset {start}")


def _split_top_level(text: str, sep: str) -> list[str]:
    """Split text on multi-character separator sep at bracket/quote depth 0."""
    parts = []
    paren = brace = bracket = 0
    in_dq = False
    start = 0
    i, n, sep_len = 0, len(text), len(sep)
    while i < n:
        ch = text[i]
        if in_dq:
            if ch == "\\" and i + 1 < n:
                i += 2
                continue
            if ch == '"':
                in_dq = False
            i += 1
            continue
        if ch == '"':
            in_dq = True
        elif ch == "(":
            paren += 1
        elif ch == ")" and paren > 0:
            paren -= 1
        elif ch == "{":
            brace += 1
        elif ch == "}" and brace > 0:
            brace -= 1
        elif ch == "[":
            bracket += 1
        elif ch == "]" and bracket > 0:
            bracket -= 1
        elif paren == 0 and brace == 0 and bracket == 0 and text.startswith(sep, i):
            parts.append(text[start:i])
            i += sep_len
            start = i
            continue
        i += 1
    parts.append(text[start:])
    return parts


def _parse_var_block(body: str, section: str, constant: bool = False, retain: bool = False) -> list[VarDecl]:
    decls = []
    for raw in _split_top_level(body, ";"):
        stmt = raw.strip()
        if not stmt:
            continue
        colon_idx = stmt.find(":")
        if colon_idx < 0:
            continue
        lhs = re.sub(r"\s*\([^)]+\)\s*$", "", stmt[:colon_idx].strip()).strip()
        rhs = stmt[colon_idx + 1:].strip()
        if ":=" in rhs:
            typ_part, init_part = rhs.split(":=", 1)
            typ = typ_part.strip()
            initial = init_part.strip()
        else:
            typ = rhs
            initial = None
        if typ.startswith("FB "):
            typ = typ[3:].strip()
        decls.append(VarDecl(lhs, typ, section, initial, constant=constant, retain=retain))
    return decls


def _parse_grid_pos(text: str, pos: int) -> tuple[tuple[int, int], int]:
    match = re.match(r"\s*@\s*\(\s*(\d+)\s*,\s*(\d+)\s*\)", text[pos:])
    if not match:
        raise ValueError(f"Expected grid position @(row, col) near: {text[pos:pos + 40]!r}")
    return (int(match.group(1)), int(match.group(2))), pos + match.end()


def _parse_arg_list(arg_text: str) -> list[tuple[str | None, str]]:
    if not arg_text.strip():
        return []
    args = []
    for part in _split_top_level(arg_text, ","):
        item = part.strip()
        if not item:
            continue
        m = re.match(r"^([A-Za-z_][A-Za-z0-9_]*)\s*:=\s*(.+)$", item, re.DOTALL)
        if m:
            args.append((m.group(1), m.group(2).strip()))
        else:
            args.append((None, item))
    return args


def _parse_cell(text: str, pos: int) -> tuple[object, int]:
    n = len(text)
    while pos < n and text[pos].isspace():
        pos += 1
    if pos >= n:
        raise ValueError("Unexpected end of rung")

    if text.startswith("BRANCH", pos) and (pos + 6 == n or not text[pos + 6].isalnum()):
        grid, after_pos = _parse_grid_pos(text, pos + 6)
        brace_start = text.find("{", after_pos)
        if brace_start < 0:
            raise ValueError(f"Expected '{{' after BRANCH near: {text[pos:pos + 40]!r}")
        brace_end = _find_matching(text, brace_start, "{", "}")
        inner = text[brace_start + 1:brace_end]
        branches = [_parse_series(branch_text) for branch_text in _split_top_level(inner, "||")]
        return BranchCell(branches, grid), brace_end + 1

    if text.startswith("EMPTY", pos) and (pos + 5 == n or not text[pos + 5].isalnum()):
        grid, next_pos = _parse_grid_pos(text, pos + 5)
        return WireCell(True, grid), next_pos

    if text.startswith("WIRE", pos) and (pos + 4 == n or not text[pos + 4].isalnum()):
        grid, next_pos = _parse_grid_pos(text, pos + 4)
        return WireCell(False, grid), next_pos

    if text.startswith("CMP", pos) and (pos + 3 == n or text[pos + 3].isspace()):
        m = re.match(r"CMP\s+(EQ|NE|LT|LE|GT|GE)\s*\(", text[pos:])
        if not m:
            raise ValueError(f"Malformed CMP near: {text[pos:pos + 50]!r}")
        lparen = pos + m.end() - 1
        rparen = _find_matching(text, lparen, "(", ")")
        operands = _split_top_level(text[lparen + 1:rparen], ",")
        if len(operands) != 2:
            raise ValueError(f"CMP {m.group(1)} expected 2 operands, got {len(operands)}")
        grid, next_pos = _parse_grid_pos(text, rparen + 1)
        return CompareCell(m.group(1), operands[0].strip(), operands[1].strip(), grid), next_pos

    if text.startswith("FB", pos) and (pos + 2 == n or text[pos + 2].isspace()):
        m = re.match(r"FB\s+([A-Za-z_][A-Za-z0-9_]*)\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(", text[pos:])
        if not m:
            raise ValueError(f"Malformed FB box near: {text[pos:pos + 60]!r}")
        lparen = pos + m.end() - 1
        rparen = _find_matching(text, lparen, "(", ")")
        args = []
        for name, expr in _parse_arg_list(text[lparen + 1:rparen]):
            if name is None:
                raise ValueError(f"Unnamed FB input in {m.group(2)}: {expr}")
            args.append((name, expr))
        grid, next_pos = _parse_grid_pos(text, rparen + 1)
        return FbCell(m.group(1), m.group(2), args, grid), next_pos

    if text.startswith("CALL", pos) and (pos + 4 == n or text[pos + 4].isspace()):
        m = re.match(r"CALL\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(", text[pos:])
        if not m:
            raise ValueError(f"Malformed CALL box near: {text[pos:pos + 60]!r}")
        lparen = pos + m.end() - 1
        rparen = _find_matching(text, lparen, "(", ")")
        args = _parse_arg_list(text[lparen + 1:rparen])
        rest = text[rparen + 1:]
        out_m = re.match(r"\s*=>\s*([A-Za-z_][A-Za-z0-9_]*(?:\[[^\]]+\]|\.[A-Za-z_][A-Za-z0-9_]*)*)", rest)
        if out_m:
            output = out_m.group(1).strip()
            grid_start = rparen + 1 + out_m.end()
        else:
            output = None
            grid_start = rparen + 1
        grid, next_pos = _parse_grid_pos(text, grid_start)
        return CallCell(m.group(1), args, output, grid), next_pos

    contact_m = re.match(r"\|([ /PN])\|\s*([A-Za-z_][A-Za-z0-9_]*(?:\[[^\]]+\]|\.[A-Za-z_][A-Za-z0-9_]*)*)", text[pos:])
    if contact_m:
        grid, next_pos = _parse_grid_pos(text, pos + contact_m.end())
        return ContactCell(f"|{contact_m.group(1)}|", contact_m.group(2), grid), next_pos

    coil_m = re.match(r"\(([ /SRPN])\)\s*([A-Za-z_][A-Za-z0-9_]*(?:\[[^\]]+\]|\.[A-Za-z_][A-Za-z0-9_]*)*)", text[pos:])
    if coil_m:
        grid, next_pos = _parse_grid_pos(text, pos + coil_m.end())
        return CoilCell(f"({coil_m.group(1)})", coil_m.group(2), grid), next_pos

    raise ValueError(f"Unrecognized Ladder cell near: {text[pos:pos + 60]!r}")


def _parse_series(series_text: str) -> list[object]:
    cells = []
    pos, n = 0, len(series_text)
    while True:
        while pos < n and series_text[pos].isspace():
            pos += 1
        if pos >= n:
            break
        cell, pos = _parse_cell(series_text, pos)
        cells.append(cell)
        while pos < n and series_text[pos].isspace():
            pos += 1
        if pos >= n:
            break
        if not series_text.startswith("--", pos):
            raise ValueError(f"Expected '--' between Ladder cells near: {series_text[pos:pos + 40]!r}")
        pos += 2
    return cells


def parse_ladder_source(source: str) -> LadderModule:
    """Parse canonical DendriForge .ladder source into structured AST objects."""
    clean = strip_comments(source)
    imports = re.findall(r"^\s*IMPORT\s+([A-Za-z_][A-Za-z0-9_.]*)\s*;", clean, re.MULTILINE)

    structs = []
    for type_block in re.findall(r"\bTYPE\b(.*?)\bEND_TYPE\b", clean, re.DOTALL):
        for s_name, s_body in re.findall(
            r"\bSTRUCT\s+([A-Za-z_][A-Za-z0-9_]*)(?:\s*\([^)]+\))?\s*(.*?)\bEND_STRUCT\b",
            type_block,
            re.DOTALL,
        ):
            structs.append(StructDef(s_name, _parse_var_block(s_body, "struct")))

    net_match = re.search(r"\bNETWORK\s+([A-Za-z_][A-Za-z0-9_]*)\b(.*?)\bEND_NETWORK\b", clean, re.DOTALL)
    if not net_match:
        raise ValueError("Missing NETWORK ... END_NETWORK block in .ladder file")
    pre_network = clean[:net_match.start()]
    first_pou = pre_network.find("STRUCTURED_POU")
    preamble = pre_network if first_pou < 0 else pre_network[:first_pou]

    globals_list = []
    for mod, body in re.findall(
        r"\bVAR_GLOBAL(?:\s+(CONSTANT|RETAIN))?\b(.*?)\bEND_VAR\b",
        preamble,
        re.DOTALL,
    ):
        globals_list.extend(_parse_var_block(body, "global", constant=(mod == "CONSTANT"), retain=(mod == "RETAIN")))

    pous = []
    for pou_match in re.finditer(
        r"\bSTRUCTURED_POU\s+([A-Za-z_][A-Za-z0-9_]*)\s*\([^)]+\)\s+KIND\s+(FC|FB)(?:\s*:\s*([^\n]+))?\n(.*?)\bEND_STRUCTURED_POU\b",
        clean,
        re.DOTALL,
    ):
        name = pou_match.group(1)
        kind = pou_match.group(2)
        ret_ty = pou_match.group(3).strip() if pou_match.group(3) else None
        inner = pou_match.group(4)
        begin_idx = inner.find("\n    BEGIN\n")
        if begin_idx < 0:
            begin_idx = inner.find("BEGIN")
        decl_text = inner[:begin_idx]
        body_text = inner[begin_idx:].strip()
        if body_text.startswith("BEGIN"):
            body_text = body_text[5:].strip()
        body_lines = [re.sub(r"^\s*#st_\d+:\s*", "", line) for line in body_text.splitlines()]
        pou_vars = []
        for sec, mod, vbody in re.findall(
            r"\bVAR(_INPUT|_OUTPUT|_TEMP)?(?:\s+(CONSTANT|RETAIN))?\b(.*?)\bEND_VAR\b",
            decl_text,
            re.DOTALL,
        ):
            sec_name = {"_INPUT": "input", "_OUTPUT": "output", "_TEMP": "temp", "": "local"}[sec]
            pou_vars.extend(_parse_var_block(vbody, sec_name, constant=(mod == "CONSTANT"), retain=(mod == "RETAIN")))
        pous.append(StructuredPou(name, kind, ret_ty, pou_vars, "\n".join(body_lines).strip()))

    net_name = net_match.group(1)
    net_body = net_match.group(2)
    locals_list = []
    for mod, vbody in re.findall(r"\bVAR(?:\s+(CONSTANT|RETAIN))?\b(.*?)\bEND_VAR\b", net_body, re.DOTALL):
        locals_list.extend(_parse_var_block(vbody, "local", constant=(mod == "CONSTANT"), retain=(mod == "RETAIN")))

    rungs = []
    rungs_text = re.sub(r"\bVAR(?:\s+(?:CONSTANT|RETAIN))?\b.*?\bEND_VAR\b", "", net_body, flags=re.DOTALL)
    for rung_stmt in _split_top_level(rungs_text, ";"):
        item = rung_stmt.strip()
        if not item:
            continue
        rm = re.match(r"RUNG\s+(\d+)\s*\(([^)]+)\)\s*:\s*(.+)$", item, re.DOTALL)
        if not rm:
            raise ValueError(f"Malformed RUNG near: {item[:80]!r}")
        rungs.append(LadderRung(int(rm.group(1)), rm.group(2).strip(), _parse_series(rm.group(3))))
    rungs.sort(key=lambda r: r.order)
    return LadderModule(imports, structs, globals_list, pous, net_name, locals_list, rungs)


def _sub(parent, tag, **attrs):
    return ET.SubElement(parent, f"{{{NS}}}{tag}", {k: str(v) for k, v in attrs.items()})


def _emit_type(parent, typ_str: str):
    arr = re.match(r"^ARRAY\[(\d+)\]\s+OF\s+(.+)$", typ_str.strip())
    if arr:
        a = _sub(parent, "array")
        _sub(a, "dimension", lower="0", upper=str(int(arr.group(1)) - 1))
        _emit_type(_sub(a, "baseType"), arr.group(2))
        return
    arr2 = re.match(r"^ARRAY\[(\d+)\.\.(\d+)\]\s+OF\s+(.+)$", typ_str.strip())
    if arr2:
        a = _sub(parent, "array")
        _sub(a, "dimension", lower=arr2.group(1), upper=arr2.group(2))
        _emit_type(_sub(a, "baseType"), arr2.group(3))
        return
    s = re.match(r"^STRING\[(\d+)\]$", typ_str.strip())
    if s:
        _sub(parent, "string", length=s.group(1))
        return
    if typ_str.strip() == "STRING":
        _sub(parent, "string")
        return
    elementary = {"BOOL", "BYTE", "WORD", "DWORD", "LWORD", "SINT", "INT", "DINT", "LINT",
                  "USINT", "UINT", "UDINT", "ULINT", "REAL", "LREAL", "TIME"}
    t = typ_str.strip()
    if t in elementary:
        _sub(parent, t)
    else:
        _sub(parent, "derived", name=t)


def _normalize_init(initial: str | None) -> str | None:
    if initial is None:
        return None
    if initial == "true":
        return "TRUE"
    if initial == "false":
        return "FALSE"
    if initial.startswith('"') and initial.endswith('"'):
        return ""
    return initial


def _emit_var_list(section_el, vars_list: list[VarDecl]):
    for v in vars_list:
        vel = _sub(section_el, "variable", name=v.name)
        _emit_type(_sub(vel, "type"), v.typ)
        init = _normalize_init(v.initial)
        if init is not None:
            _sub(_sub(vel, "initialValue"), "simpleValue", value=init)


def emit_plcopen_ld_xml(module: LadderModule, title: str = "ST bank LD") -> ET.Element:
    """Emit a PLCopen TC6 v2.01 XML tree containing ST helpers and the structural <LD> network."""
    root = ET.Element(f"{{{NS}}}project")
    _sub(root, "fileHeader", companyName="dendriForge", productName=title,
         productVersion="1", creationDateTime="2026-12-14T00:00:00Z")
    header = _sub(root, "contentHeader", name=title, language="en")
    coord = _sub(header, "coordinateInfo")
    for view in ("fbd", "ld", "sfc"):
        _sub(_sub(coord, view), "scaling", x=10, y=10)

    types = _sub(root, "types")
    dt_el = _sub(types, "dataTypes")
    for st_def in module.structs:
        dt = _sub(dt_el, "dataType", name=st_def.name)
        _emit_var_list(_sub(_sub(dt, "baseType"), "struct"), st_def.fields)

    pous_el = _sub(types, "pous")
    user_fbs = {p.name: p for p in module.pous if p.kind == "FB"}
    user_fcs = {p.name: p for p in module.pous if p.kind == "FC"}

    for pou in module.pous:
        pel = _sub(pous_el, "pou", name=pou.name, pouType=("function" if pou.kind == "FC" else "functionBlock"))
        iface = _sub(pel, "interface")
        if pou.return_type:
            _emit_type(_sub(iface, "returnType"), pou.return_type)
        for sec_key, xml_tag in (("input", "inputVars"), ("output", "outputVars"),
                                 ("local", "localVars"), ("temp", "tempVars")):
            sec_vars = [v for v in pou.vars if v.section == sec_key]
            if sec_vars:
                _emit_var_list(_sub(iface, xml_tag), sec_vars)
        st_body = _sub(_sub(pel, "body"), "ST")
        ET.SubElement(st_body, f"{{{XHTML_NS}}}p").text = pou.body

    main_pou = _sub(pous_el, "pou", name=module.network_name, pouType="program")
    iface = _sub(main_pou, "interface")
    for vars_subset, kwargs in (
        ([v for v in module.globals + module.locals if not v.constant and not v.retain], {}),
        ([v for v in module.globals + module.locals if v.retain], {"retain": "true"}),
        ([v for v in module.globals + module.locals if v.constant], {"constant": "true"}),
    ):
        if vars_subset:
            _emit_var_list(_sub(iface, "localVars", **kwargs), vars_subset)

    ld_el = _sub(_sub(main_pou, "body"), "LD")
    next_id = 1
    exec_order = 1

    def alloc_id() -> str:
        nonlocal next_id
        val = str(next_id)
        next_id += 1
        return val

    def alloc_order() -> str:
        nonlocal exec_order
        val = str(exec_order)
        exec_order += 1
        return val

    left_id = alloc_id()
    total_height = max(120, 60 + len(module.rungs) * 110)
    left_rail = _sub(ld_el, "leftPowerRail", localId=left_id, executionOrderId=alloc_order(),
                     width="10", height=str(total_height))
    _sub(left_rail, "position", x=20, y=30)
    left_cp = _sub(left_rail, "connectionPointOut", formalParameter="out")
    _sub(left_cp, "relPosition", x=10, y=20)
    left_ref = (left_id, "out")

    def wire_in(parent, refs: list[tuple[str, str | None]], rel_y: int = 12):
        cpi = _sub(parent, "connectionPointIn")
        _sub(cpi, "relPosition", x=0, y=rel_y)
        for src_id, formal in refs:
            conn = _sub(cpi, "connection", refLocalId=src_id)
            if formal:
                conn.set("formalParameter", formal)

    def make_in_var(expr: str, x: int, y: int) -> tuple[str, None]:
        vid = alloc_id()
        node = _sub(ld_el, "inVariable", localId=vid, executionOrderId=alloc_order(), width="120", height="24")
        _sub(node, "position", x=x, y=y)
        cpo = _sub(node, "connectionPointOut")
        _sub(cpo, "relPosition", x=120, y=12)
        _sub(node, "expression").text = expr
        return (vid, None)

    def emit_series(cells: list[object], incoming: list[tuple[str, str | None]], base_y: int, col_x: int) -> tuple[list[tuple[str, str | None]], int]:
        refs = incoming
        x = col_x
        y = base_y
        for cell in cells:
            if isinstance(cell, WireCell):
                if cell.empty:
                    refs = []
                continue
            if isinstance(cell, ContactCell):
                cid = alloc_id()
                attrs = {"localId": cid, "executionOrderId": alloc_order(), "width": "40", "height": "24",
                         "negated": "true" if cell.modifier == "|/|" else "false"}
                if cell.modifier == "|P|":
                    attrs["edge"] = "rising"
                elif cell.modifier == "|N|":
                    attrs["edge"] = "falling"
                node = _sub(ld_el, "contact", **attrs)
                _sub(node, "position", x=x, y=y)
                wire_in(node, refs)
                cpo = _sub(node, "connectionPointOut")
                _sub(cpo, "relPosition", x=40, y=12)
                _sub(node, "variable").text = cell.target
                refs = [(cid, None)] if refs else []
                x += 90
                continue
            if isinstance(cell, CoilCell):
                cid = alloc_id()
                attrs = {"localId": cid, "executionOrderId": alloc_order(), "width": "40", "height": "24",
                         "negated": "true" if cell.modifier == "(/)" else "false"}
                if cell.modifier == "(S)":
                    attrs["storage"] = "set"
                elif cell.modifier == "(R)":
                    attrs["storage"] = "reset"
                elif cell.modifier == "(P)":
                    attrs["edge"] = "rising"
                elif cell.modifier == "(N)":
                    attrs["edge"] = "falling"
                node = _sub(ld_el, "coil", **attrs)
                _sub(node, "position", x=x, y=y)
                wire_in(node, refs)
                cpo = _sub(node, "connectionPointOut")
                _sub(cpo, "relPosition", x=40, y=12)
                _sub(node, "variable").text = cell.target
                refs = [(cid, None)] if refs else []
                x += 90
                continue
            if isinstance(cell, BranchCell):
                branch_outs = []
                max_x = x
                cur_y = y
                for idx, branch in enumerate(cell.branches):
                    b_refs, b_x = emit_series(branch, refs, cur_y, x)
                    branch_outs.extend(b_refs)
                    max_x = max(max_x, b_x)
                    cur_y += 45
                refs = branch_outs
                x = max_x + 20
                continue
            if isinstance(cell, CompareCell):
                in1 = make_in_var(cell.left, x, y + 32)
                in2 = make_in_var(cell.right, x, y + 60)
                bid = alloc_id()
                blk = _sub(ld_el, "block", localId=bid, executionOrderId=alloc_order(),
                           typeName=cell.op, width="110", height="80")
                _sub(blk, "position", x=x + 140, y=y)
                in_vars = _sub(blk, "inputVariables")
                for i, (pname, pref) in enumerate((("EN", refs), ("IN1", [in1]), ("IN2", [in2]))):
                    v = _sub(in_vars, "variable", formalParameter=pname)
                    wire_in(v, pref, rel_y=18 + i * 20)
                _sub(blk, "inOutVariables")
                out_vars = _sub(blk, "outputVariables")
                out_v = _sub(out_vars, "variable", formalParameter="OUT")
                cpo = _sub(out_v, "connectionPointOut")
                _sub(cpo, "relPosition", x=110, y=18)
                refs = [(bid, "OUT")] if refs else []
                x += 280
                continue
            if isinstance(cell, FbCell):
                in_pin, out_pin = FB_POWER_PINS.get(cell.kind, ("EN", "ENO"))
                in_refs = [(name, make_in_var(expr, x, y + 28 * (idx + 1))) for idx, (name, expr) in enumerate(cell.args)]
                bid = alloc_id()
                height = max(70, 26 * (len(in_refs) + 2))
                blk = _sub(ld_el, "block", localId=bid, executionOrderId=alloc_order(),
                           typeName=cell.kind, instanceName=cell.instance, width="140", height=str(height))
                _sub(blk, "position", x=x + 140, y=y)
                in_vars = _sub(blk, "inputVariables")
                has_rail_pin = any(name.upper() == in_pin for name, _ in in_refs)
                port_idx = 0
                if not has_rail_pin:
                    v = _sub(in_vars, "variable", formalParameter=in_pin)
                    wire_in(v, refs, rel_y=18 + port_idx * 20)
                    port_idx += 1
                for name, ref in in_refs:
                    v = _sub(in_vars, "variable", formalParameter=name)
                    wire_in(v, [ref], rel_y=18 + port_idx * 20)
                    port_idx += 1
                _sub(blk, "inOutVariables")
                out_vars = _sub(blk, "outputVariables")
                if cell.kind in user_fbs:
                    fb_outs = [out_pin] + [v.name for v in user_fbs[cell.kind].vars if v.section == "output" and v.name != out_pin]
                else:
                    fb_outs = [out_pin]
                for i, oname in enumerate(fb_outs):
                    ov = _sub(out_vars, "variable", formalParameter=oname)
                    cpo = _sub(ov, "connectionPointOut")
                    _sub(cpo, "relPosition", x=140, y=18 + i * 20)
                refs = [(bid, out_pin)] if refs else []
                x += 310
                continue
            if isinstance(cell, CallCell):
                fc_pou = user_fcs.get(cell.callee)
                fc_inputs = [v.name for v in fc_pou.vars if v.section == "input"] if fc_pou else []
                resolved_args = []
                for idx, (aname, aexpr) in enumerate(cell.args):
                    formal = aname or (fc_inputs[idx] if idx < len(fc_inputs) else f"IN{idx + 1}")
                    resolved_args.append((formal, make_in_var(aexpr, x, y + 28 * (idx + 1))))
                bid = alloc_id()
                height = max(70, 26 * (len(resolved_args) + 2))
                blk = _sub(ld_el, "block", localId=bid, executionOrderId=alloc_order(),
                           typeName=cell.callee, width="140", height=str(height))
                _sub(blk, "position", x=x + 140, y=y)
                in_vars = _sub(blk, "inputVariables")
                en_v = _sub(in_vars, "variable", formalParameter="EN")
                wire_in(en_v, refs, rel_y=18)
                for idx, (formal, ref) in enumerate(resolved_args, start=1):
                    av = _sub(in_vars, "variable", formalParameter=formal)
                    wire_in(av, [ref], rel_y=18 + idx * 20)
                _sub(blk, "inOutVariables")
                out_vars = _sub(blk, "outputVariables")
                eno_v = _sub(out_vars, "variable", formalParameter="ENO")
                _sub(_sub(eno_v, "connectionPointOut"), "relPosition", x=140, y=18)
                if cell.output is not None:
                    out_v = _sub(out_vars, "variable", formalParameter="OUT")
                    _sub(_sub(out_v, "connectionPointOut"), "relPosition", x=140, y=38)
                    oid = alloc_id()
                    out_node = _sub(ld_el, "outVariable", localId=oid, executionOrderId=alloc_order(),
                                    width="120", height="24")
                    _sub(out_node, "position", x=x + 300, y=y + 32)
                    wire_in(out_node, [(bid, "OUT")], rel_y=12)
                    _sub(out_node, "expression").text = cell.output
                    x += 440
                else:
                    x += 310
                refs = [(bid, "ENO")] if refs else []
                continue
        return refs, x

    rung_ends = []
    max_rung_x = 400
    for idx, rung in enumerate(module.rungs):
        y = 50 + idx * 110
        end_refs, end_x = emit_series(rung.cells, [left_ref], y, 90)
        rung_ends.extend(end_refs)
        max_rung_x = max(max_rung_x, end_x)

    right_id = alloc_id()
    right_rail = _sub(ld_el, "rightPowerRail", localId=right_id, executionOrderId=alloc_order(),
                      width="10", height=str(total_height))
    _sub(right_rail, "position", x=max_rung_x + 40, y=30)
    wire_in(right_rail, rung_ends, rel_y=20)

    _sub(_sub(root, "instances"), "configurations")
    return root


def _count_ld_elements(cells: list[object]) -> tuple[int, int, int]:
    contacts = coils = blocks = 0
    for cell in cells:
        if isinstance(cell, ContactCell):
            contacts += 1
        elif isinstance(cell, CoilCell):
            coils += 1
        elif isinstance(cell, (CompareCell, FbCell, CallCell)):
            blocks += 1
        elif isinstance(cell, BranchCell):
            for branch in cell.branches:
                c, o, b = _count_ld_elements(branch)
                contacts += c
                coils += o
                blocks += b
    return contacts, coils, blocks


def verify_ld_xml(ladder_path: Path, xml_path: Path, tc6_schema: Path | None = None, compose: bool = False):
    """Verify (or compose) the PLCopen TC6 <LD> XML mirror for a canonical .ladder file."""
    module = parse_ladder_source(ladder_path.read_text(encoding="utf-8"))
    case_name = ladder_path.parent.parent.name
    root = emit_plcopen_ld_xml(module, title=f"{case_name} {ladder_path.stem}")
    ET.indent(root, space="  ")
    rendered = ET.tostring(root, encoding="utf-8", xml_declaration=True) + b"\n"

    if compose:
        xml_path.write_bytes(rendered)
    elif not xml_path.is_file() or xml_path.read_bytes() != rendered:
        raise ValueError(f"Recompose {xml_path} with --compose")

    parsed = ET.fromstring(xml_path.read_bytes())
    ppx = {"p": NS}
    ld = parsed.find(f".//p:pou[@name='{module.network_name}']/p:body/p:LD", ppx)
    if ld is None:
        raise ValueError(f"{xml_path}: missing <LD> body on {module.network_name}")
    if ld.find("p:leftPowerRail", ppx) is None or ld.find("p:rightPowerRail", ppx) is None:
        raise ValueError(f"{xml_path}: missing power rails in <LD>")

    expected = [sum(vals) for vals in zip(*(_count_ld_elements(r.cells) for r in module.rungs))]
    actual = [
        len(ld.findall("p:contact", ppx)),
        len(ld.findall("p:coil", ppx)),
        len(ld.findall("p:block", ppx)),
    ]
    if actual != expected:
        raise ValueError(f"{xml_path}: <LD> element count mismatch {actual} != {expected}")

    local_ids = {el.get("localId") for el in ld if el.get("localId")}
    for conn in ld.findall(".//p:connection", ppx):
        ref_id = conn.get("refLocalId")
        if ref_id not in local_ids:
            raise ValueError(f"{xml_path}: unresolved connection refLocalId={ref_id}")

    if tc6_schema:
        run(["xmllint", "--noout", "--schema", Path(tc6_schema).resolve(), xml_path])
