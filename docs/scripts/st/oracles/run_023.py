#!/usr/bin/env python3
"""Build and verify ST-023 byte-oriented RS-232 console across six views."""

import argparse
import csv
import importlib.util
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory

from diagram_builder import DrawioBuilder, FbdBuilder
from ld_xml import verify_ld_xml
from st_common import (ROOT, add_common_args, compile_native, compose_or_verify,
                       execute_grafcet, execute_network, read_cfc, read_fbd,
                       read_grafcet, roundtrip, run, stdlib_flags, trace_scenarios, translate,
                       validate_diagrams)

CASE = ROOT / "docs/scripts/st/ST-023"
STEM = "rs232-console"
BOARD_ID = "rs232_console"
SPEC = ROOT / "docs/scripts/micropython/MPY-023/uart_diag_core.py"
spec = importlib.util.spec_from_file_location("uart_diag_core_023", SPEC)
core = importlib.util.module_from_spec(spec)
spec.loader.exec_module(core)
INPUTS = ("RxByteValid", "RxByte")
OUTPUTS = ("TxLen", "TxHex", "VoltageMv", "ErrCode", "StatusLed", "ErrLed", "LineLen", "Overflowed")
BOOLEANS = {"StatusLed", "ErrLed", "Overflowed"}
HELP_BYTES = b"DIAG v1.0\r\nCMDS: HELP INFO RAW UTF8 ESC ENC BIN SET CLR\r\n"
REPLIES = {1: b"> ", 2: HELP_BYTES, 3: core._REPLIES[b"RAW"],
           4: core._REPLIES[b"UTF8"], 5: core._REPLIES[b"ESC"],
           6: core._REPLIES[b"ENC"], 7: core._REPLIES[b"BIN"],
           8: b"OK:CLR\r\n", 9: b"ERR:OVERFLOW\r\n",
           10: b"ERR:UNKNOWN\r\n", 11: b"ERR:ARG\r\n"}
COMMANDS = {b"HELP": 2, b"RAW": 3, b"UTF8": 4, b"ESC": 5,
            b"ENC": 6, b"BIN": 7, b"INFO": 12, b"CLR": 8}

DRIVER = r"""
#include <stdint.h>
#include <stdio.h>
extern uint8_t RxByteValid, RxByte;
extern uint8_t TxBuf[64], StatusLed, ErrLed, Overflowed;
extern int32_t TxLen, VoltageMv, ErrCode, LineLen;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);
int main(void) {
    unsigned valid, byte; int n;
    while ((n = scanf("%u %u", &valid, &byte)) == 2) {
        RxByteValid = valid != 0; RxByte = (uint8_t)byte;
        OB_MAIN(OB_MAIN_instance);
        printf("%d,", TxLen);
        if (TxLen == 0) putchar('-');
        else for (int i=0; i<TxLen; ++i) printf("%02X", (unsigned)TxBuf[i]);
        printf(",%d,%d,%u,%u,%d,%u\n", VoltageMv, ErrCode,
               (unsigned)StatusLed, (unsigned)ErrLed, LineLen, (unsigned)Overflowed);
    }
    return n == EOF ? 0 : 1;
}
"""


def inputs(row):
    return {"RxByteValid": row["RxByteValid"] == "1", "RxByte": int(row["RxByte"])}


def model(pins, memory):
    console = memory.setdefault("console", core.DiagnosticConsole())
    response = console.feed_byte(pins["RxByte"]) if pins["RxByteValid"] else None
    if response == core._REPLIES[b"HELP"]:
        response = HELP_BYTES
    tx = response or b""
    return {"TxLen": len(tx), "TxHex": tx.hex().upper() if tx else "-",
            "VoltageMv": console.voltage_mv, "ErrCode": console.error_code,
            "StatusLed": True, "ErrLed": console.error_code != 0,
            "LineLen": console._length, "Overflowed": console._overflow}


def expect(label, row, values):
    want = tuple(row[n] if n == "TxHex" else int(row[n]) for n in OUTPUTS)
    got = tuple(value if n == "TxHex" else int(value) for n, value in zip(OUTPUTS, values, strict=True))
    if got != want:
        raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: {got} != {want}")


