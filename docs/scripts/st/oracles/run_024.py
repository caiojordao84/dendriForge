#!/usr/bin/env python3
"""Verify ST-024 ultrasonic anticollision (AGV & crane) across six views."""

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

CASE = ROOT / "docs/scripts/st/ST-024"
PINS = ("Variant", "NowMs", "EmergencyOk", "ResetCmd", "EchoUs")
OUTPUTS = (
    "PingFired",
    "DistCm",
    "MissedReads",
    "ModeState",
    "ServoDeg",
    "ServoPulseUs",
    "LeftPwmPct",
    "RightPwmPct",
    "LeftFwd",
    "LeftRev",
    "RightFwd",
    "RightRev",
    "FaultLatched",
    "AlarmLight",
)

DRIVER = r"""
#include <stdint.h>
#include <stdio.h>

extern int32_t Variant, NowMs, EchoUs;
extern uint8_t EmergencyOk, ResetCmd, PingFired;
extern int32_t DistCm, MissedReads, ModeState, ServoDeg, ServoPulseUs;
extern int32_t LeftPwmPct, RightPwmPct;
extern uint8_t LeftFwd, LeftRev, RightFwd, RightRev, FaultLatched, AlarmLight;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    int32_t var_in, now_ms, echo_us;
    unsigned emg, rst;
    int fields;
    while ((fields = scanf("%d %d %u %u %d", &var_in, &now_ms, &emg, &rst, &echo_us)) == 5) {
        Variant = var_in;
        NowMs = now_ms;
        EmergencyOk = emg != 0;
        ResetCmd = rst != 0;
        EchoUs = echo_us;
        OB_MAIN(OB_MAIN_instance);
        printf("%u,%d,%d,%d,%d,%d,%d,%d,%u,%u,%u,%u,%u,%u\n",
               (unsigned)PingFired, DistCm, MissedReads, ModeState, ServoDeg, ServoPulseUs,
               LeftPwmPct, RightPwmPct,
               (unsigned)LeftFwd, (unsigned)LeftRev,
               (unsigned)RightFwd, (unsigned)RightRev,
               (unsigned)FaultLatched, (unsigned)AlarmLight);
    }
    return fields == EOF ? 0 : 1;
}
"""


def decode(value):
    up = value.upper()
    if up in ("TRUE", "FALSE"):
        return up == "TRUE"
    if value.startswith("DINT#"):
        return int(value.split("#", 1)[1])
    return int(value)


def read_inputs(row):
    return {
        "Variant": int(row["variant"]),
        "NowMs": int(row["now_ms"]),
        "EmergencyOk": row["emergency_ok"] == "1",
        "ResetCmd": row["reset_cmd"] == "1",
        "EchoUs": int(row["echo_us"]),
    }


