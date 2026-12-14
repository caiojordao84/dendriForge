#!/usr/bin/env python3
"""Build and verify ST-022 quantized TinyML across six editable views."""

import argparse
import csv
import importlib.util
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from diagram_builder import DrawioBuilder, FbdBuilder
from ld_xml import verify_ld_xml
from st_common import (ROOT, add_common_args, compile_native, compose_or_verify,
                       execute_grafcet, execute_network, read_cfc, read_fbd,
                       read_grafcet, roundtrip, run, trace_scenarios, translate,
                       validate_diagrams)

CASE = ROOT / "docs/scripts/st/ST-022"
STEM = "tinyml-inference"
BOARD_ID = "tinyml_inference"
SPEC = ROOT / "docs/scripts/micropython/MPY-022/tinyml_core.py"
spec = importlib.util.spec_from_file_location("tinyml_core_022", SPEC)
core = importlib.util.module_from_spec(spec)
spec.loader.exec_module(core)
INPUTS = tuple(f"Feature{i}" for i in range(8)) + ("InferenceEnable", "RoundProbeInput") + tuple(f"ProbeLogit{i}" for i in range(4))
OUTPUTS = ("Logit0", "Logit1", "Logit2", "Logit3", "PredClass", "ClassBit0", "ClassBit1", "AlertLed", "InferenceCount", "RoundProbeResult", "ProbeClass")
BOOLEANS = {"ClassBit0", "ClassBit1", "AlertLed"}

DRIVER = r"""
#include <stdint.h>
#include <stdio.h>
extern int32_t Feature0, Feature1, Feature2, Feature3, Feature4, Feature5, Feature6, Feature7;
extern uint8_t InferenceEnable;
extern int32_t RoundProbeInput, ProbeLogit0, ProbeLogit1, ProbeLogit2, ProbeLogit3;
extern int32_t Logit0, Logit1, Logit2, Logit3, PredClass, InferenceCount, RoundProbeResult, ProbeClass;
extern uint8_t ClassBit0, ClassBit1, AlertLed;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);
int main(void) {
    int32_t x[8], rp, p[4]; unsigned en;
    int n;
    while ((n = scanf("%d %d %d %d %d %d %d %d %u %d %d %d %d %d",
             &x[0],&x[1],&x[2],&x[3],&x[4],&x[5],&x[6],&x[7],&en,&rp,&p[0],&p[1],&p[2],&p[3])) == 14) {
        Feature0=x[0]; Feature1=x[1]; Feature2=x[2]; Feature3=x[3];
        Feature4=x[4]; Feature5=x[5]; Feature6=x[6]; Feature7=x[7];
        InferenceEnable=en!=0; RoundProbeInput=rp;
        ProbeLogit0=p[0]; ProbeLogit1=p[1]; ProbeLogit2=p[2]; ProbeLogit3=p[3];
        OB_MAIN(OB_MAIN_instance);
        printf("%d,%d,%d,%d,%d,%u,%u,%u,%d,%d,%d\n",Logit0,Logit1,Logit2,Logit3,PredClass,
               (unsigned)ClassBit0,(unsigned)ClassBit1,(unsigned)AlertLed,InferenceCount,RoundProbeResult,ProbeClass);
    }
    return n == EOF ? 0 : 1;
}
"""


def model(pins, memory):
    memory.setdefault("count", 0)
    memory.setdefault("logits", (0, 0, 0, 0))
    memory.setdefault("class", 0)
    if pins["InferenceEnable"]:
        result = core.run_inference(tuple(pins[f"Feature{i}"] for i in range(8)))
        memory["logits"] = result.logits
        memory["class"] = result.predicted
        memory["count"] += 1
    cls = memory["class"]
    return dict(zip(OUTPUTS, (*memory["logits"], cls, bool(cls & 1), bool(cls & 2),
                              cls in (1, 2), memory["count"],
                              core.requantize_round(pins["RoundProbeInput"], 7),
                              core.classify(tuple(pins[f"ProbeLogit{i}"] for i in range(4))))))


