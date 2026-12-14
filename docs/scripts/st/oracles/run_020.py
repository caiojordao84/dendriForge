#!/usr/bin/env python3
"""Verify ST-020 multi-channel hydraulic sensor node across six views."""

import argparse
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from diagram_builder import DrawioBuilder, FbdBuilder
from ld_xml import verify_ld_xml
from st_common import (
    ROOT,
    add_common_args,
    compile_native,
    compose_or_verify,
    execute_grafcet,
    execute_network,
    read_cfc,
    read_fbd,
    read_grafcet,
    roundtrip,
    run,
    trace_scenarios,
    translate,
    validate_diagrams,
)

CASE = ROOT / "docs/scripts/st/ST-020"
PINS = ("NowMs", "ResetCmd", "RawTemp", "RawPress", "RawCurr")
OUTPUTS = (
    "SampledThisScan",
    "TempAvg",
    "TempC",
    "TempCount",
    "TempLowAlarm",
    "TempHighAlarm",
    "TempFault",
    "PressAvg",
    "PressBar",
    "PressCount",
    "PressLowAlarm",
    "PressHighAlarm",
    "PressFault",
    "CurrAvg",
    "CurrA",
    "CurrCount",
    "CurrLowAlarm",
    "CurrHighAlarm",
    "CurrFault",
    "AnyProcessAlarm",
    "AnySensorFault",
)

DRIVER = r"""
#include <stdint.h>
#include <stdio.h>

extern int32_t NowMs, RawTemp, RawPress, RawCurr;
extern uint8_t ResetCmd, SampledThisScan;
extern int32_t TempAvg, TempC, TempCount;
extern uint8_t TempLowAlarm, TempHighAlarm, TempFault;
extern int32_t PressAvg, PressBar, PressCount;
extern uint8_t PressLowAlarm, PressHighAlarm, PressFault;
extern int32_t CurrAvg, CurrA, CurrCount;
extern uint8_t CurrLowAlarm, CurrHighAlarm, CurrFault;
extern uint8_t AnyProcessAlarm, AnySensorFault;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    int32_t now_ms, rt, rp, rc;
    unsigned rst;
    int fields;
    while ((fields = scanf("%d %u %d %d %d", &now_ms, &rst, &rt, &rp, &rc)) == 5) {
        NowMs = now_ms;
        ResetCmd = rst != 0;
        RawTemp = rt;
        RawPress = rp;
        RawCurr = rc;
        OB_MAIN(OB_MAIN_instance);
        printf("%u,%d,%d,%d,%u,%u,%u,%d,%d,%d,%u,%u,%u,%d,%d,%d,%u,%u,%u,%u,%u\n",
               (unsigned)SampledThisScan,
               TempAvg, TempC, TempCount,
               (unsigned)TempLowAlarm, (unsigned)TempHighAlarm, (unsigned)TempFault,
               PressAvg, PressBar, PressCount,
               (unsigned)PressLowAlarm, (unsigned)PressHighAlarm, (unsigned)PressFault,
               CurrAvg, CurrA, CurrCount,
               (unsigned)CurrLowAlarm, (unsigned)CurrHighAlarm, (unsigned)CurrFault,
               (unsigned)AnyProcessAlarm, (unsigned)AnySensorFault);
    }
    return fields == EOF ? 0 : 1;
}
"""


def decode(text):
    if text in ("TRUE", "FALSE"):
        return text == "TRUE"
    if text.startswith("DINT#"):
        return int(text.split("#", 1)[1])
    return int(text)


def read_inputs(row):
    return {
        "NowMs": int(row["now_ms"]),
        "ResetCmd": row["reset_cmd"] == "1",
        "RawTemp": int(row["raw_temp"]),
        "RawPress": int(row["raw_press"]),
        "RawCurr": int(row["raw_curr"]),
    }


def _trunc_div(a, b):
    return int(a / b)


