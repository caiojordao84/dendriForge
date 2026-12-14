#!/usr/bin/env python3
"""Verify ST-026 asynchronous chemical dosing station across six views."""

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
    stdlib_flags,
    trace_scenarios,
    translate,
    validate_diagrams,
)

CASE = ROOT / "docs/scripts/st/ST-026"
PINS = (
    "NowMs",
    "ManualCmd",
    "ResetCmd",
    "TankLow",
    "RawAdc",
    "I2cAck",
    "ShtB0",
    "ShtB1",
    "ShtCrcT",
    "ShtB3",
    "ShtB4",
    "ShtCrcH",
)
OUTPUTS = (
    "AwaitConv",
    "TempTenths",
    "SoilPct",
    "ConsecErrors",
    "SensorFault",
    "FrostLock",
    "ValveTimeoutAlarm",
    "StallFault",
    "ManualRejected",
    "ValveCmd",
    "AlarmLed",
    "WdtFeed",
)

DRIVER = r"""
#include <stdint.h>
#include <stdio.h>

extern int32_t NowMs, RawAdc;
extern uint8_t ManualCmd, ResetCmd, TankLow, I2cAck;
extern uint8_t ShtB0, ShtB1, ShtCrcT, ShtB3, ShtB4, ShtCrcH;
extern uint8_t AwaitConv, SensorFault, FrostLock, ValveTimeoutAlarm, StallFault;
extern uint8_t ManualRejected, ValveCmd, AlarmLed, WdtFeed;
extern int32_t TempTenths, SoilPct, ConsecErrors;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    int32_t now_ms, adc;
    unsigned man, rst, tank, ack, b0, b1, crct, b3, b4, crch;
    int fields;
    while ((fields = scanf("%d %u %u %u %d %u %u %u %u %u %u %u",
                           &now_ms, &man, &rst, &tank, &adc, &ack,
                           &b0, &b1, &crct, &b3, &b4, &crch)) == 12) {
        NowMs = now_ms;
        ManualCmd = man != 0;
        ResetCmd = rst != 0;
        TankLow = tank != 0;
        RawAdc = adc;
        I2cAck = ack != 0;
        ShtB0 = (uint8_t)b0;
        ShtB1 = (uint8_t)b1;
        ShtCrcT = (uint8_t)crct;
        ShtB3 = (uint8_t)b3;
        ShtB4 = (uint8_t)b4;
        ShtCrcH = (uint8_t)crch;
        OB_MAIN(OB_MAIN_instance);
        printf("%u,%d,%d,%d,%u,%u,%u,%u,%u,%u,%u,%u\n",
               (unsigned)AwaitConv, TempTenths, SoilPct, ConsecErrors,
               (unsigned)SensorFault, (unsigned)FrostLock,
               (unsigned)ValveTimeoutAlarm, (unsigned)StallFault,
               (unsigned)ManualRejected, (unsigned)ValveCmd,
               (unsigned)AlarmLed, (unsigned)WdtFeed);
    }
    return fields == EOF ? 0 : 1;
}
"""


def decode(value):
    up = value.upper()
    if up in ("TRUE", "FALSE"):
        return up == "TRUE"
    if value.startswith(("BYTE#", "DINT#")):
        return int(value.split("#", 1)[1])
    return int(value)


def read_inputs(row):
    return {
        "NowMs": int(row["now_ms"]),
        "ManualCmd": row["manual_cmd"] == "1",
        "ResetCmd": row["reset_cmd"] == "1",
        "TankLow": row["tank_low"] == "1",
        "RawAdc": int(row["raw_adc"]),
        "I2cAck": row["i2c_ack"] == "1",
        "ShtB0": int(row["b0"]),
        "ShtB1": int(row["b1"]),
        "ShtCrcT": int(row["crct"]),
        "ShtB3": int(row["b3"]),
        "ShtB4": int(row["b4"]),
        "ShtCrcH": int(row["crch"]),
    }