def inputs(row):
    return {name: (row[name] == "1" if name == "InferenceEnable" else int(row[name])) for name in INPUTS}


def decode(value):
    if value in ("TRUE", "FALSE"):
        return value == "TRUE"
    if value.startswith("DINT#"):
        return int(value.split("#", 1)[1])
    return int(value)


def expect(label, row, values):
    want = tuple(int(row[name]) for name in OUTPUTS)
    got = tuple(int(value) for value in values)
    if got != want:
        raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: {got} != {want}")


def make_sources():
    globals_ = ["(* Signed integer inference inputs, retained state, and exact static tables. *)",
                "VAR_GLOBAL CONSTANT", "    SCALE_SHIFT_1 : DINT := 7;", "    SCALE_SHIFT_2 : DINT := 7;",
                "END_VAR", "VAR_GLOBAL"]
    globals_ += [f"    {name} : DINT := 0;" for name in INPUTS if name != "InferenceEnable"]
    globals_ += ["    InferenceEnable : BOOL := TRUE;"]
    globals_ += [f"    {name} : {'BOOL' if name in BOOLEANS else 'DINT'} := {'FALSE' if name in BOOLEANS else '0'};" for name in OUTPUTS]
    globals_ += ["    W1 : ARRAY[0..47] OF DINT;", "    B1 : ARRAY[0..5] OF DINT;",
                 "    W2 : ARRAY[0..23] OF DINT;", "    B2 : ARRAY[0..3] OF DINT;",
                 "    FeatureVec : ARRAY[0..7] OF DINT;", "    Hidden : ARRAY[0..5] OF DINT;",
                 "    Logits : ARRAY[0..3] OF DINT;", "    TablesReady : BOOL := FALSE;", "END_VAR"]
    helpers = ["(* Round signed accumulators to nearest with half ties away from zero. *)",
               "FUNCTION RequantizeRound : DINT", "    VAR_INPUT Acc : DINT; Shift : DINT; END_VAR",
               "    VAR_TEMP Half : DINT; Divisor : DINT; I : DINT; END_VAR",
               "    Half := 1;", "    FOR I := 1 TO Shift - 1 BY 1 DO Half := Half * 2; END_FOR;",
               "    Divisor := Half * 2;",
               "    IF Acc >= 0 THEN RETURN (Acc + Half) / Divisor; END_IF;",
               "    RETURN -(((-Acc) + Half) / Divisor);", "END_FUNCTION",
               "FUNCTION Classify4 : DINT",
               "    VAR_INPUT Y0 : DINT; Y1 : DINT; Y2 : DINT; Y3 : DINT; END_VAR",
               "    VAR_TEMP Best : DINT; Idx : DINT; END_VAR",
               "    Best := Y0; Idx := 0;",
               "    IF Y1 > Best THEN Best := Y1; Idx := 1; END_IF;",
               "    IF Y2 > Best THEN Best := Y2; Idx := 2; END_IF;",
               "    IF Y3 > Best THEN Idx := 3; END_IF;",
               "    RETURN Idx;", "END_FUNCTION",
               "FUNCTION NextCount : DINT", "    VAR_INPUT Val : DINT; END_VAR",
               "    RETURN Val + 1;", "END_FUNCTION",
               "FUNCTION CopyDint : DINT", "    VAR_INPUT Val : DINT; END_VAR",
               "    RETURN Val;", "END_FUNCTION"]
    init = ["    IF NOT TablesReady THEN"]
    for name, vals in (("W1", sum((list(row) for row in core.W1), [])), ("B1", core.B1),
                       ("W2", sum((list(row) for row in core.W2), [])), ("B2", core.B2)):
        init += [f"        {name}[{i}] := {v};" for i, v in enumerate(vals)]
    init += ["        TablesReady := TRUE;", "    END_IF;"]
    network = ["(* Compute the exact 8 to 6 ReLU to 4 quantized network. *)",
               "FUNCTION ComputeNetwork : DINT", "    VAR_TEMP J : DINT; I : DINT; K : DINT; Acc : DINT; Q : DINT; END_VAR"]
    network += init
    network += [f"    FeatureVec[{i}] := Feature{i};" for i in range(8)]
    network += ["    FOR J := 0 TO 5 BY 1 DO", "        Acc := B1[J];",
                "        FOR I := 0 TO 7 BY 1 DO",
                "            Acc := Acc + W1[J * 8 + I] * FeatureVec[I];",
                "        END_FOR;", "        Q := RequantizeRound(Acc, SCALE_SHIFT_1);",
                "        IF Q < 0 THEN Q := 0; END_IF;",
                "        IF Q > 127 THEN Q := 127; END_IF;",
                "        Hidden[J] := Q;", "    END_FOR;",
                "    FOR K := 0 TO 3 BY 1 DO", "        Acc := B2[K];",
                "        FOR J := 0 TO 5 BY 1 DO",
                "            Acc := Acc + W2[K * 6 + J] * Hidden[J];",
                "        END_FOR;", "        Q := RequantizeRound(Acc, SCALE_SHIFT_2);",
                "        IF Q < -128 THEN Q := -128; END_IF;",
                "        IF Q > 127 THEN Q := 127; END_IF;",
                "        Logits[K] := Q;", "    END_FOR;",
                "    Logit0 := Logits[0]; Logit1 := Logits[1];",
                "    Logit2 := Logits[2]; Logit3 := Logits[3];",
                "    RETURN Classify4(Logit0, Logit1, Logit2, Logit3);", "END_FUNCTION"]
    helpers += network
    step = ["FUNCTION StepInference : DINT", "    IF InferenceEnable THEN",
            "        PredClass := ComputeNetwork();", "        InferenceCount := NextCount(InferenceCount);",
            "    END_IF;", "    ClassBit0 := (PredClass MOD 2) = 1;",
            "    ClassBit1 := PredClass >= 2;",
            "    AlertLed := (PredClass = 1) OR (PredClass = 2);",
            "    RoundProbeResult := RequantizeRound(RoundProbeInput, SCALE_SHIFT_1);",
            "    ProbeClass := Classify4(ProbeLogit0, ProbeLogit1, ProbeLogit2, ProbeLogit3);",
            "    RETURN PredClass;", "END_FUNCTION"]
    helpers += step
    import re
    helpers = [re.sub(r"(VAR_INPUT|VAR_TEMP) (.*?) END_VAR",
                      lambda m: m.group(1) + "\n" + "\n".join("        " + part.strip() + ";" for part in m.group(2).split(";") if part.strip()) + "\n    END_VAR",
                      line) for line in helpers]
    sfc_decl = "\n".join(globals_ + [""] + helpers + [""]) + "\n"
    def native_return(match):
        name, typ, bodytext = match.group(1), match.group(2), match.group(3)
        bodytext = re.sub(r"RETURN (.*?);", lambda m: f"{name} := {m.group(1)}; RETURN;", bodytext)
        return f"FUNCTION {name} : {typ}\n{bodytext}\nEND_FUNCTION"
    decl = re.sub(r"FUNCTION (\w+) : (\w+)\n(.*?)\nEND_FUNCTION", native_return, sfc_decl, flags=re.S)
    body = "PROGRAM OB_MAIN\n    VAR_TEMP Dummy : DINT; END_VAR\n    Dummy := StepInference();\nEND_PROGRAM\n"
    ladder_globals = [line.replace("ARRAY[0..47]", "ARRAY[48]").replace("ARRAY[0..5]", "ARRAY[6]").replace("ARRAY[0..23]", "ARRAY[24]").replace("ARRAY[0..3]", "ARRAY[4]").replace("ARRAY[0..7]", "ARRAY[8]") for line in globals_]
    ladder_globals = [line.replace(":= FALSE", ":= false").replace(":= TRUE", ":= true") for line in ladder_globals]
    ladder_helpers = "\n".join(helpers[:-len(step)]).replace("<>", "!=").replace(":= FALSE", ":= false").replace(":= TRUE", ":= true")
    # Ladder supports algorithmic FC bodies, while every gate, count, and lamp stays in a rung.
    def fc_to_ladder(match):
        name, typ, bodytext = match.group(1), match.group(2), match.group(3)
        bodytext = re.sub(r"\bARRAY\[0\.\.([0-9]+)\]", lambda m: f"ARRAY[{int(m.group(1))+1}]", bodytext)
        pos = bodytext.rfind("END_VAR")
        if pos >= 0:
            pos += len("END_VAR")
            bodytext = bodytext[:pos] + "\n    BEGIN" + bodytext[pos:]
        else:
            bodytext = "    BEGIN\n" + bodytext
        lines = bodytext.splitlines()
        return f"STRUCTURED_POU {name} KIND FC : {typ}\n" + "\n".join(lines) + "\nEND_STRUCTURED_POU"
    ladder_helpers = re.sub(r"FUNCTION (\w+) : (\w+)\n(.*?)\nEND_FUNCTION", fc_to_ladder, ladder_helpers, flags=re.S)
    ladder_helpers = re.sub(r"(?m)^    (?!VAR_|END_VAR)(.*;)$", r"    \1", ladder_helpers)
    # The Ladder frontend accepts unnumbered ST statements in helper bodies.
    ladder = "\n".join(ladder_globals) + "\n\n" + ladder_helpers + "\n\nNETWORK OB_MAIN\n    VAR Dummy : DINT := 0; END_VAR\n"
    ladder += "    RUNG 1 (inference_gate): | | InferenceEnable @(0,0) -- CALL ComputeNetwork () => PredClass @(0,1);\n"
    ladder += "    RUNG 2 (inference_count): | | InferenceEnable @(0,0) -- CALL NextCount (InferenceCount) => InferenceCount @(0,1);\n"
    ladder += "    RUNG 3 (class_bit_zero): BRANCH @(0,0) { CMP EQ(PredClass, 1) @(0,1) || CMP EQ(PredClass, 3) @(1,1) } -- ( ) ClassBit0 @(0,2);\n"
    ladder += "    RUNG 4 (class_bit_one): CMP GE(PredClass, 2) @(0,0) -- ( ) ClassBit1 @(0,1);\n"
    ladder += "    RUNG 5 (anomaly_lamp): BRANCH @(0,0) { CMP EQ(PredClass, 1) @(0,1) || CMP EQ(PredClass, 2) @(1,1) } -- ( ) AlertLed @(0,2);\n"
    ladder += "    RUNG 6 (round_probe): CALL RequantizeRound (RoundProbeInput, SCALE_SHIFT_1) => RoundProbeResult @(0,0);\n"
    ladder += "    RUNG 7 (tie_probe): CALL Classify4 (ProbeLogit0, ProbeLogit1, ProbeLogit2, ProbeLogit3) => ProbeClass @(0,0);\nEND_NETWORK\n"
    sfc = sfc_decl + "\nSFC_CHART OB_MAIN (STABILITY := FALSE)\n"
    for kind, name in (("INITIAL_STEP", "Ready"), ("STEP", "Running")):
        sfc += f"    {kind} {name}:\n        N: {{ PredClass := StepInference(); }}\n    END_STEP\n"
    sfc += "    TRANSITION BeginInference FROM Ready TO Running := InferenceEnable;\n    END_TRANSITION\n"
    sfc += "    TRANSITION WaitForInput FROM Running TO Ready := NOT InferenceEnable;\n    END_TRANSITION\nEND_SFC_CHART\n"
    return decl, body, ladder, sfc