class _ChannelModel:
    def __init__(self, raw_min, raw_max, low_th, high_th, num, den):
        self.raw_min = raw_min
        self.raw_max = raw_max
        self.low_th = low_th
        self.high_th = high_th
        self.num = num
        self.den = den
        self.reset()

    def reset(self):
        self.buf = [0, 0, 0, 0]
        self.head = 0
        self.count = 0
        self.sum = 0
        self.avg = 0
        self.eng = 0
        self.low_alarm = False
        self.high_alarm = False
        self.fault = False

    def push(self, raw_val):
        if raw_val < self.raw_min or raw_val > self.raw_max:
            self.fault = True
        else:
            self.fault = False
            if self.count < 4:
                self.buf[self.head] = raw_val
                self.sum += raw_val
                self.count += 1
            else:
                old = self.buf[self.head]
                self.buf[self.head] = raw_val
                self.sum = self.sum - old + raw_val
            self.head = (self.head + 1) % 4
            self.avg = _trunc_div(self.sum, self.count)
            self.eng = _trunc_div(self.avg * self.num, self.den)
        self.low_alarm = self.count > 0 and self.avg <= self.low_th
        self.high_alarm = self.count > 0 and self.avg >= self.high_th


def hydraulic_step(pins, memory):
    if "channels" not in memory:
        memory["last_sample_ms"] = -20
        memory["sampled"] = False
        memory["channels"] = (
            _ChannelModel(0, 1200, 150, 750, 1, 10),
            _ChannelModel(0, 2500, 500, 2000, 1, 10),
            _ChannelModel(0, 2500, 100, 1500, 1, 100),
        )
    ch0, ch1, ch2 = memory["channels"]
    cur_ms = int(pins["NowMs"])
    rst = bool(pins["ResetCmd"])
    rt = int(pins["RawTemp"])
    rp = int(pins["RawPress"])
    rc = int(pins["RawCurr"])

    if rst:
        ch0.reset()
        ch1.reset()
        ch2.reset()
        memory["last_sample_ms"] = cur_ms
        memory["sampled"] = False
    elif cur_ms - memory["last_sample_ms"] < 20:
        memory["sampled"] = False
    else:
        memory["sampled"] = True
        memory["last_sample_ms"] = cur_ms
        ch0.push(rt)
        ch1.push(rp)
        ch2.push(rc)

    any_proc = (
        ch0.low_alarm
        or ch0.high_alarm
        or ch1.low_alarm
        or ch1.high_alarm
        or ch2.low_alarm
        or ch2.high_alarm
    )
    any_fault = ch0.fault or ch1.fault or ch2.fault
    return {
        "SampledThisScan": memory["sampled"],
        "TempAvg": ch0.avg,
        "TempC": ch0.eng,
        "TempCount": ch0.count,
        "TempLowAlarm": ch0.low_alarm,
        "TempHighAlarm": ch0.high_alarm,
        "TempFault": ch0.fault,
        "PressAvg": ch1.avg,
        "PressBar": ch1.eng,
        "PressCount": ch1.count,
        "PressLowAlarm": ch1.low_alarm,
        "PressHighAlarm": ch1.high_alarm,
        "PressFault": ch1.fault,
        "CurrAvg": ch2.avg,
        "CurrA": ch2.eng,
        "CurrCount": ch2.count,
        "CurrLowAlarm": ch2.low_alarm,
        "CurrHighAlarm": ch2.high_alarm,
        "CurrFault": ch2.fault,
        "AnyProcessAlarm": any_proc,
        "AnySensorFault": any_fault,
    }


def expect(label, row, values):
    want = tuple(
        int(row[k])
        for k in (
            "sampled",
            "temp_avg",
            "temp_c",
            "temp_count",
            "temp_low",
            "temp_high",
            "temp_fault",
            "press_avg",
            "press_bar",
            "press_count",
            "press_low",
            "press_high",
            "press_fault",
            "curr_avg",
            "curr_a",
            "curr_count",
            "curr_low",
            "curr_high",
            "curr_fault",
            "any_proc",
            "any_fault",
        )
    )
    got = tuple(int(bool(v)) if isinstance(v, bool) else int(v) for v in values)
    if got != want:
        raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: {got} != {want}")


