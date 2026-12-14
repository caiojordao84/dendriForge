#!/usr/bin/env python3
"""Verify ST-017 dual-variant level controller (reservoir & port grain silo) across six views."""

import argparse
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from diagram_builder import DrawioBuilder, FbdBuilder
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

CASE = ROOT / "docs/scripts/st/ST-017"
PINS = (
    "PlantVariant",
    "StartPb",
    "StopPb",
    "EmergencyOk",
    "ResetPb",
    "SilencePb",
    "HighCapacity",
    "EnablePurge",
    "LevelPercent",
    "SensorLow",
    "SensorHigh",
    "SensorCrit",
)
OUTPUTS = (
    "State",
    "FillCmd",
    "PurgeCmd",
    "FillLight",
    "LevelOkLight",
    "AlarmLight",
    "Buzzer",
    "FaultLatched",
    "BuzzerMuted",
)

DRIVER = r"""
#include <stdint.h>
#include <stdio.h>

extern int32_t PlantVariant, LevelPercent, State;
extern uint8_t StartPb, StopPb, EmergencyOk, ResetPb, SilencePb, HighCapacity, EnablePurge;
extern uint8_t SensorLow, SensorHigh, SensorCrit;
extern uint8_t FillCmd, PurgeCmd, FillLight, LevelOkLight, AlarmLight, Buzzer, FaultLatched, BuzzerMuted;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    int32_t var, lvl;
    unsigned stp, spb, emg, rst, sil, hcap, epurge, slo, shi, scr;
    int fields;
    while ((fields = scanf("%d %u %u %u %u %u %u %u %d %u %u %u",
                           &var, &stp, &spb, &emg, &rst, &sil, &hcap, &epurge,
                           &lvl, &slo, &shi, &scr)) == 12) {
        PlantVariant = var;
        StartPb = stp != 0;
        StopPb = spb != 0;
        EmergencyOk = emg != 0;
        ResetPb = rst != 0;
        SilencePb = sil != 0;
        HighCapacity = hcap != 0;
        EnablePurge = epurge != 0;
        LevelPercent = lvl;
        SensorLow = slo != 0;
        SensorHigh = shi != 0;
        SensorCrit = scr != 0;
        OB_MAIN(OB_MAIN_instance);
        printf("%d,%u,%u,%u,%u,%u,%u,%u,%u\n",
               State, (unsigned)FillCmd, (unsigned)PurgeCmd,
               (unsigned)FillLight, (unsigned)LevelOkLight,
               (unsigned)AlarmLight, (unsigned)Buzzer,
               (unsigned)FaultLatched, (unsigned)BuzzerMuted);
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
        "PlantVariant": int(row["variant"]),
        "StartPb": row["start_pb"] == "1",
        "StopPb": row["stop_pb"] == "1",
        "EmergencyOk": row["emergency_ok"] == "1",
        "ResetPb": row["reset_pb"] == "1",
        "SilencePb": row["silence_pb"] == "1",
        "HighCapacity": row["high_cap"] == "1",
        "EnablePurge": row["enable_purge"] == "1",
        "LevelPercent": int(row["level_pct"]),
        "SensorLow": row["sensor_low"] == "1",
        "SensorHigh": row["sensor_high"] == "1",
        "SensorCrit": row["sensor_crit"] == "1",
    }


def _detect_sensor_fault(variant, level_pct, low_s, high_s, crit_s):
    if high_s and not low_s:
        return True
    if crit_s and (not high_s or not low_s):
        return True
    if variant == 0 and (level_pct < 0 or level_pct > 100):
        return True
    return False


def _eval_reservoir(cur_state, level_pct, crit_s, high_cap):
    low_th, high_th, max_th = (35, 85, 92) if high_cap else (25, 75, 90)
    if level_pct >= max_th or crit_s:
        return 3
    if cur_state == 3 and level_pct > high_th:
        return 3
    if level_pct < low_th:
        return 1
    if level_pct >= high_th:
        return 2
    if cur_state == 1:
        return 1
    return 2


def _eval_silo(cur_state, low_s, high_s, crit_s, purge_en):
    if crit_s and purge_en:
        return 3
    if cur_state == 3 and high_s and purge_en:
        return 3
    if not low_s:
        return 1
    if high_s:
        return 2
    if cur_state == 1:
        return 1
    return 2


def level_step(pins, memory):
    """Reference dual-variant level controller scan shared across views."""
    if not memory:
        memory.update(
            {
                "state": 0,
                "fault_latched": False,
                "buzzer_muted": False,
                "prev_reset": False,
                "prev_silence": False,
                "prev_alarm_code": 0,
            }
        )

    variant = int(pins["PlantVariant"])
    start_in = bool(pins["StartPb"])
    stop_in = bool(pins["StopPb"])
    emerg_in = bool(pins["EmergencyOk"])
    reset_in = bool(pins["ResetPb"])
    silence_in = bool(pins["SilencePb"])
    high_cap = bool(pins["HighCapacity"])
    purge_en = bool(pins["EnablePurge"])
    level_pct = int(pins["LevelPercent"])
    low_s = bool(pins["SensorLow"])
    high_s = bool(pins["SensorHigh"])
    crit_s = bool(pins["SensorCrit"])

    reset_rise = reset_in and not memory["prev_reset"]
    silence_rise = silence_in and not memory["prev_silence"]
    sensor_bad = _detect_sensor_fault(variant, level_pct, low_s, high_s, crit_s)
    cur_state = memory["state"]
    next_state = cur_state

    if not emerg_in:
        next_state = 5
        memory["fault_latched"] = True
    elif sensor_bad:
        next_state = 4
        memory["fault_latched"] = True
    elif cur_state in (4, 5) or memory["fault_latched"]:
        if reset_rise:
            memory["fault_latched"] = False
            if variant == 0 and not stop_in:
                next_state = 0
            elif variant == 0:
                next_state = _eval_reservoir(2, level_pct, crit_s, high_cap) if start_in else 0
            else:
                next_state = _eval_silo(2, low_s, high_s, crit_s, purge_en)
    elif variant == 0:
        if not stop_in:
            next_state = 0
        elif cur_state == 0 and not start_in:
            next_state = 0
        else:
            next_state = _eval_reservoir(cur_state, level_pct, crit_s, high_cap)
    else:
        next_state = _eval_silo(cur_state, low_s, high_s, crit_s, purge_en)

    purge_cmd = (next_state == 3) and (purge_en or variant == 0)
    fill_cmd = False if purge_cmd else (next_state == 1)

    if next_state in (3, 4, 5):
        alarm_code = next_state
    elif variant == 1 and crit_s:
        alarm_code = 6
    else:
        alarm_code = 0
    alarm_now = alarm_code != 0

    if not alarm_now or alarm_code != memory["prev_alarm_code"]:
        memory["buzzer_muted"] = False
    elif silence_rise:
        memory["buzzer_muted"] = True

    memory["state"] = next_state
    memory["prev_reset"] = reset_in
    memory["prev_silence"] = silence_in
    memory["prev_alarm_code"] = alarm_code

    return {
        "State": next_state,
        "FillCmd": fill_cmd,
        "PurgeCmd": purge_cmd,
        "FillLight": fill_cmd,
        "LevelOkLight": (next_state == 2) and (not alarm_now),
        "AlarmLight": alarm_now,
        "Buzzer": alarm_now and (not memory["buzzer_muted"]),
        "FaultLatched": memory["fault_latched"],
        "BuzzerMuted": memory["buzzer_muted"],
    }


def expected(row):
    return tuple(
        int(row[k])
        for k in (
            "state",
            "fill_cmd",
            "purge_cmd",
            "fill_light",
            "level_ok_light",
            "alarm_light",
            "buzzer",
            "fault_latched",
            "buzzer_muted",
        )
    )


def expect(label, row, values):
    got = (int(values[0]), *(int(bool(v)) for v in values[1:]))
    want = expected(row)
    if got != want:
        raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: {got} != {want}")
    if got[1] and got[2]:
        raise ValueError(f"{label}: FillCmd and PurgeCmd active simultaneously")


def check_model(scenarios):
    for _, rows in scenarios:
        memory = {}
        for row in rows:
            out = level_step(read_inputs(row), memory)
            expect("Reference model", row, tuple(out[name] for name in OUTPUTS))


def check_native(args, source, scenarios, directory):
    exe = compile_native(args.plc, args.cc, [source], DRIVER, directory, "level_control")
    for _, rows in scenarios:
        samples = "\n".join(
            f"{r['variant']} {r['start_pb']} {r['stop_pb']} {r['emergency_ok']} "
            f"{r['reset_pb']} {r['silence_pb']} {r['high_cap']} {r['enable_purge']} "
            f"{r['level_pct']} {r['sensor_low']} {r['sensor_high']} {r['sensor_crit']}"
            for r in rows
        ) + "\n"
        lines = run([exe], samples).splitlines()
        if len(lines) != len(rows):
            raise ValueError(f"RuSTy scan count mismatch: {len(lines)} != {len(rows)}")
        for row, line in zip(rows, lines, strict=True):
            expect("ST/RuSTy", row, tuple(int(x) for x in line.split(",")))


def build_diagrams(fbd_path, cfc_path, grafcet_path):
    """Build editable FBD (PLCopen TC6), CFC, and GRAFCET diagrams for ST-017."""
    fbd = FbdBuilder("OB_MAIN", "ST-017 Dual-Variant Level Controller")
    for name, typ, init in (
        ("PlantVariant", "DINT", "0"),
        ("StartPb", "BOOL", "FALSE"),
        ("StopPb", "BOOL", "TRUE"),
        ("EmergencyOk", "BOOL", "TRUE"),
        ("ResetPb", "BOOL", "FALSE"),
        ("SilencePb", "BOOL", "FALSE"),
        ("HighCapacity", "BOOL", "FALSE"),
        ("EnablePurge", "BOOL", "TRUE"),
        ("LevelPercent", "DINT", "50"),
        ("SensorLow", "BOOL", "FALSE"),
        ("SensorHigh", "BOOL", "FALSE"),
        ("SensorCrit", "BOOL", "FALSE"),
        ("State", "DINT", "0"),
        ("FillCmd", "BOOL", "FALSE"),
        ("PurgeCmd", "BOOL", "FALSE"),
        ("FillLight", "BOOL", "FALSE"),
        ("LevelOkLight", "BOOL", "FALSE"),
        ("AlarmLight", "BOOL", "FALSE"),
        ("Buzzer", "BOOL", "FALSE"),
        ("FaultLatched", "BOOL", "FALSE"),
        ("BuzzerMuted", "BOOL", "FALSE"),
    ):
        fbd.variable(name, typ, init)
    sources = {pin: fbd.source(pin) for pin in PINS}
    blk = fbd.block("LevelController", sources, outputs=OUTPUTS, instance="LevelCtrlInst")
    for name in OUTPUTS:
        fbd.sink(name, blk, port=name)
    fbd.write(fbd_path)

    cfc = DrawioBuilder("ST-017 CFC", "st-017-cfc")
    cfc_sources = {pin: cfc.source(pin, "0") for pin in PINS}
    cfc_blk = cfc.block("LevelController", instance="LevelCtrlInst", outputs=OUTPUTS)
    for pin, src_id in cfc_sources.items():
        cfc.wire(src_id, cfc_blk, port=pin)
    for name in OUTPUTS:
        sink_id = cfc.sink(name)
        cfc.wire(cfc_blk, sink_id, out_port=name)
    cfc.write(cfc_path)

    graf = DrawioBuilder("ST-017 GRAFCET", "st-017-grafcet")
    s_stopped = graf.step("Stopped", initial=True, on_scan="Tick()")
    s_filling = graf.step("Filling", on_scan="Tick()")
    s_holding = graf.step("Holding", on_scan="Tick()")
    s_purging = graf.step("Purging", on_scan="Tick()")
    s_faulted = graf.step("Faulted", on_scan="Tick()")
    for src_step, dst_code, dst_step in (
        (s_stopped, 1, s_filling),
        (s_stopped, 2, s_holding),
        (s_stopped, 3, s_purging),
        (s_filling, 0, s_stopped),
        (s_filling, 2, s_holding),
        (s_filling, 3, s_purging),
        (s_holding, 0, s_stopped),
        (s_holding, 1, s_filling),
        (s_holding, 3, s_purging),
        (s_purging, 0, s_stopped),
        (s_purging, 2, s_holding),
        (s_faulted, 0, s_stopped),
        (s_faulted, 1, s_filling),
        (s_faulted, 2, s_holding),
    ):
        graf.transition(f"State = {dst_code}", (src_step,), (dst_step,))
    for src_step in (s_stopped, s_filling, s_holding, s_purging):
        graf.transition("(State = 4) OR (State = 5)", (src_step,), (s_faulted,))
    graf.write(grafcet_path)


def main():
    parser = add_common_args(argparse.ArgumentParser(description=__doc__))
    parser.add_argument("--write-diagrams", action="store_true")
    args = parser.parse_args()

    fbd = CASE / "fbd/level-control.xml"
    cfc = CASE / "cfc/level-control.drawio"
    graf = CASE / "grafcet/level-control.drawio"
    if args.write_diagrams:
        fbd.parent.mkdir(parents=True, exist_ok=True)
        cfc.parent.mkdir(parents=True, exist_ok=True)
        graf.parent.mkdir(parents=True, exist_ok=True)
        build_diagrams(fbd, cfc, graf)
        return

    source = compose_or_verify(CASE, ("level-control",), CASE / "st/level-control.st", args.compose)
    if args.compose:
        return

    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)
    check_model(scenarios)
    validate_diagrams(args, fbd, cfc, graf)

    for lang, path in (
        ("st", source),
        ("ladder", CASE / "ld/level-control.ladder"),
        ("sfc", CASE / "sfc/level-control.sfc"),
    ):
        print(roundtrip(args.dendri.resolve(), lang, path), flush=True)

    ld_st_text = translate(args.dendri.resolve(), "ladder", "st", CASE / "ld/level-control.ladder")
    with TemporaryDirectory(prefix="st-017-") as name:
        directory = Path(name)
        ld_st = directory / "ld_as_st.st"
        ld_st.write_text(ld_st_text, encoding="utf-8")
        print(roundtrip(args.dendri.resolve(), "st", ld_st), flush=True)
        check_native(args, source, scenarios, directory)
        print(f"ST/RuSTy: reservoir + silo hysteresis, purge, and fault table match {count} scans")

    callback = lambda kind, pins, memory: level_step(pins, memory)
    execute_network("FBD", read_fbd(fbd, decode), scenarios, read_inputs, expect, OUTPUTS, decode,
                    function_blocks={"LevelController": callback})
    print(f"FBD: PLCopen TC6 level network matches {count} scans")

    execute_network("CFC", read_cfc(cfc, decode), scenarios, read_inputs, expect, OUTPUTS, decode,
                    function_blocks={"LevelController": callback})
    print(f"CFC: editable network matches {count} scans")

    def make_helpers(state, inputs):
        def step():
            outputs = level_step(inputs, state.setdefault("_mem", {}))
            state.update(outputs)
            return 0
        return {"Tick": step}

    initial = {name: (0 if name == "State" else False) for name in OUTPUTS}
    execute_grafcet(read_grafcet(graf), scenarios, read_inputs, expect, OUTPUTS,
                    initial_state=initial, helpers_factory=make_helpers)
    print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