def build_diagrams():
    fbd = FbdBuilder("OB_MAIN", "ST-022 Quantized TinyML Inference")
    for name in INPUTS + OUTPUTS:
        typ = "BOOL" if name in BOOLEANS or name == "InferenceEnable" else "DINT"
        fbd.variable(name, typ, "FALSE" if typ == "BOOL" else "0")
    block = fbd.block("TinyMlCycle", {n: fbd.source(n) for n in INPUTS}, outputs=OUTPUTS, instance="TinyMlInst")
    for name in OUTPUTS:
        fbd.sink(name, block, port=name)
    fbd.write(CASE / f"fbd/{STEM}.xml")
    cfc = DrawioBuilder("ST-022 CFC", "st-022-cfc")
    sources = {n: cfc.source(n, "0") for n in INPUTS}
    blk = cfc.block("TinyMlCycle", instance="TinyMlInst", outputs=OUTPUTS)
    for name, node in sources.items():
        cfc.wire(node, blk, port=name)
    for name in OUTPUTS:
        cfc.wire(blk, cfc.sink(name), out_port=name)
    cfc.write(CASE / f"cfc/{STEM}.drawio")
    graf = DrawioBuilder("ST-022 GRAFCET", "st-022-grafcet")
    ready = graf.step("Ready", initial=True, on_scan="Tick()")
    running = graf.step("Running", on_scan="Tick()")
    graf.transition("InferenceEnable", (ready,), (running,))
    graf.transition("NOT InferenceEnable", (running,), (ready,))
    graf.write(CASE / f"grafcet/{STEM}.drawio")