def check_model(scenarios):
    for _, rows in scenarios:
        memory = {}
        for row in rows:
            out = hydraulic_step(read_inputs(row), memory)
            expect("Reference model", row, tuple(out[name] for name in OUTPUTS))


def check_native(args, source, scenarios, directory):
    exe = compile_native(args.plc, args.cc, [source], DRIVER, directory, "hydraulic_node")
    for _, rows in scenarios:
        samples = "\n".join(
            f"{r['now_ms']} {r['reset_cmd']} {r['raw_temp']} {r['raw_press']} {r['raw_curr']}"
            for r in rows
        ) + "\n"
        lines = run([exe], samples).splitlines()
        if len(lines) != len(rows):
            raise ValueError("Native scan count mismatch")
        for row, line in zip(rows, lines, strict=True):
            expect("ST/RuSTy", row, tuple(int(part) for part in line.split(",")))


def build_diagrams(fbd_path, cfc_path, grafcet_path):
    """Build editable FBD (PLCopen TC6), CFC, and GRAFCET diagrams for ST-020."""
    fbd = FbdBuilder("OB_MAIN", "ST-020 Multi-Channel Hydraulic Sensor Node")
    inits = {
        "NowMs": ("DINT", "0"),
        "ResetCmd": ("BOOL", "FALSE"),
        "RawTemp": ("DINT", "450"),
        "RawPress": ("DINT", "1200"),
        "RawCurr": ("DINT", "800"),
    }
    for name in PINS:
        typ, init = inits[name]
        fbd.variable(name, typ, init)
    for name in OUTPUTS:
        is_bool = name.endswith(("Alarm", "Fault", "Scan"))
        fbd.variable(name, "BOOL" if is_bool else "DINT", "FALSE" if is_bool else "0")
    sources = {pin: fbd.source(pin) for pin in PINS}
    blk = fbd.block("HydraulicNodeCtrl", sources, outputs=OUTPUTS, instance="HydraulicInst")
    for name in OUTPUTS:
        fbd.sink(name, blk, port=name)
    fbd.write(fbd_path)

    cfc = DrawioBuilder("ST-020 CFC", "st-020-cfc")
    cfc_sources = {pin: cfc.source(pin, "0") for pin in PINS}
    cfc_blk = cfc.block("HydraulicNodeCtrl", instance="HydraulicInst", outputs=OUTPUTS)
    for pin, src_id in cfc_sources.items():
        cfc.wire(src_id, cfc_blk, port=pin)
    for name in OUTPUTS:
        sink_id = cfc.sink(name)
        cfc.wire(cfc_blk, sink_id, out_port=name)
    cfc.write(cfc_path)

    graf = DrawioBuilder("ST-020 GRAFCET", "st-020-grafcet")
    s_idle = graf.step("IdleReset", initial=True, on_scan="Tick()")
    s_mon = graf.step("Monitoring", on_scan="Tick()")
    s_alarm = graf.step("Alarming", on_scan="Tick()")
    s_fault = graf.step("SensorFaulted", on_scan="Tick()")
    transitions = [
        (s_idle, s_fault, "AnySensorFault AND NOT ResetCmd"),
        (s_idle, s_alarm, "AnyProcessAlarm AND NOT AnySensorFault AND NOT ResetCmd"),
        (s_idle, s_mon, "(TempCount > 0) AND NOT AnyProcessAlarm AND NOT AnySensorFault AND NOT ResetCmd"),
        (s_mon, s_fault, "AnySensorFault AND NOT ResetCmd"),
        (s_mon, s_alarm, "AnyProcessAlarm AND NOT AnySensorFault AND NOT ResetCmd"),
        (s_mon, s_idle, "ResetCmd"),
        (s_alarm, s_fault, "AnySensorFault AND NOT ResetCmd"),
        (s_alarm, s_mon, "NOT AnyProcessAlarm AND NOT AnySensorFault AND NOT ResetCmd"),
        (s_alarm, s_idle, "ResetCmd"),
        (s_fault, s_mon, "NOT AnySensorFault AND NOT AnyProcessAlarm AND NOT ResetCmd"),
        (s_fault, s_alarm, "NOT AnySensorFault AND AnyProcessAlarm AND NOT ResetCmd"),
        (s_fault, s_idle, "ResetCmd"),
    ]
    for src, dst, cond in transitions:
        graf.transition(cond, (src,), (dst,))
    graf.write(grafcet_path)