def _angle_to_pulse(deg):
    clamped = max(0, min(180, deg))
    return 500 + ((clamped * 2000) // 180)


def anticollision_step(pins, mem):
    if not mem:
        mem.update(
            last_ping=-65,
            dist=-1,
            had_valid=False,
            missed=0,
            mode=0,
            phase_start=0,
            servo=90,
            left_scan=-1,
            right_scan=-1,
            fault=False,
            prev_reset=False,
        )
    var = int(pins["Variant"])
    now = int(pins["NowMs"])
    emg = bool(pins["EmergencyOk"])
    rst = bool(pins["ResetCmd"])
    echo = int(pins["EchoUs"])

    rst_edge = rst and (not mem["prev_reset"])
    mem["prev_reset"] = rst
    ping_fired = False

    if not emg:
        mem["fault"] = True

    if mem["fault"]:
        if rst_edge and emg:
            mem.update(
                fault=False,
                mode=0,
                missed=0,
                had_valid=False,
                dist=-1,
                servo=90,
                last_ping=now - 65,
            )
        else:
            mem["mode"] = 8
            mem["servo"] = 90
            return {
                "PingFired": False,
                "DistCm": mem["dist"],
                "MissedReads": mem["missed"],
                "ModeState": 8,
                "ServoDeg": 90,
                "ServoPulseUs": _angle_to_pulse(90),
                "LeftPwmPct": 0,
                "RightPwmPct": 0,
                "LeftFwd": False,
                "LeftRev": False,
                "RightFwd": False,
                "RightRev": False,
                "FaultLatched": True,
                "AlarmLight": True,
            }

    if now - mem["last_ping"] >= 65:
        ping_fired = True
        mem["last_ping"] = now
        if echo <= 0 or echo > 23200:
            mem["dist"] = -1
            mem["missed"] += 1
        else:
            mem["dist"] = echo // 58
            mem["had_valid"] = True
            mem["missed"] = 0

    lf = lr = rf = rr = False
    lp = rp = 0
    if var == 1:
        mem["servo"] = 90
        d = mem["dist"]
        if d < 0 or mem["missed"] >= 3 or d < 25:
            if mem["had_valid"] and d < 0 and mem["missed"] < 3 and mem["mode"] in (1, 7):
                mem["mode"] = 7
                lf = rf = True
                lp = rp = 35
            else:
                mem["mode"] = 0
        elif d < 100:
            mem["mode"] = 7
            lf = rf = True
            lp = rp = 35
        else:
            mem["mode"] = 1
            lf = rf = True
            lp = rp = 75
    else:
        m = mem["mode"]
        if m == 2:
            mem["servo"] = 150
            if now - mem["phase_start"] >= 250:
                mem["left_scan"] = mem["dist"]
                mem["mode"] = 3
                mem["phase_start"] = now
                mem["servo"] = 30
        elif m == 3:
            mem["servo"] = 30
            if now - mem["phase_start"] >= 250:
                mem["right_scan"] = mem["dist"]
                mem["servo"] = 90
                ls, rs = mem["left_scan"], mem["right_scan"]
                if ls < 0 and rs < 0:
                    mem["mode"] = 0
                    mem["missed"] = 0
                    mem["had_valid"] = False
                elif 0 <= ls < 30 and 0 <= rs < 30:
                    mem["mode"] = 6
                    mem["phase_start"] = now
                elif rs < 0 or (ls >= 0 and ls >= rs):
                    mem["mode"] = 4
                    mem["phase_start"] = now
                else:
                    mem["mode"] = 5
                    mem["phase_start"] = now
        elif m == 4:
            mem["servo"] = 90
            if now - mem["phase_start"] >= 400:
                mem["mode"] = 0
            else:
                lr = rf = True
                lp = rp = 60
        elif m == 5:
            mem["servo"] = 90
            if now - mem["phase_start"] >= 400:
                mem["mode"] = 0
            else:
                lf = rr = True
                lp = rp = 60
        elif m == 6:
            mem["servo"] = 90
            if now - mem["phase_start"] >= 300:
                mem["mode"] = 0
            else:
                lr = rr = True
                lp = rp = 50
        else:
            mem["servo"] = 90
            if (0 <= mem["dist"] < 25) or mem["missed"] >= 3:
                mem["mode"] = 2
                mem["phase_start"] = now
                mem["servo"] = 150
                mem["left_scan"] = -1
                mem["right_scan"] = -1
            elif not mem["had_valid"]:
                mem["mode"] = 0
            else:
                mem["mode"] = 1
                lf = rf = True
                lp = rp = 35 if mem["missed"] > 0 else 75

    alarm = mem["fault"] or mem["missed"] >= 3 or (0 <= mem["dist"] < 25)
    return {
        "PingFired": ping_fired,
        "DistCm": mem["dist"],
        "MissedReads": mem["missed"],
        "ModeState": mem["mode"],
        "ServoDeg": mem["servo"],
        "ServoPulseUs": _angle_to_pulse(mem["servo"]),
        "LeftPwmPct": lp,
        "RightPwmPct": rp,
        "LeftFwd": lf,
        "LeftRev": lr,
        "RightFwd": rf,
        "RightRev": rr,
        "FaultLatched": mem["fault"],
        "AlarmLight": alarm,
    }


def expect(label, row, values):
    got = tuple(int(bool(v)) if isinstance(v, bool) else int(v) for v in values)
    want = tuple(
        int(row[k])
        for k in (
            "ping_fired",
            "dist_cm",
            "missed_reads",
            "mode_state",
            "servo_deg",
            "servo_pulse_us",
            "left_pwm",
            "right_pwm",
            "left_fwd",
            "left_rev",
            "right_fwd",
            "right_rev",
            "fault_latched",
            "alarm_light",
        )
    )
    if got != want:
        raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: {got} != {want}")
    if (got[8] and got[9]) or (got[10] and got[11]):
        raise ValueError(f"{label}: simultaneous H-bridge shoot-through at {row['scenario']}/{row['scan']}")


def _write_trace():
    raw_scenarios = [
        (
            "agv_cautious_scan_and_turn",
            [
                # Boot with no echo -> stopped cleanly
                (0, 0, 1, 0, 0),
                # 65 ms later: 150 cm valid -> cruise 75%
                (0, 65, 1, 0, 8700),
                # 90 ms (< 65 ms since 65): off-cadence keeps cruise 75%
                (0, 90, 1, 0, 0),
                # 130 ms: 1 missed read after valid -> cautious 35%
                (0, 130, 1, 0, 0),
                # 195 ms: obstacle at 20 cm (1160 us) -> enters SCAN_LEFT (150 deg)
                (0, 195, 1, 0, 1160),
                # 260 ms: settles left scan (120 cm = 6960 us)
                (0, 260, 1, 0, 6960),
                # 445 ms (195+250): records left=120 cm, switches to SCAN_RIGHT (30 deg)
                (0, 445, 1, 0, 6960),
                # 510 ms: right distance = 50 cm (2900 us)
                (0, 510, 1, 0, 2900),
                # 695 ms (445+250): picks TURN_LEFT (mode 4, 60%)
                (0, 695, 1, 0, 2900),
                # 1095 ms (695+400): turn complete -> stopped with valid distance 50 cm
                (0, 1095, 1, 0, 2900),
            ],
        ),
        (
            "agv_boot_missed_and_dead_end",
            [
                (0, 0, 1, 0, 0),
                (0, 65, 1, 0, 0),
                (0, 130, 1, 0, 0),  # 3 missed reads -> scan left
                (0, 380, 1, 0, 1160),  # left=20 cm (<30)
                (0, 630, 1, 0, 1450),  # right=25 cm (<30) -> dead end reverse 50%
                (0, 760, 1, 0, 5800),  # still reversing (<300ms) while clearing front echo
                (0, 930, 1, 0, 5800),  # reverse finished
            ],
        ),
        (
            "crane_ramp_and_stop",
            [
                (1, 0, 1, 0, 8700),    # 150 cm -> 75%
                (1, 65, 1, 0, 4640),   # 80 cm -> slow 35%
                (1, 130, 1, 0, 1160),  # 20 cm -> stop
                (1, 195, 1, 0, 6960),  # 120 cm -> resume 75%
            ],
        ),
        (
            "estop_and_reset_recovery",
            [
                (0, 0, 1, 0, 5800),
                (0, 50, 0, 0, 5800),   # E-stop triggers mode 8
                (0, 100, 1, 0, 5800),  # still latched
                (0, 150, 1, 1, 5800),  # rising ResetCmd clears -> immediate ping resumes 75%
                (0, 220, 1, 1, 1160),  # held ResetCmd does not re-trigger, detects 20 cm -> scan
            ],
        ),
    ]
    lines = [
        "scenario,scan,variant,now_ms,emergency_ok,reset_cmd,echo_us,"
        "ping_fired,dist_cm,missed_reads,mode_state,servo_deg,servo_pulse_us,"
        "left_pwm,right_pwm,left_fwd,left_rev,right_fwd,right_rev,fault_latched,alarm_light"
    ]
    for scen, steps in raw_scenarios:
        mem = {}
        for idx, (var, now_ms, emg, rst, echo) in enumerate(steps, 1):
            out = anticollision_step(
                {"Variant": var, "NowMs": now_ms, "EmergencyOk": bool(emg), "ResetCmd": bool(rst), "EchoUs": echo},
                mem,
            )
            lines.append(
                ",".join(
                    [
                        scen,
                        str(idx),
                        str(var),
                        str(now_ms),
                        str(emg),
                        str(rst),
                        str(echo),
                        str(int(out["PingFired"])),
                        str(out["DistCm"]),
                        str(out["MissedReads"]),
                        str(out["ModeState"]),
                        str(out["ServoDeg"]),
                        str(out["ServoPulseUs"]),
                        str(out["LeftPwmPct"]),
                        str(out["RightPwmPct"]),
                        str(int(out["LeftFwd"])),
                        str(int(out["LeftRev"])),
                        str(int(out["RightFwd"])),
                        str(int(out["RightRev"])),
                        str(int(out["FaultLatched"])),
                        str(int(out["AlarmLight"])),
                    ]
                )
            )
    (CASE / "trace.csv").write_text("\n".join(lines) + "\n", encoding="utf-8")


def check_model(scenarios):
    for _, rows in scenarios:
        mem = {}
        for row in rows:
            out = anticollision_step(read_inputs(row), mem)
            expect("Reference model", row, tuple(out[k] for k in OUTPUTS))


def check_native(args, source, scenarios, directory):
    exe = compile_native(args.plc, args.cc, [source], DRIVER, directory, "ultrasonic_anticollision")
    for _, rows in scenarios:
        samples = "\n".join(
            f"{r['variant']} {r['now_ms']} {r['emergency_ok']} {r['reset_cmd']} {r['echo_us']}"
            for r in rows
        ) + "\n"
        lines = run([exe], samples).splitlines()
        if len(lines) != len(rows):
            raise ValueError("Native scan count mismatch")
        for row, line in zip(rows, lines, strict=True):
            expect("ST/RuSTy", row, tuple(int(part) for part in line.split(",")))


def build_diagrams(fbd_path, cfc_path, grafcet_path):
    """Build editable FBD, CFC, and GRAFCET diagrams for ST-024."""
    fbd = FbdBuilder("OB_MAIN", "ST-024 Ultrasonic Anticollision")
    for name, typ, init in (
        ("Variant", "DINT", "0"),
        ("NowMs", "DINT", "0"),
        ("EmergencyOk", "BOOL", "TRUE"),
        ("ResetCmd", "BOOL", "FALSE"),
        ("EchoUs", "DINT", "0"),
        ("PingFired", "BOOL", "FALSE"),
        ("DistCm", "DINT", "-1"),
        ("MissedReads", "DINT", "0"),
        ("ModeState", "DINT", "0"),
        ("ServoDeg", "DINT", "90"),
        ("ServoPulseUs", "DINT", "1500"),
        ("LeftPwmPct", "DINT", "0"),
        ("RightPwmPct", "DINT", "0"),
        ("LeftFwd", "BOOL", "FALSE"),
        ("LeftRev", "BOOL", "FALSE"),
        ("RightFwd", "BOOL", "FALSE"),
        ("RightRev", "BOOL", "FALSE"),
        ("FaultLatched", "BOOL", "FALSE"),
        ("AlarmLight", "BOOL", "FALSE"),
    ):
        fbd.variable(name, typ, init)
    sources = {pin: fbd.source(pin) for pin in PINS}
    blk = fbd.block("AnticollisionCtrl", sources, outputs=OUTPUTS, instance="AntiCollInst")
    for name in OUTPUTS:
        fbd.sink(name, blk, port=name)
    fbd.write(fbd_path)

    cfc = DrawioBuilder("ST-024 CFC", "st-024-cfc")
    cfc_sources = {
        pin: cfc.source(pin, "TRUE" if pin == "EmergencyOk" else ("FALSE" if pin == "ResetCmd" else "0"))
        for pin in PINS
    }
    cfc_blk = cfc.block("AnticollisionCtrl", instance="AntiCollInst", outputs=OUTPUTS)
    for pin, src_id in cfc_sources.items():
        cfc.wire(src_id, cfc_blk, port=pin)
    for name in OUTPUTS:
        sink_id = cfc.sink(name)
        cfc.wire(cfc_blk, sink_id, out_port=name)
    cfc.write(cfc_path)

    graf = DrawioBuilder("ST-024 GRAFCET", "st-024-grafcet")
    s_stop = graf.step("Stopped", initial=True, on_scan="Tick()")
    s_cruise = graf.step("Cruising", on_scan="Tick()")
    s_scan = graf.step("Scanning", on_scan="Tick()")
    s_man = graf.step("Maneuvering", on_scan="Tick()")
    s_fault = graf.step("FaultStop", on_scan="Tick()")
    for src, dst, cond in (
        (s_stop, s_fault, "ModeState = 8"),
        (s_stop, s_cruise, "(ModeState = 1) OR (ModeState = 7)"),
        (s_stop, s_scan, "(ModeState = 2) OR (ModeState = 3)"),
        (s_cruise, s_fault, "ModeState = 8"),
        (s_cruise, s_scan, "(ModeState = 2) OR (ModeState = 3)"),
        (s_cruise, s_stop, "ModeState = 0"),
        (s_scan, s_fault, "ModeState = 8"),
        (s_scan, s_man, "(ModeState = 4) OR (ModeState = 5) OR (ModeState = 6)"),
        (s_scan, s_stop, "ModeState = 0"),
        (s_man, s_fault, "ModeState = 8"),
        (s_man, s_stop, "ModeState = 0"),
        (s_fault, s_stop, "ModeState = 0"),
    ):
        graf.transition(cond, (src,), (dst,))
    graf.write(grafcet_path)


def main():
    parser = add_common_args(argparse.ArgumentParser(description=__doc__))
    parser.add_argument("--write-diagrams", action="store_true")
    parser.add_argument("--write-trace", action="store_true")
    args = parser.parse_args()

    fbd = CASE / "fbd/ultrasonic-anticollision.xml"
    cfc = CASE / "cfc/ultrasonic-anticollision.drawio"
    graf = CASE / "grafcet/ultrasonic-anticollision.drawio"
    if args.write_diagrams:
        fbd.parent.mkdir(parents=True, exist_ok=True)
        cfc.parent.mkdir(parents=True, exist_ok=True)
        graf.parent.mkdir(parents=True, exist_ok=True)
        build_diagrams(fbd, cfc, graf)
    if args.write_trace:
        _write_trace()
    if args.write_diagrams or args.write_trace:
        return

    source = compose_or_verify(CASE, ("ultrasonic-anticollision",), CASE / "st/ultrasonic-anticollision.st", args.compose)
    tc6_schema = Path(args.tc6_schema) if args.tc6_schema else None
    verify_ld_xml(
        CASE / "ld/ultrasonic-anticollision.ladder",
        CASE / "ld/ultrasonic-anticollision.xml",
        tc6_schema=tc6_schema,
        compose=args.compose,
    )
    if args.compose:
        return

    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)
    check_model(scenarios)
    validate_diagrams(args, fbd, cfc, graf)

    for lang, path in (
        ("st", source),
        ("ladder", CASE / "ld/ultrasonic-anticollision.ladder"),
        ("sfc", CASE / "sfc/ultrasonic-anticollision.sfc"),
    ):
        print(roundtrip(args.dendri.resolve(), lang, path), flush=True)
    probe = subprocess.run(
        [str(args.dendri.resolve()), "roundtrip", "--lang", "st", str(CASE / "st/probe_ltime_expt.st")],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if probe.returncode == 0 or "ERR_UNKNOWN_TYPE" not in (probe.stdout + probe.stderr):
        raise ValueError("LTIME probe did not reproduce ERR_UNKNOWN_TYPE as expected")
    run([args.plc, "--check", str(CASE / "st/probe_ltime_expt.st")])
    print("LTIME boundary probe verified")

    ld_st_text = translate(args.dendri.resolve(), "ladder", "st", CASE / "ld/ultrasonic-anticollision.ladder")
    with TemporaryDirectory(prefix="st-024-") as tmpdir:
        directory = Path(tmpdir)
        ld_st = directory / "ld_as_st.st"
        ld_st.write_text(ld_st_text, encoding="utf-8")
        print(roundtrip(args.dendri.resolve(), "st", ld_st), flush=True)
        run([args.plc, "--check", str(source)])
        check_native(args, source, scenarios, directory)
        print(f"ST/RuSTy: ultrasonic echo, servo scan, ramp and H-bridge interlock match {count} scans")

    callback = lambda kind, pins, memory: anticollision_step(pins, memory)
    execute_network("FBD", read_fbd(fbd, decode), scenarios, read_inputs, expect, OUTPUTS, decode,
                    function_blocks={"AnticollisionCtrl": callback})
    print(f"FBD: PLCopen TC6 network matches {count} scans")
    execute_network("CFC", read_cfc(cfc, decode), scenarios, read_inputs, expect, OUTPUTS, decode,
                    function_blocks={"AnticollisionCtrl": callback})
    print(f"CFC: editable network matches {count} scans")

    def make_helpers(state, inputs):
        def step():
            state.update(anticollision_step(inputs, state.setdefault("_mem", {})))
            return 0
        return {"Tick": step}

    initial = {
        "PingFired": False,
        "DistCm": -1,
        "MissedReads": 0,
        "ModeState": 0,
        "ServoDeg": 90,
        "ServoPulseUs": 1500,
        "LeftPwmPct": 0,
        "RightPwmPct": 0,
        "LeftFwd": False,
        "LeftRev": False,
        "RightFwd": False,
        "RightRev": False,
        "FaultLatched": False,
        "AlarmLight": False,
    }
    execute_grafcet(read_grafcet(graf), scenarios, read_inputs, expect, OUTPUTS,
                    initial_state=initial, helpers_factory=make_helpers)
    print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