def write_trace():
    rows = []
    vectors = [("GV_NORMAL", core.GV_NORMAL[0]), ("GV_ANOMALY_1", core.GV_ANOMALY_1[0]),
               ("GV_ANOMALY_2", core.GV_ANOMALY_2[0]), ("GV_NOISE", core.GV_NOISE[0]),
               ("EXTREME_NEG", (-128,) * 8), ("EXTREME_POS", (127,) * 8)]
    cases = [(name, [(x, True, 0, (0, 0, 0, 0))]) for name, x in vectors]
    cases += [("ROUND_BOUNDARY", [(core.GV_NORMAL[0], True, r, (5, 5, 4, 0)) for r in (63, 64, -63, -64)])]
    cases += [("TIE_BREAK", [(core.GV_NOISE[0], True, 0, p) for p in ((7, 7, 7, 7), (0, 9, 9, 1), (-1, -2, 4, 4))])]
    cases += [("HOLD", [(core.GV_NORMAL[0], True, 0, (0, 0, 0, 0)),
                        (core.GV_ANOMALY_1[0], False, -64, (2, 2, 1, 0)),
                        (core.GV_ANOMALY_2[0], True, 64, (0, 1, 1, 0))])]
    for scenario, scans in cases:
        memory = {}
        for scan, (x, en, rp, probe) in enumerate(scans):
            pins = {f"Feature{i}": v for i, v in enumerate(x)} | {"InferenceEnable": en, "RoundProbeInput": rp} | {f"ProbeLogit{i}": v for i, v in enumerate(probe)}
            result = model(pins, memory)
            rows.append({"scenario": scenario, "scan": scan} | {n: int(pins[n]) for n in INPUTS} | {n: int(result[n]) for n in OUTPUTS})
    with (CASE / "trace.csv").open("w", newline="", encoding="utf-8") as file:
        writer = csv.DictWriter(file, fieldnames=("scenario", "scan") + INPUTS + OUTPUTS)
        writer.writeheader(); writer.writerows(rows)