def main():
    parser = add_common_args(argparse.ArgumentParser(description=__doc__))
    parser.add_argument("--write-diagrams", action="store_true")
    args = parser.parse_args()

    fbd = CASE / "fbd/hydraulic-node.xml"
    cfc = CASE / "cfc/hydraulic-node.drawio"
    grafcet = CASE / "grafcet/hydraulic-node.drawio"
    if args.write_diagrams:
        fbd.parent.mkdir(parents=True, exist_ok=True)
        cfc.parent.mkdir(parents=True, exist_ok=True)
        grafcet.parent.mkdir(parents=True, exist_ok=True)
        build_diagrams(fbd, cfc, grafcet)
        return

    source = compose_or_verify(CASE, ("hydraulic-node",), CASE / "st/hydraulic-node.st", args.compose)
    tc6_schema = Path(args.tc6_schema) if args.tc6_schema else None
    verify_ld_xml(
        CASE / "ld/hydraulic-node.ladder",
        CASE / "ld/hydraulic-node.xml",
        tc6_schema=tc6_schema,
        compose=args.compose,
    )
    if args.compose:
        return

    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)
    check_model(scenarios)
    validate_diagrams(args, fbd, cfc, grafcet)

    for lang, path in (
        ("st", source),
        ("ladder", CASE / "ld/hydraulic-node.ladder"),
        ("sfc", CASE / "sfc/hydraulic-node.sfc"),
        ("st", CASE / "st/probe_oop_extends.st"),
    ):
        print(roundtrip(args.dendri.resolve(), lang, path), flush=True)

    ld_st_text = translate(args.dendri.resolve(), "ladder", "st", CASE / "ld/hydraulic-node.ladder")
    with TemporaryDirectory(prefix="st-020-") as tmpdir:
        directory = Path(tmpdir)
        ld_st = directory / "ld_as_st.st"
        ld_st.write_text(ld_st_text, encoding="utf-8")
        print(roundtrip(args.dendri.resolve(), "st", ld_st), flush=True)
        run([args.plc, "--check", str(source)])
        check_native(args, source, scenarios, directory)
        print(f"ST/RuSTy: circular window, rational scale, and fault retention match {count} scans")

    callback = lambda kind, pins, memory: hydraulic_step(pins, memory)
    execute_network(
        "FBD",
        read_fbd(fbd, decode),
        scenarios,
        read_inputs,
        expect,
        OUTPUTS,
        decode,
        function_blocks={"HydraulicNodeCtrl": callback},
    )
    print(f"FBD: PLCopen TC6 network matches {count} scans")

    execute_network(
        "CFC",
        read_cfc(cfc, decode),
        scenarios,
        read_inputs,
        expect,
        OUTPUTS,
        decode,
        function_blocks={"HydraulicNodeCtrl": callback},
    )
    print(f"CFC: editable network matches {count} scans")

    def make_helpers(state, inputs):
        def step():
            outputs = hydraulic_step(inputs, state.setdefault("_mem", {}))
            state.update(outputs)
            return 0
        return {"Tick": step}

    initial = {
        name: (False if name.endswith(("Alarm", "Fault", "Scan")) else 0)
        for name in OUTPUTS
    }
    execute_grafcet(
        read_grafcet(grafcet),
        scenarios,
        read_inputs,
        expect,
        OUTPUTS,
        initial_state=initial,
        helpers_factory=make_helpers,
    )
    print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
