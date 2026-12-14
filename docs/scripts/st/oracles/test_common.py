"""Executable contracts for shared ST diagram readers and evaluators."""

import argparse
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from diagram_builder import FbdBuilder, DrawioBuilder
from ld_xml import NS as TC6_NS, verify_ld_xml
from st_common import (read_fbd, read_fbd_helpers, read_cfc, read_grafcet, execute_network,
                       execute_grafcet, validate_diagrams, safe_expr)


def decode(value):
    if value in ("TRUE", "FALSE"):
        return value == "TRUE"
    return int(value)


class DiagramTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.directory = Path(self.temporary.name)

    def _network(self, model, scenarios, outputs):
        observed = []
        execute_network("test", model, scenarios, lambda row: row, lambda _label, _row, result: observed.append(result),
                        outputs, decode)
        return observed

    def test_fbd_stateful_multi_output(self):
        path = self.directory / "timer.xml"
        builder = FbdBuilder()
        for name, typ, initial in (("In", "BOOL", "FALSE"), ("Now", "TIME", "T#0ms"),
                                    ("PT", "TIME", "T#0ms"), ("Q", "BOOL", "FALSE"),
                                    ("ET", "TIME", "T#0ms")):
            builder.variable(name, typ, initial)
        inputs = {name: builder.source(name) for name in ("In", "Now", "PT")}
        timer = builder.block("TON", {"IN": inputs["In"], "Now": inputs["Now"], "PT": inputs["PT"]},
                              ("Q", "ET"), instance="timer")
        builder.sink("Q", timer, "Q")
        builder.sink("ET", timer, "ET")
        builder.function("Identity", "BOOL", {"Input": "BOOL"}, "Identity := Input;")
        builder.write(path)
        self.assertIn("FUNCTION Identity : BOOL", "".join(read_fbd_helpers(path)))
        model = read_fbd(path, lambda v: 0 if v.startswith("T#") else decode(v))
        scans = [("one", [{"In": True, "Now": 0, "PT": 10},
                           {"In": True, "Now": 5, "PT": 10},
                           {"In": True, "Now": 10, "PT": 10}]),
                 ("two", [{"In": True, "Now": 0, "PT": 10}])]
        self.assertEqual(self._network(model, scans, ("Q", "ET")),
                         [(False, 0), (False, 5), (True, 10), (False, 0)])
        self._schema(path)

    def test_cfc_counter_multi_output(self):
        path = self.directory / "counter.drawio"
        builder = DrawioBuilder()
        cu, pv, reset = (builder.source("CU"), builder.source("PV"), builder.source("R"))
        counter = builder.block("CTU", instance="counter", outputs=("Q", "CV"))
        builder.wire(cu, counter, "CU")
        builder.wire(pv, counter, "PV")
        builder.wire(reset, counter, "R")
        q, cv = builder.sink("Q"), builder.sink("CV")
        builder.wire(counter, q, out_port="Q")
        builder.wire(counter, cv, out_port="CV")
        builder.write(path)
        scans = [("one", [{"CU": False, "PV": 2, "R": False},
                           {"CU": True, "PV": 2, "R": False},
                           {"CU": True, "PV": 2, "R": False},
                           {"CU": False, "PV": 2, "R": False},
                           {"CU": True, "PV": 2, "R": False}])]
        self.assertEqual(self._network(read_cfc(path, decode), scans, ("Q", "CV")),
                         [(False, 0), (False, 1), (False, 1), (False, 1), (True, 2)])
        self._schema(path)

    def test_fbd_counter_and_cfc_timer(self):
        fbd_path = self.directory / "counter.xml"
        fbd = FbdBuilder()
        for name, typ, value in (("CU", "BOOL", "FALSE"), ("PV", "INT", "2"),
                                 ("R", "BOOL", "FALSE"), ("Q", "BOOL", "FALSE"),
                                 ("CV", "INT", "0")):
            fbd.variable(name, typ, value)
        sources = {name: fbd.source(name) for name in ("CU", "PV", "R")}
        counter = fbd.block("CTU", sources, ("Q", "CV"), instance="counter")
        fbd.sink("Q", counter, "Q")
        fbd.sink("CV", counter, "CV")
        fbd.write(fbd_path)
        scans = [("one", [{"CU": False, "PV": 2, "R": False},
                           {"CU": True, "PV": 2, "R": False},
                           {"CU": False, "PV": 2, "R": False},
                           {"CU": True, "PV": 2, "R": False}])]
        self.assertEqual(self._network(read_fbd(fbd_path, decode), scans, ("Q", "CV")),
                         [(False, 0), (False, 1), (False, 1), (True, 2)])
        self._schema(fbd_path)

        cfc_path = self.directory / "timer.drawio"
        cfc = DrawioBuilder()
        sources = {name: cfc.source(name) for name in ("IN", "Now", "PT")}
        timer = cfc.block("TON", instance="timer", outputs=("Q", "ET"))
        for name, source in sources.items():
            cfc.wire(source, timer, name)
        q, et = cfc.sink("Q"), cfc.sink("ET")
        cfc.wire(timer, q)
        cfc.wire(timer, et, out_port="ET")
        cfc.write(cfc_path)
        scans = [("one", [{"IN": True, "Now": 0, "PT": 10},
                           {"IN": True, "Now": 10, "PT": 10}])]
        self.assertEqual(self._network(read_cfc(cfc_path, decode), scans, ("Q", "ET")),
                         [(False, 0), (True, 10)])
        self._schema(cfc_path)

    def test_grafcet_parallel_and_simultaneous(self):
        path = self.directory / "parallel.drawio"
        builder = DrawioBuilder()
        start = builder.step("Start", True)
        left = builder.step("Left", on_entry="LeftCount := LeftCount + 1")
        right = builder.step("Right", on_entry="RightCount := RightCount + 1")
        done = builder.step("Done", on_entry="Finished := TRUE")
        builder.transition("Go", [start], [left, right])
        builder.transition("Join", [left, right], [done])
        builder.write(path)
        model = read_grafcet(path)
        self.assertEqual(model[0], {start})
        observed = []
        execute_grafcet(model, [("one", [{"Go": True, "Join": False},
                                         {"Go": False, "Join": True}])],
                        lambda row: row, lambda _label, _row, values: observed.append(values),
                        ("LeftCount", "RightCount", "Finished"),
                        {"LeftCount": 0, "RightCount": 0, "Finished": False})
        self.assertEqual(observed, [(1, 1, False), (1, 1, True)])
        self._schema(path)

    def test_simultaneous_independent_transitions(self):
        path = self.directory / "simultaneous.drawio"
        builder = DrawioBuilder()
        a, b = builder.step("A", True), builder.step("B", True)
        c, d = builder.step("C", on_entry="Count := Count + 1"), builder.step("D", on_entry="Count := Count + 1")
        builder.transition("TRUE", [a], [c])
        builder.transition("TRUE", [b], [d])
        builder.write(path)
        observed = []
        execute_grafcet(read_grafcet(path), [("one", [{}])], lambda row: row,
                        lambda _label, _row, values: observed.append(values), ("Count",), {"Count": 0})
        self.assertEqual(observed, [(2,)])

    def test_or_divergence_and_convergence(self):
        path = self.directory / "or.drawio"
        builder = DrawioBuilder()
        start = builder.step("Start", True)
        left = builder.step("Left", on_entry="Left := TRUE")
        right = builder.step("Right", on_entry="Right := TRUE")
        done = builder.step("Done", on_entry="Done := TRUE")
        builder.transition("Go", [start], [left])
        builder.transition("Go", [start], [right])
        builder.transition("Join", [left], [done])
        builder.transition("Join", [right], [done])
        builder.write(path)
        observed = []
        execute_grafcet(read_grafcet(path), [("one", [{"Go": True, "Join": False},
                                                         {"Go": False, "Join": True}])],
                        lambda row: row, lambda _label, _row, values: observed.append(values),
                        ("Left", "Right", "Done"),
                        {"Left": False, "Right": False, "Done": False})
        self.assertEqual(observed, [(True, True, False), (True, True, True)])

    def test_safe_expression_rejects_attribute_access(self):
        self.assertTrue(safe_expr("X = 3 AND Y <> 1 AND 7 MOD 2 = 1", {"X": 3, "Y": 2}))
        self.assertEqual(safe_expr("MIN(10, MAX(3, 7))", {}), 7)
        with self.assertRaises(ValueError):
            safe_expr("obj.__class__", {"obj": object()})

    def test_tof_and_tp_iec_semantics(self):
        tof_path = self.directory / "tof.drawio"
        tof = DrawioBuilder()
        sources = {name: tof.source(name) for name in ("IN", "Now", "PT")}
        block = tof.block("TOF", instance="fan", outputs=("Q", "ET"))
        for name, source in sources.items():
            tof.wire(source, block, name)
        tof.wire(block, tof.sink("Q"), out_port="Q")
        tof.wire(block, tof.sink("ET"), out_port="ET")
        tof.write(tof_path)
        tof_scans = [("one", [
            {"IN": False, "Now": 0, "PT": 10},
            {"IN": False, "Now": 5, "PT": 10},
            {"IN": True, "Now": 10, "PT": 10},
            {"IN": False, "Now": 10, "PT": 10},
            {"IN": False, "Now": 16, "PT": 10},
            {"IN": True, "Now": 18, "PT": 10},
            {"IN": False, "Now": 20, "PT": 10},
            {"IN": False, "Now": 30, "PT": 10},
            {"IN": False, "Now": 35, "PT": 10},
        ])]
        self.assertEqual(self._network(read_cfc(tof_path, decode), tof_scans, ("Q", "ET")), [
            (False, 0), (False, 0), (True, 0), (True, 0), (True, 6),
            (True, 0), (True, 0), (False, 10), (False, 10),
        ])

        tp_path = self.directory / "tp.drawio"
        tp = DrawioBuilder()
        sources = {name: tp.source(name) for name in ("IN", "Now", "PT")}
        block = tp.block("TP", instance="horn", outputs=("Q", "ET"))
        for name, source in sources.items():
            tp.wire(source, block, name)
        tp.wire(block, tp.sink("Q"), out_port="Q")
        tp.wire(block, tp.sink("ET"), out_port="ET")
        tp.write(tp_path)
        tp_scans = [("one", [
            {"IN": True, "Now": 0, "PT": 10},
            {"IN": False, "Now": 4, "PT": 10},
            {"IN": True, "Now": 6, "PT": 10},
            {"IN": True, "Now": 10, "PT": 10},
            {"IN": True, "Now": 12, "PT": 10},
            {"IN": False, "Now": 14, "PT": 10},
        ])]
        self.assertEqual(self._network(read_cfc(tp_path, decode), tp_scans, ("Q", "ET")), [
            (True, 0), (True, 4), (True, 6), (False, 10), (False, 10), (False, 0),
        ])

    def test_ld_xml_mirror_modifiers_branches_and_boxes(self):
        import xml.etree.ElementTree as ET

        ladder_src = """\
VAR_GLOBAL
    InA (st_0001) : BOOL := false;
    InB (st_0002) : BOOL := true;
    OutQ (st_0003) : BOOL := false;
    OutS (st_0004) : BOOL := false;
    Val (st_0005) : DINT := 0;
    Tmr (st_0006) : TON;
END_VAR

STRUCTURED_POU HelperAdd (st_0007) KIND FC : DINT
    VAR_INPUT
        A : DINT;
        B : DINT;
    END_VAR
    BEGIN
        #st_0008: RETURN A + B;
END_STRUCTURED_POU

NETWORK OB_MAIN
    RUNG 1 (logic):
        BRANCH @(0,0) { | | InA @(0,0) -- |/| InB @(0,1) || |P| InB @(1,0) } --
        CMP GE(Val, 1) @(0,2) -- (S) OutS @(0,3);
    RUNG 2 (timer_call):
        FB TON Tmr(PT := T#200ms) @(0,0) -- CALL HelperAdd(Val, 2) => Val @(0,1) -- ( ) OutQ @(0,2);
END_NETWORK
"""
        lad_path = self.directory / "sample.ladder"
        xml_path = self.directory / "sample.xml"
        lad_path.write_text(ladder_src, encoding="utf-8")
        verify_ld_xml(lad_path, xml_path, compose=True)
        verify_ld_xml(lad_path, xml_path, compose=False)
        self._schema(xml_path)

        ppx = {"p": TC6_NS}
        root = ET.parse(xml_path).getroot()
        ld = root.find(".//p:pou[@name='OB_MAIN']/p:body/p:LD", ppx)
        self.assertIsNotNone(ld)
        contacts = ld.findall("p:contact", ppx)
        coils = ld.findall("p:coil", ppx)
        blocks = ld.findall("p:block", ppx)
        self.assertEqual([c.get("negated") for c in contacts], ["false", "true", "false"])
        self.assertEqual([c.get("edge") for c in contacts], [None, None, "rising"])
        self.assertEqual([c.get("storage") for c in coils], ["set", None])
        self.assertEqual([b.get("typeName") for b in blocks], ["GE", "TON", "HelperAdd"])

    def _schema(self, path):
        tc6 = os.getenv("DENDRI_TC6_SCHEMA") or "/tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd"
        drawio = os.getenv("DENDRI_DRAWIO_SCHEMA")
        schema = tc6 if path.suffix == ".xml" else drawio
        if schema and Path(schema).is_file() and subprocess.run(["which", "xmllint"], capture_output=True).returncode == 0:
            args = argparse.Namespace(tc6_schema=tc6 if path.suffix == ".xml" else None,
                                      drawio_schema=drawio if path.suffix == ".drawio" else None)
            validate_diagrams(args, path, *([path] if path.suffix == ".drawio" else []))


if __name__ == "__main__":
    unittest.main()