def main():
    parser = add_common_args(argparse.ArgumentParser(description=__doc__))
    parser.add_argument("--write-diagrams", action="store_true")
    args = parser.parse_args()
    if args.write_diagrams:
        build_diagrams(); return
    if args.compose:
        decl, body, ladder, sfc = make_sources()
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
            result = model(inputs(row), memory)
            expect("Reference", row, tuple(result[n] for n in OUTPUTS))
    validate_diagrams(args, CASE / f"fbd/{STEM}.xml", CASE / f"cfc/{STEM}.drawio", CASE / f"grafcet/{STEM}.drawio")
    for lang, rel in (("st", f"st/{STEM}.st"), ("ladder", f"ld/{STEM}.ladder"),
                      ("sfc", f"sfc/{STEM}.sfc")):
        print(roundtrip(args.dendri, lang, CASE / rel), flush=True)
    probe = subprocess.run([str(args.dendri), "roundtrip", "--lang", "st", str(CASE / "st/probe_sint_tables.st")],
                           capture_output=True, text=True, check=False)
    if probe.returncode == 0 or "ERR_TOML_SYNTAX" not in probe.stderr:
        raise ValueError("SINT constant array boundary changed; inspect the isolated probe")
    run([args.plc, "--check", CASE / "st/probe_sint_tables.st"])
    ld_text = translate(args.dendri, "ladder", "st", CASE / f"ld/{STEM}.ladder")
    sfc_text = translate(args.dendri, "sfc", "st", CASE / f"sfc/{STEM}.sfc")
    with TemporaryDirectory(prefix="st-022-") as temp:
        temp = Path(temp)
        translated = temp / "ld_as_st.st"; translated.write_text(ld_text, encoding="utf-8")
        print(roundtrip(args.dendri, "st", translated), flush=True)
        run([args.plc, "--check", source])
        exe = compile_native(args.plc, args.cc, [source], DRIVER, temp, "tinyml")
        for _, rows in scenarios:
            data = "\n".join(" ".join(str(int(inputs(row)[n])) for n in INPUTS) for row in rows) + "\n"
            lines = run([exe], data).splitlines()
            if len(lines) != len(rows): raise ValueError("Native scan count mismatch")
            for row, line in zip(rows, lines, strict=True):
                expect("ST/RuSTy", row, tuple(int(x) for x in line.split(",")))
        for label, code in (("LD", ld_text), ("SFC", sfc_text)):
            path = temp / f"{label.lower()}_native.st"
            path.write_text(code, encoding="utf-8")
            executable = compile_native(args.plc, args.cc, [path], DRIVER, temp, f"tinyml_{label.lower()}")
            for _, rows in scenarios:
                data = "\n".join(" ".join(str(int(inputs(row)[n])) for n in INPUTS) for row in rows) + "\n"
                lines = run([executable], data).splitlines()
                if len(lines) != len(rows): raise ValueError(f"{label} scan count mismatch")
                for row, line in zip(rows, lines, strict=True):
                    expect(f"{label}/RuSTy", row, tuple(int(x) for x in line.split(",")))
    callback = lambda kind, pins, memory: model(pins, memory)
    for label, reader, path in (("FBD", read_fbd, CASE / f"fbd/{STEM}.xml"),
                                ("CFC", read_cfc, CASE / f"cfc/{STEM}.drawio")):
        execute_network(label, reader(path, decode), scenarios, inputs, expect, OUTPUTS, decode,
                        function_blocks={"TinyMlCycle": callback})
    def helpers(state, pins):
        def tick():
            state.update(model(pins, state.setdefault("_memory", {})))
            return 0
        return {"Tick": tick}
    execute_grafcet(read_grafcet(CASE / f"grafcet/{STEM}.drawio"), scenarios,
                    inputs, expect, OUTPUTS, initial_state={n: False if n in BOOLEANS else 0 for n in OUTPUTS}, helpers_factory=helpers)
    print(f"ST-022: six views match {count} scans")


if __name__ == "__main__":
    try: main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