def decode(value):
    if value in ("TRUE", "FALSE"): return value == "TRUE"
    if value == "-": return value
    if value.startswith(("DINT#", "BYTE#")): return int(value.split("#", 1)[1])
    try: return int(value)
    except ValueError: return value


def _function(name, result_type, inputs_, temps, body):
    lines = [f"FUNCTION {name} : {result_type}"]
    if inputs_:
        lines += ["    VAR_INPUT"] + [f"        {n} : {t};" for n, t in inputs_] + ["    END_VAR"]
    if temps:
        lines += ["    VAR_TEMP"] + [f"        {n} : {t};" for n, t in temps] + ["    END_VAR"]
    lines += body + ["END_FUNCTION"]
    return "\n".join(lines)


def source_parts():
    globals_ = ["(* Byte-oriented UART state and binary transmit storage. *)", "VAR_GLOBAL",
                "    RxByteValid : BOOL := FALSE;", "    RxByte : BYTE := BYTE#0;",
                "    LineBuf : ARRAY[0..31] OF BYTE;", "    LineLen : DINT := 0;",
                "    Overflowed : BOOL := FALSE;", "    LastWasCr : BOOL := FALSE;",
                "    TxBuf : ARRAY[0..63] OF BYTE;", "    TxLen : DINT := 0;",
                "    VoltageMv : DINT := 3300;", "    ErrCode : DINT := 0;",
                "    Mode : DINT := 1;", "    Offset : DINT := 12;",
                "    StatusLed : BOOL := TRUE;", "    ErrLed : BOOL := FALSE;", "END_VAR"]
    functions = []
    functions.append(_function("CopyDint", "DINT", [("Val", "DINT")], [], ["    RETURN Val;"]))
    functions.append(_function("AppendTx", "DINT", [("Val", "DINT")], [],
                               ["    IF TxLen < 64 THEN", "        TxBuf[TxLen] := DINT_TO_BYTE(Val);",
                                "        TxLen := TxLen + 1;", "    END_IF;", "    RETURN TxLen;"]))
    decimal = ["    Divisor := 10000;", "    Started := FALSE;",
               "    WHILE Divisor >= 1 DO", "        Digit := (Value / Divisor) MOD 10;",
               "        IF (Digit > 0) OR Started OR (Divisor = 1) THEN",
               "            Dummy := AppendTx(48 + Digit);", "            Started := TRUE;",
               "        END_IF;", "        Divisor := Divisor / 10;", "    END_WHILE;",
               "    RETURN TxLen;"]
    functions.append(_function("AppendDecimal", "DINT", [("Value", "DINT")],
                               [("Divisor", "DINT"), ("Digit", "DINT"), ("Dummy", "DINT"), ("Started", "BOOL")], decimal))
    emit = []
    for code, response in REPLIES.items():
        emit.append(f"    IF Code = {code} THEN")
        emit += [f"        TxBuf[{i}] := BYTE#{byte};" for i, byte in enumerate(response)]
        emit += [f"        TxLen := {len(response)};", "        RETURN TxLen;", "    END_IF;"]
    emit += ["    RETURN TxLen;"]
    functions.append(_function("EmitReply", "DINT", [("Code", "DINT")], [], emit))
    match = []
    for cmd, code in COMMANDS.items():
        conditions = [f"LineLen = {len(cmd)}"] + [f"LineBuf[{i}] = {byte}" for i, byte in enumerate(cmd)]
        match += ["    IF " + " AND ".join(f"({x})" for x in conditions) + f" THEN RETURN {code}; END_IF;"]
    match += ["    IF (LineLen >= 3) AND (LineBuf[0] = 83) AND (LineBuf[1] = 69) AND (LineBuf[2] = 84) THEN",
              "        IF (LineLen = 3) OR (LineBuf[3] = 32) THEN RETURN 13; END_IF;",
              "    END_IF;", "    RETURN 0;"]
    functions.append(_function("RecognizeLine", "DINT", [], [], match))
    parse = ["    IF (LineLen < 5) OR (LineLen > 9) THEN RETURN -1; END_IF;",
             "    Result := 0;", "    FOR I := 4 TO LineLen - 1 BY 1 DO",
             "        Digit := BYTE_TO_DINT(LineBuf[I]);",
             "        IF (Digit < 48) OR (Digit > 57) THEN RETURN -1; END_IF;",
             "        Result := Result * 10 + Digit - 48;", "    END_FOR;",
             "    IF Result > 5000 THEN RETURN -1; END_IF;", "    RETURN Result;"]
    functions.append(_function("ParseVoltage", "DINT", [], [("I", "DINT"), ("Digit", "DINT"), ("Result", "DINT")], parse))
    def append_bytes(data):
        return [f"    Dummy := AppendTx({byte});" for byte in data]
    info = append_bytes(b"V=") + ["    Dummy := AppendDecimal(VoltageMv);"]
    info += append_bytes(b"mV ERR=") + ["    Dummy := AppendDecimal(ErrCode);"]
    info += append_bytes(b" MODE=") + ["    Dummy := AppendDecimal(Mode);"]
    info += append_bytes(b" OFF=") + ["    Dummy := AppendDecimal(Offset);"]
    info += append_bytes(b"\r\n") + ["    RETURN TxLen;"]
    functions.append(_function("EmitInfo", "DINT", [], [("Dummy", "DINT")], info))
    set_ok = append_bytes(b"OK:V=") + ["    Dummy := AppendDecimal(VoltageMv);"] + append_bytes(b"mV\r\n") + ["    RETURN TxLen;"]
    functions.append(_function("EmitSetOk", "DINT", [], [("Dummy", "DINT")], set_ok))
    finish = ["    LineLen := 0;", "    IF Overflowed THEN", "        Overflowed := FALSE;",
              "        ErrCode := 2;", "        RETURN EmitReply(9);", "    END_IF;",
              "    IF SavedLength = 0 THEN RETURN EmitReply(1); END_IF;"]
    # Recognition needs the original line length after the receive buffer is cleared.
    finish = ["    IF Overflowed THEN", "        Overflowed := FALSE;", "        LineLen := 0;",
              "        ErrCode := 2;", "        RETURN EmitReply(9);", "    END_IF;",
              "    IF LineLen = 0 THEN RETURN EmitReply(1); END_IF;",
              "    Code := RecognizeLine();", "    LineLen := 0;",
              "    IF Code = 12 THEN RETURN EmitInfo(); END_IF;",
              "    IF Code = 13 THEN", "        Parsed := ParseVoltage();",
              "        IF Parsed < 0 THEN", "            ErrCode := 3;",
              "            RETURN EmitReply(11);", "        END_IF;",
              "        VoltageMv := Parsed;", "        ErrCode := 0;", "        RETURN EmitSetOk();",
              "    END_IF;", "    IF Code = 8 THEN ErrCode := 0; RETURN EmitReply(8); END_IF;",
              "    IF Code = 0 THEN ErrCode := 1; RETURN EmitReply(10); END_IF;",
              "    RETURN EmitReply(Code);"]
    # Parse SET before LineLen is reset; all other responses can clear immediately.
    finish = [line for line in finish if line != "    LineLen := 0;"]
    finish.insert(finish.index("    IF Code = 12 THEN RETURN EmitInfo(); END_IF;"), "    IF Code <> 13 THEN LineLen := 0; END_IF;")
    finish.insert(finish.index("        Parsed := ParseVoltage();") + 1, "        LineLen := 0;")
    functions.append(_function("FinishLine", "DINT", [], [("Code", "DINT"), ("Parsed", "DINT")], finish))
    feed = ["    TxLen := 0;", "    IF NOT Valid THEN RETURN TxLen; END_IF;",
            "    Code := BYTE_TO_DINT(Value);",
            "    IF (Code = 10) AND LastWasCr THEN", "        LastWasCr := FALSE;",
            "        RETURN TxLen;", "    END_IF;",
            "    LastWasCr := Code = 13;",
            "    IF (Code = 10) OR (Code = 13) THEN RETURN FinishLine(); END_IF;",
            "    IF Overflowed THEN RETURN TxLen; END_IF;",
            "    IF (Code = 8) OR (Code = 127) THEN",
            "        IF LineLen > 0 THEN LineLen := LineLen - 1; END_IF;",
            "    ELSIF LineLen = 32 THEN", "        Overflowed := TRUE;",
            "    ELSE", "        LineBuf[LineLen] := Value;", "        LineLen := LineLen + 1;",
            "    END_IF;", "    RETURN TxLen;"]
    functions.append(_function("FeedByte", "DINT", [("Value", "BYTE"), ("Valid", "BOOL")], [("Code", "DINT")], feed))
    step = ["    TxLen := FeedByte(RxByte, RxByteValid);",
            "    StatusLed := TRUE;", "    ErrLed := ErrCode <> 0;", "    RETURN TxLen;"]
    functions.append(_function("StepConsole", "DINT", [], [], step))
    sfc_decl = "\n\n".join(["\n".join(globals_)] + functions) + "\n"
    def native_return(match):
        name, typ, bodytext = match.group(1), match.group(2), match.group(3)
        bodytext = re.sub(r"RETURN (.*?);", lambda m: f"{name} := {m.group(1)}; RETURN;", bodytext)
        return f"FUNCTION {name} : {typ}\n{bodytext}\nEND_FUNCTION"
    native_decl = re.sub(r"FUNCTION (\w+) : (\w+)\n(.*?)\nEND_FUNCTION", native_return, sfc_decl, flags=re.S)
    native_body = "PROGRAM OB_MAIN\n    VAR_TEMP Dummy : DINT; END_VAR\n    Dummy := StepConsole();\nEND_PROGRAM\n"
    ladder_globals = "\n".join(globals_).replace("ARRAY[0..31]", "ARRAY[32]").replace("ARRAY[0..63]", "ARRAY[64]").replace("BYTE#0", "0")
    ladder_globals = ladder_globals.replace(":= FALSE", ":= false").replace(":= TRUE", ":= true")
    ladder_functions = []
    for function in functions[:-1]:
        match_ = re.match(r"FUNCTION (\w+) : (\w+)\n(.*?)\nEND_FUNCTION", function, flags=re.S)
        name, typ, content = match_.groups()
        pos = content.rfind("END_VAR")
        if pos >= 0:
            pos += len("END_VAR")
            content = content[:pos] + "\n    BEGIN" + content[pos:]
        else: content = "    BEGIN\n" + content
        content = content.replace("<>", "!=")
        content = re.sub(r"BYTE#(\d+)", r"\1", content)
        content = re.sub(r"(?<![<>!:]) = (?![=>])", " == ", content)
        content = content.replace("ARRAY[0..31]", "ARRAY[32]").replace("ARRAY[0..63]", "ARRAY[64]")
        ladder_functions.append(f"STRUCTURED_POU {name} KIND FC : {typ}\n{content}\nEND_STRUCTURED_POU")
    ladder = ladder_globals + "\n\n" + "\n\n".join(ladder_functions) + "\n\nNETWORK OB_MAIN\n"
    ladder += "    RUNG 1 (rx_byte): | | RxByteValid @(0,0) -- CALL FeedByte (RxByte, RxByteValid) => TxLen @(0,1);\n"
    ladder += "    RUNG 2 (idle_tx): |/| RxByteValid @(0,0) -- CALL CopyDint (0) => TxLen @(0,1);\n"
    ladder += "    RUNG 3 (status_lamp): (S) StatusLed @(0,0);\n"
    ladder += "    RUNG 4 (error_lamp): CMP NE(ErrCode, 0) @(0,0) -- ( ) ErrLed @(0,1);\nEND_NETWORK\n"
    sfc_decl = sfc_decl.replace("BYTE#0", "0")
    sfc_decl = re.sub(r"BYTE#(\d+)", r"DINT_TO_BYTE(\1)", sfc_decl)
    sfc = sfc_decl + "\nSFC_CHART OB_MAIN (STABILITY := FALSE)\n"
    for kind, name in (("INITIAL_STEP", "Receiving"), ("STEP", "ErrorState")):
        sfc += f"    {kind} {name}:\n        N: {{ TxLen := StepConsole(); }}\n    END_STEP\n"
    sfc += "    TRANSITION ToError FROM Receiving TO ErrorState := ErrCode <> 0;\n    END_TRANSITION\n"
    sfc += "    TRANSITION ToReceiving FROM ErrorState TO Receiving := ErrCode = 0;\n    END_TRANSITION\nEND_SFC_CHART\n"
    return native_decl, native_body, ladder, sfc