def _sht_crc8(hi, lo):
    crc = 0xFF
    for byte in (hi, lo):
        crc ^= byte & 0xFF
        for _ in range(8):
            crc = ((crc << 1) ^ 0x31) & 0xFF if (crc & 0x80) else (crc << 1) & 0xFF
    return crc


def make_sht_frame(raw_temp, raw_hum=0x8000):
    b0, b1 = (raw_temp >> 8) & 0xFF, raw_temp & 0xFF
    b3, b4 = (raw_hum >> 8) & 0xFF, raw_hum & 0xFF
    return b0, b1, _sht_crc8(b0, b1), b3, b4, _sht_crc8(b3, b4)


def dosing_step(pins, mem):
    if not mem:
        mem.update(
            await_conv=False,
            meas_start=0,
            last_poll=-1000,
            last_done=0,
            temp_t=230,
            soil_pct=30,
            consec_err=0,
            sensor_fault=False,
            frost_lock=False,
            valve_timeout=False,
            stall_fault=False,
            open_start=0,
            valve=False,
            prev_reset=False,
        )
    now = int(pins["NowMs"])
    man = bool(pins["ManualCmd"])
    rst = bool(pins["ResetCmd"])
    tank = bool(pins["TankLow"])
    adc = int(pins["RawAdc"])
    ack = bool(pins["I2cAck"])
    b0, b1, crct = int(pins["ShtB0"]), int(pins["ShtB1"]), int(pins["ShtCrcT"])
    b3, b4, crch = int(pins["ShtB3"]), int(pins["ShtB4"]), int(pins["ShtCrcH"])

    rst_edge = rst and (not mem["prev_reset"])
    mem["prev_reset"] = rst
    cycle_bad = False
    prev_valve = mem["valve"]

    if rst_edge:
        mem.update(
            sensor_fault=False,
            consec_err=0,
            valve_timeout=False,
            stall_fault=False,
            last_done=now,
            last_poll=now - 1000,
            await_conv=False,
        )

    if now - mem["last_done"] >= 2000:
        mem["stall_fault"] = True

    if (not mem["await_conv"]) and (now - mem["last_poll"] >= 1000):
        mem["await_conv"] = True
        mem["meas_start"] = now
        mem["last_poll"] = now
    elif mem["await_conv"] and (now - mem["meas_start"] >= 15):
        mem["await_conv"] = False
        adc_bad = adc < 100 or adc > 4000
        i2c_ok = ack and (_sht_crc8(b0, b1) == crct) and (_sht_crc8(b3, b4) == crch)
        if adc_bad or (not i2c_ok):
            cycle_bad = True
            mem["consec_err"] += 1
            if mem["consec_err"] >= 2:
                mem["sensor_fault"] = True
        else:
            mem["consec_err"] = 0
            mem["sensor_fault"] = False
            mem["last_done"] = now
            mem["stall_fault"] = False
            raw_t = (b0 << 8) | b1
            mem["temp_t"] = -450 + ((1750 * raw_t) // 65535)
            mem["soil_pct"] = max(0, min(100, int(((3200 - adc) * 100) / 2000)))
            if mem["temp_t"] <= 40:
                mem["frost_lock"] = True
            elif mem["temp_t"] >= 60:
                mem["frost_lock"] = False

    if mem["valve"] and (now - mem["open_start"] >= 30000):
        mem["valve_timeout"] = True

    any_alarm = tank or mem["frost_lock"] or mem["sensor_fault"] or mem["valve_timeout"] or mem["stall_fault"]
    man_rej = man and any_alarm

    if any_alarm or cycle_bad:
        mem["valve"] = False
    elif man:
        mem["valve"] = True
    elif mem["soil_pct"] < 30:
        mem["valve"] = True
    elif mem["soil_pct"] >= 55:
        mem["valve"] = False

    if mem["valve"] and (not prev_valve):
        mem["open_start"] = now

    return {
        "AwaitConv": mem["await_conv"],
        "TempTenths": mem["temp_t"],
        "SoilPct": mem["soil_pct"],
        "ConsecErrors": mem["consec_err"],
        "SensorFault": mem["sensor_fault"],
        "FrostLock": mem["frost_lock"],
        "ValveTimeoutAlarm": mem["valve_timeout"],
        "StallFault": mem["stall_fault"],
        "ManualRejected": man_rej,
        "ValveCmd": mem["valve"],
        "AlarmLed": any_alarm,
        "WdtFeed": not mem["stall_fault"],
    }


def expect(label, row, values):
    got = tuple(int(bool(v)) if isinstance(v, bool) else int(v) for v in values)
    want = tuple(
        int(row[k])
        for k in (
            "await_conv",
            "temp_tenths",
            "soil_pct",
            "consec_errors",
            "sensor_fault",
            "frost_lock",
            "valve_timeout",
            "stall_fault",
            "manual_rejected",
            "valve_cmd",
            "alarm_led",
            "wdt_feed",
        )
    )
    if got != want:
        raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: {got} != {want}")


def _write_trace():
    t23 = make_sht_frame(25465)   # 23.0 C
    t3 = make_sht_frame(17976)    # 3.0 C -> frost <= 40
    t6 = make_sht_frame(19100)    # 6.0 C -> clears >= 60
    bad_crc = (t23[0], t23[1], t23[2] ^ 0xFF, t23[3], t23[4], t23[5])

    raw_scenarios = [
        (
            "async_conv_and_hysteresis",
            [
                (0, 0, 0, 0, 2800, 1, *t23),     # issues SHT3x 0x2400 -> await_conv=1
                (10, 0, 0, 0, 2800, 1, *t23),    # <15 ms: still waiting
                (15, 0, 0, 0, 2800, 1, *t23),    # read complete -> soil 20% -> valve opens!
                (1000, 0, 0, 0, 2400, 1, *t23),  # poll
                (1015, 0, 0, 0, 2400, 1, *t23),  # 40% in deadband -> holds open
                (2000, 0, 0, 0, 2000, 1, *t23),  # poll
                (2015, 0, 0, 0, 2000, 1, *t23),  # 60% >= 55% -> closes
                (3000, 0, 0, 0, 2400, 1, *t23),  # poll
                (3015, 0, 0, 0, 2400, 1, *t23),  # 40% in deadband -> holds closed
            ],
        ),
        (
            "frost_tank_and_manual_reject",
            [
                (0, 0, 0, 0, 2800, 1, *t23),
                (15, 0, 0, 0, 2800, 1, *t23),    # opens (20%)
                (1000, 1, 0, 0, 2800, 1, *t3),   # poll
                (1015, 1, 0, 0, 2800, 1, *t3),   # frost 3.0 C locks + rejects manual!
                (2000, 1, 0, 0, 2400, 1, *t6),   # poll (6.0 C clears frost after 15 ms, then 40% holds closed unless manual=1)
                (2015, 1, 0, 0, 2400, 1, *t6),   # frost clears -> manual opens valve!
                (2100, 1, 0, 1, 2400, 1, *t6),   # TankLow cuts immediately + rejects manual
            ],
        ),
        (
            "crc_debounce_and_watchdogs",
            [
                (0, 0, 0, 0, 2800, 1, *t23),
                (15, 0, 0, 0, 2800, 1, *t23),       # open
                (1000, 0, 0, 0, 2800, 1, *bad_crc),
                (1015, 0, 0, 0, 2800, 1, *bad_crc), # 1st bad CRC closes valve (errors=1, fault=0)
                (2000, 0, 0, 0, 50, 1, *t23),       # >= 2000 ms since last_done=15 -> stall=1, wdt_feed=0
                (2015, 0, 0, 0, 50, 1, *t23),       # 2nd error (ADC<100) -> SensorFault=1
                (2500, 0, 1, 0, 2800, 1, *t23),     # Reset clears faults & starts fresh poll
                (2515, 0, 0, 0, 2800, 1, *t23),     # Valid sample -> re-opens valve!
                (32515, 0, 0, 0, 2800, 1, *t23),    # 30000 ms open watchdog -> ValveTimeoutAlarm=1
            ],
        ),
    ]
    lines = [
        "scenario,scan,now_ms,manual_cmd,reset_cmd,tank_low,raw_adc,i2c_ack,"
        "b0,b1,crct,b3,b4,crch,"
        "await_conv,temp_tenths,soil_pct,consec_errors,sensor_fault,frost_lock,"
        "valve_timeout,stall_fault,manual_rejected,valve_cmd,alarm_led,wdt_feed"
    ]
    for scen, steps in raw_scenarios:
        mem = {}
        for idx, (now_ms, man, rst, tank, adc, ack, b0, b1, crct, b3, b4, crch) in enumerate(steps, 1):
            out = dosing_step(
                {
                    "NowMs": now_ms,
                    "ManualCmd": bool(man),
                    "ResetCmd": bool(rst),
                    "TankLow": bool(tank),
                    "RawAdc": adc,
                    "I2cAck": bool(ack),
                    "ShtB0": b0,
                    "ShtB1": b1,
                    "ShtCrcT": crct,
                    "ShtB3": b3,
                    "ShtB4": b4,
                    "ShtCrcH": crch,
                },
                mem,
            )
            lines.append(
                ",".join(
                    [
                        scen,
                        str(idx),
                        str(now_ms),
                        str(man),
                        str(rst),
                        str(tank),
                        str(adc),
                        str(ack),
                        str(b0),
                        str(b1),
                        str(crct),
                        str(b3),
                        str(b4),
                        str(crch),
                        str(int(out["AwaitConv"])),
                        str(out["TempTenths"]),
                        str(out["SoilPct"]),
                        str(out["ConsecErrors"]),
                        str(int(out["SensorFault"])),
                        str(int(out["FrostLock"])),
                        str(int(out["ValveTimeoutAlarm"])),
                        str(int(out["StallFault"])),
                        str(int(out["ManualRejected"])),
                        str(int(out["ValveCmd"])),
                        str(int(out["AlarmLed"])),
                        str(int(out["WdtFeed"])),
                    ]
                )
            )
    (CASE / "trace.csv").write_text("\n".join(lines) + "\n", encoding="utf-8")


def check_model(scenarios):
    for _, rows in scenarios:
        mem = {}
        for row in rows:
            out = dosing_step(read_inputs(row), mem)
            expect("Reference model", row, tuple(out[k] for k in OUTPUTS))


def check_native(args, source, scenarios, directory, includes, lib):
    exe = compile_native(
        args.plc,
        args.cc,
        [source],
        DRIVER,
        directory,
        "chemical_dosing",
        includes,
        lib / "libiec61131std.a",
    )
    for _, rows in scenarios:
        samples = "\n".join(
            f"{r['now_ms']} {r['manual_cmd']} {r['reset_cmd']} {r['tank_low']} "
            f"{r['raw_adc']} {r['i2c_ack']} {r['b0']} {r['b1']} {r['crct']} {r['b3']} {r['b4']} {r['crch']}"
            for r in rows
        ) + "\n"
        lines = run([exe], samples).splitlines()
        if len(lines) != len(rows):
            raise ValueError("Native scan count mismatch")
        for row, line in zip(rows, lines, strict=True):
            expect("ST/RuSTy", row, tuple(int(part) for part in line.split(",")))


def build_diagrams(fbd_path, cfc_path, grafcet_path):
    """Build editable FBD, CFC, and GRAFCET diagrams for ST-026."""
    fbd = FbdBuilder("OB_MAIN", "ST-026 Asynchronous Chemical Dosing")
    for name, typ, init in (
        ("NowMs", "DINT", "0"),
        ("ManualCmd", "BOOL", "FALSE"),
        ("ResetCmd", "BOOL", "FALSE"),
        ("TankLow", "BOOL", "FALSE"),
        ("RawAdc", "DINT", "2600"),
        ("I2cAck", "BOOL", "TRUE"),
        ("ShtB0", "BYTE", "99"),
        ("ShtB1", "BYTE", "121"),
        ("ShtCrcT", "BYTE", "0"),
        ("ShtB3", "BYTE", "128"),
        ("ShtB4", "BYTE", "0"),
        ("ShtCrcH", "BYTE", "0"),
        ("AwaitConv", "BOOL", "FALSE"),
        ("TempTenths", "DINT", "230"),
        ("SoilPct", "DINT", "30"),
        ("ConsecErrors", "DINT", "0"),
        ("SensorFault", "BOOL", "FALSE"),
        ("FrostLock", "BOOL", "FALSE"),
        ("ValveTimeoutAlarm", "BOOL", "FALSE"),
        ("StallFault", "BOOL", "FALSE"),
        ("ManualRejected", "BOOL", "FALSE"),
        ("ValveCmd", "BOOL", "FALSE"),
        ("AlarmLed", "BOOL", "FALSE"),
        ("WdtFeed", "BOOL", "TRUE"),
    ):
        fbd.variable(name, typ, init)
    sources = {pin: fbd.source(pin) for pin in PINS}
    blk = fbd.block("DosingStationCtrl", sources, outputs=OUTPUTS, instance="DosingInst")
    for name in OUTPUTS:
        fbd.sink(name, blk, port=name)
    fbd.write(fbd_path)

    cfc = DrawioBuilder("ST-026 CFC", "st-026-cfc")
    cfc_inits = {
        "NowMs": "0",
        "ManualCmd": "FALSE",
        "ResetCmd": "FALSE",
        "TankLow": "FALSE",
        "RawAdc": "2600",
        "I2cAck": "TRUE",
        "ShtB0": "99",
        "ShtB1": "121",
        "ShtCrcT": "0",
        "ShtB3": "128",
        "ShtB4": "0",
        "ShtCrcH": "0",
    }
    cfc_sources = {pin: cfc.source(pin, cfc_inits[pin]) for pin in PINS}
    cfc_blk = cfc.block("DosingStationCtrl", instance="DosingInst", outputs=OUTPUTS)
    for pin, src_id in cfc_sources.items():
        cfc.wire(src_id, cfc_blk, port=pin)
    for name in OUTPUTS:
        sink_id = cfc.sink(name)
        cfc.wire(cfc_blk, sink_id, out_port=name)
    cfc.write(cfc_path)

    graf = DrawioBuilder("ST-026 GRAFCET", "st-026-grafcet")
    s_idle = graf.step("IdleReady", initial=True, on_scan="Tick()")
    s_conv = graf.step("AwaitingI2c", on_scan="Tick()")
    s_open = graf.step("DosingOpen", on_scan="Tick()")
    s_alarm = graf.step("AlarmCutoff", on_scan="Tick()")
    for src, dst, cond in (
        (s_idle, s_alarm, "AlarmLed"),
        (s_idle, s_conv, "(NOT AlarmLed) AND AwaitConv"),
        (s_idle, s_open, "(NOT AlarmLed) AND ValveCmd"),
        (s_conv, s_alarm, "AlarmLed"),
        (s_conv, s_open, "(NOT AlarmLed) AND (NOT AwaitConv) AND ValveCmd"),
        (s_conv, s_idle, "(NOT AlarmLed) AND (NOT AwaitConv) AND (NOT ValveCmd)"),
        (s_open, s_alarm, "AlarmLed"),
        (s_open, s_idle, "(NOT AlarmLed) AND (NOT ValveCmd)"),
        (s_alarm, s_idle, "NOT AlarmLed"),
    ):
        graf.transition(cond, (src,), (dst,))
    graf.write(grafcet_path)


def main():
    parser = add_common_args(argparse.ArgumentParser(description=__doc__))
    parser.add_argument("--write-diagrams", action="store_true")
    parser.add_argument("--write-trace", action="store_true")
    args = parser.parse_args()

    fbd = CASE / "fbd/chemical-dosing.xml"
    cfc = CASE / "cfc/chemical-dosing.drawio"
    graf = CASE / "grafcet/chemical-dosing.drawio"
    if args.write_diagrams:
        fbd.parent.mkdir(parents=True, exist_ok=True)
        cfc.parent.mkdir(parents=True, exist_ok=True)
        graf.parent.mkdir(parents=True, exist_ok=True)
        build_diagrams(fbd, cfc, graf)
    if args.write_trace:
        _write_trace()
    if args.write_diagrams or args.write_trace:
        return

    source = compose_or_verify(CASE, ("chemical-dosing",), CASE / "st/chemical-dosing.st", args.compose)
    tc6_schema = Path(args.tc6_schema) if args.tc6_schema else None
    verify_ld_xml(
        CASE / "ld/chemical-dosing.ladder",
        CASE / "ld/chemical-dosing.xml",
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
        ("ladder", CASE / "ld/chemical-dosing.ladder"),
        ("sfc", CASE / "sfc/chemical-dosing.sfc"),
    ):
        print(roundtrip(args.dendri.resolve(), lang, path), flush=True)
    probe = subprocess.run(
        [str(args.dendri.resolve()), "roundtrip", "--lang", "st", str(CASE / "st/probe_var_external.st")],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if probe.returncode == 0 or "ERR_TOML_SYNTAX" not in (probe.stdout + probe.stderr):
        raise ValueError("VAR_EXTERNAL probe did not reproduce ERR_TOML_SYNTAX as expected")
    run([args.plc, "--check", str(CASE / "st/probe_var_external.st")])
    print("VAR_EXTERNAL boundary probe verified")

    ld_st_text = translate(args.dendri.resolve(), "ladder", "st", CASE / "ld/chemical-dosing.ladder")
    includes, lib = stdlib_flags(args)
    with TemporaryDirectory(prefix="st-026-") as tmpdir:
        directory = Path(tmpdir)
        ld_st = directory / "ld_as_st.st"
        ld_st.write_text(ld_st_text, encoding="utf-8")
        print(roundtrip(args.dendri.resolve(), "st", ld_st), flush=True)
        run([args.plc, *includes, "--check", str(source)])
        check_native(args, source, scenarios, directory, includes, lib)
        print(f"ST/RuSTy: SHT3x CRC-8, 15 ms async wait, hysteresis and watchdogs match {count} scans")

    callback = lambda kind, pins, memory: dosing_step(pins, memory)
    execute_network("FBD", read_fbd(fbd, decode), scenarios, read_inputs, expect, OUTPUTS, decode,
                    function_blocks={"DosingStationCtrl": callback})
    print(f"FBD: PLCopen TC6 network matches {count} scans")
    execute_network("CFC", read_cfc(cfc, decode), scenarios, read_inputs, expect, OUTPUTS, decode,
                    function_blocks={"DosingStationCtrl": callback})
    print(f"CFC: editable network matches {count} scans")

    def make_helpers(state, inputs):
        def step():
            state.update(dosing_step(inputs, state.setdefault("_mem", {})))
            return 0
        return {"Tick": step}

    initial = {
        "AwaitConv": False,
        "TempTenths": 230,
        "SoilPct": 30,
        "ConsecErrors": 0,
        "SensorFault": False,
        "FrostLock": False,
        "ValveTimeoutAlarm": False,
        "StallFault": False,
        "ManualRejected": False,
        "ValveCmd": False,
        "AlarmLed": False,
        "WdtFeed": True,
    }
    execute_grafcet(read_grafcet(graf), scenarios, read_inputs, expect, OUTPUTS,
                    initial_state=initial, helpers_factory=make_helpers)
    print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