def build_diagrams():
    fbd = FbdBuilder("OB_MAIN", "ST-023 Binary RS-232 Console")
    for name in INPUTS + OUTPUTS:
        typ = "BOOL" if name in BOOLEANS or name == "RxByteValid" else "BYTE" if name == "RxByte" else "string" if name == "TxHex" else "DINT"
        fbd.variable(name, typ, "FALSE" if typ == "BOOL" else "-" if typ == "STRING" else "0")
    block = fbd.block("ConsoleCycle", {n: fbd.source(n) for n in INPUTS}, outputs=OUTPUTS, instance="ConsoleInst")
    for name in OUTPUTS: fbd.sink(name, block, port=name)
    fbd.write(CASE / f"fbd/{STEM}.xml")
    cfc = DrawioBuilder("ST-023 CFC", "st-023-cfc")
    sources = {n: cfc.source(n, "0") for n in INPUTS}
    blk = cfc.block("ConsoleCycle", instance="ConsoleInst", outputs=OUTPUTS)
    for name, node in sources.items(): cfc.wire(node, blk, port=name)
    for name in OUTPUTS: cfc.wire(blk, cfc.sink(name), out_port=name)
    cfc.write(CASE / f"cfc/{STEM}.drawio")
    graf = DrawioBuilder("ST-023 GRAFCET", "st-023-grafcet")
    recv = graf.step("Receiving", initial=True, on_scan="Tick()")
    err = graf.step("ErrorState", on_scan="Tick()")
    graf.transition("ErrCode != 0", (recv,), (err,))
    graf.transition("ErrCode == 0", (err,), (recv,))
    graf.write(CASE / f"grafcet/{STEM}.drawio")


def write_trace():
    scenarios = {
        "EMPTY_CRLF": b"\r\n", "EMPTY_LF": b"\n", "EMPTY_CR": b"\r",
        "HELP": b"HELP\r\n", "RAW": b"RAW\n", "UTF8": b"UTF8\r",
        "ESC": b"ESC\r\n", "ENC": b"ENC\n", "BIN": b"BIN\r\n",
        "INFO": b"INFO\n", "SET_INFO_CLR": b"SET 5000\rINFO\r\nSET 0\nCLR\rINFO\n",
        "BAD_SET_RETAIN": b"SET 4200\nSET 5001\rINFO\nSET 12x\nINFO\rCLR\n",
        "UNKNOWN": b"WHAT\n", "EDIT_BS_DEL": b"RAWX\b\nBINY\x7f\r\n",
        "EXACT_32": b"X" * 32 + b"\n",
        "OVERFLOW_33": b"X" * 33 + b"\b\x7f\r\nHELP\n",
        "CR_CR_LF": b"\r\r\n", "NUL_INPUT": b"\x00\n",
        "NON_UTF8_INPUT": b"\xff\x80\n",
        "CASE_SENSITIVE": b"help\n",
    }
    rows = []
    for scenario, data in scenarios.items():
        memory = {}
        for scan, byte in enumerate(data):
            pins = {"RxByteValid": True, "RxByte": byte}
            out = model(pins, memory)
            rows.append({"scenario": scenario, "scan": scan, "RxByteValid": 1,
                         "RxByte": byte} | {name: int(out[name]) if name != "TxHex" else out[name] for name in OUTPUTS})
        if scenario in ("BIN", "OVERFLOW_33"):
            out = model({"RxByteValid": False, "RxByte": 0}, memory)
            rows.append({"scenario": scenario, "scan": len(data), "RxByteValid": 0,
                         "RxByte": 0} | {name: int(out[name]) if name != "TxHex" else out[name] for name in OUTPUTS})
    with (CASE / "trace.csv").open("w", newline="", encoding="utf-8") as file:
        writer = csv.DictWriter(file, fieldnames=("scenario", "scan") + INPUTS + OUTPUTS)
        writer.writeheader(); writer.writerows(rows)


def main():
    parser = add_common_args(argparse.ArgumentParser(description=__doc__))
    parser.add_argument("--write-diagrams", action="store_true")
    args = parser.parse_args()
    if args.write_diagrams: build_diagrams(); return
    if args.compose:
        decl, body, ladder, sfc = source_parts()
        for rel, content in ((f"st/{STEM}.decl.st.inc", decl), (f"st/{STEM}.body.st.inc", body),
                             (f"ld/{STEM}.ladder", ladder), (f"sfc/{STEM}.sfc", sfc)):
            (CASE / rel).write_text(content, encoding="utf-8")
        write_trace(); build_diagrams()
    source = compose_or_verify(CASE, (STEM,), CASE / f"st/{STEM}.st", args.compose)
    verify_ld_xml(CASE / f"ld/{STEM}.ladder", CASE / f"ld/{STEM}.xml", tc6_schema=args.tc6_schema, compose=args.compose)
    if args.compose: return
    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)
    for _, rows in scenarios:
        memory = {}
        for row in rows:
            out = model(inputs(row), memory)
            expect("Reference", row, tuple(out[n] for n in OUTPUTS))
    validate_diagrams(args, CASE / f"fbd/{STEM}.xml", CASE / f"cfc/{STEM}.drawio", CASE / f"grafcet/{STEM}.drawio")
    for lang, rel in (("st", f"st/{STEM}.st"), ("ladder", f"ld/{STEM}.ladder"), ("sfc", f"sfc/{STEM}.sfc")):
        print(roundtrip(args.dendri, lang, CASE / rel), flush=True)
    print(roundtrip(args.dendri, "st", CASE / "st/probe_string_escapes.st"), flush=True)
    ld_text = translate(args.dendri, "ladder", "st", CASE / f"ld/{STEM}.ladder")
    sfc_text = translate(args.dendri, "sfc", "st", CASE / f"sfc/{STEM}.sfc")
    includes, lib = stdlib_flags(args)
    with TemporaryDirectory(prefix="st-023-") as temp:
        temp = Path(temp)
        translated = temp / "ld_as_st.st"; translated.write_text(ld_text, encoding="utf-8")
        print(roundtrip(args.dendri, "st", translated), flush=True)
        run([args.plc, *includes, "--check", source])
        exe = compile_native(args.plc, args.cc, [source], DRIVER, temp, "console", includes, lib / "libiec61131std.a")
        for _, rows in scenarios:
            data = "\n".join(f"{int(inputs(row)['RxByteValid'])} {inputs(row)['RxByte']}" for row in rows) + "\n"
            lines = run([exe], data).splitlines()
            if len(lines) != len(rows): raise ValueError("Native scan count mismatch")
            for row, line in zip(rows, lines, strict=True):
                parts = line.split(",")
                expect("ST/RuSTy", row, tuple(part if name == "TxHex" else int(part) for name, part in zip(OUTPUTS, parts, strict=True)))
        for label, code in (("LD", ld_text), ("SFC", sfc_text)):
            path = temp / f"{label.lower()}_native.st"
            path.write_text(code, encoding="utf-8")
            executable = compile_native(args.plc, args.cc, [path], DRIVER, temp, f"console_{label.lower()}", includes, lib / "libiec61131std.a")
            for _, rows in scenarios:
                data = "\n".join(f"{int(inputs(row)['RxByteValid'])} {inputs(row)['RxByte']}" for row in rows) + "\n"
                lines = run([executable], data).splitlines()
                if len(lines) != len(rows): raise ValueError(f"{label} scan count mismatch")
                for row, line in zip(rows, lines, strict=True):
                    parts = line.split(",")
                    expect(f"{label}/RuSTy", row, tuple(part if name == "TxHex" else int(part) for name, part in zip(OUTPUTS, parts, strict=True)))
    callback = lambda kind, pins, memory: model(pins, memory)
    for label, reader, path in (("FBD", read_fbd, CASE / f"fbd/{STEM}.xml"),
                                ("CFC", read_cfc, CASE / f"cfc/{STEM}.drawio")):
        execute_network(label, reader(path, decode), scenarios, inputs, expect, OUTPUTS, decode,
                        function_blocks={"ConsoleCycle": callback})
    def helpers(state, pins):
        def tick():
            state.update(model(pins, state.setdefault("_memory", {})))
            return 0
        return {"Tick": tick}
    initial = {n: "-" if n == "TxHex" else False if n in BOOLEANS else 3300 if n == "VoltageMv" else 0 for n in OUTPUTS}
    execute_grafcet(read_grafcet(CASE / f"grafcet/{STEM}.drawio"), scenarios,
                    inputs, expect, OUTPUTS, initial_state=initial, helpers_factory=helpers)
    print(f"ST-023: six views match {count} scans")


if __name__ == "__main__":
    try: main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
