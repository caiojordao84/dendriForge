#!/usr/bin/env python3
"""Verify ST-027 multi-profile drive across Uno, ESP32, and Pico targets."""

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

CASE = ROOT / "docs/scripts/st/ST-027"
PINS = ("ProfileId", "NowMs", "EnableCmd", "DirReq", "RawAdc", "PwmChannel", "FaultIn", "ResetCmd")
OUTPUTS = (
    "AdcMax",
    "PwmMax",
    "PwmFreqHz",
    "MaxChannels",
    "TargetPermille",
    "CurrentPermille",
    "ActiveDir",
    "RawPwm",
    "DriveEnabled",
    "ChannelFault",
    "AdcFault",
    "FaultLatched",
    "FaultLight",
    "ReversingWait",
)

DRIVER = r"""
#include <stdint.h>
#include <stdio.h>

extern int32_t ProfileId, NowMs, RawAdc, PwmChannel;
extern uint8_t EnableCmd, DirReq, FaultIn, ResetCmd;
extern int32_t AdcMax, PwmMax, PwmFreqHz, MaxChannels, TargetPermille, CurrentPermille, RawPwm;
extern uint8_t ActiveDir, DriveEnabled, ChannelFault, AdcFault, FaultLatched, FaultLight, ReversingWait;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    int32_t prof, now_ms, adc, chan;
    unsigned en, dir, flt, rst;
    int fields;
    while ((fields = scanf("%d %d %u %u %d %d %u %u",
                           &prof, &now_ms, &en, &dir, &adc, &chan, &flt, &rst)) == 8) {
        ProfileId = prof;
        NowMs = now_ms;
        EnableCmd = en != 0;
        DirReq = dir != 0;
        RawAdc = adc;
        PwmChannel = chan;
        FaultIn = flt != 0;
        ResetCmd = rst != 0;
        OB_MAIN(OB_MAIN_instance);
        printf("%d,%d,%d,%d,%d,%d,%u,%d,%u,%u,%u,%u,%u,%u\n",
               AdcMax, PwmMax, PwmFreqHz, MaxChannels,
               TargetPermille, CurrentPermille, (unsigned)ActiveDir, RawPwm,
               (unsigned)DriveEnabled, (unsigned)ChannelFault, (unsigned)AdcFault,
               (unsigned)FaultLatched, (unsigned)FaultLight, (unsigned)ReversingWait);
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
        "ProfileId": int(row["profile_id"]),
        "NowMs": int(row["now_ms"]),
        "EnableCmd": row["enable_cmd"] == "1",
        "DirReq": row["dir_req"] == "1",
        "RawAdc": int(row["raw_adc"]),
        "PwmChannel": int(row["pwm_channel"]),
        "FaultIn": row["fault_in"] == "1",
        "ResetCmd": row["reset_cmd"] == "1",
    }


def _profile_caps(prof):
    if prof == 0:
        return 1023, 255, 490, 6
    if prof == 1:
        return 4095, 1023, 5000, 16
    if prof == 2:
        return 4095, 4095, 20000, 16
    return 1023, 255, 490, 6


def _adc_to_pm(raw, max_adc):
    pm = ((raw * 1000) + (max_adc // 2)) // max_adc
    if pm < 50:
        return 0
    return min(1000, pm)


def _pm_to_pwm(pm, max_pwm):
    if pm <= 0:
        return 0
    if pm >= 1000:
        return max_pwm
    return ((pm * max_pwm) + 500) // 1000


def _ramp(cur, goal):
    if cur < goal:
        return min(goal, cur + 100)
    if cur > goal:
        return max(goal, cur - 100)
    return cur


def drive_step(pins, mem):
    if not mem:
        mem.update(last_tick=-10, cur_pm=0, active_dir=False, fault=False, prev_reset=False)
    prof = int(pins["ProfileId"])
    now = int(pins["NowMs"])
    en = bool(pins["EnableCmd"])
    dir_req = bool(pins["DirReq"])
    adc = int(pins["RawAdc"])
    chan = int(pins["PwmChannel"])
    flt = bool(pins["FaultIn"])
    rst = bool(pins["ResetCmd"])

    rst_edge = rst and (not mem["prev_reset"])
    mem["prev_reset"] = rst

    prof_bad = prof < 0 or prof > 2
    adc_max, pwm_max, freq_hz, max_ch = _profile_caps(prof)
    ch_fault = prof_bad or chan < 0 or chan >= max_ch
    adc_fault = adc < 0 or adc > adc_max

    if flt or ch_fault or adc_fault:
        mem["fault"] = True
    elif rst_edge:
        mem["fault"] = False

    if mem["fault"]:
        mem["cur_pm"] = 0
        mem["last_tick"] = now - 10
        return {
            "AdcMax": adc_max,
            "PwmMax": pwm_max,
            "PwmFreqHz": freq_hz,
            "MaxChannels": max_ch,
            "TargetPermille": 0,
            "CurrentPermille": 0,
            "ActiveDir": mem["active_dir"],
            "RawPwm": 0,
            "DriveEnabled": False,
            "ChannelFault": ch_fault,
            "AdcFault": adc_fault,
            "FaultLatched": True,
            "FaultLight": True,
            "ReversingWait": False,
        }

    target_pm = _adc_to_pm(adc, adc_max) if en else 0
    if now - mem["last_tick"] >= 10:
        mem["last_tick"] = now
        if dir_req != mem["active_dir"] and mem["cur_pm"] > 0:
            rev_wait = True
            goal = 0
        else:
            if mem["cur_pm"] == 0:
                mem["active_dir"] = dir_req
            rev_wait = False
            goal = target_pm
        mem["cur_pm"] = _ramp(mem["cur_pm"], goal)
        if mem["cur_pm"] == 0 and dir_req != mem["active_dir"]:
            mem["active_dir"] = dir_req
            rev_wait = False
    else:
        rev_wait = dir_req != mem["active_dir"] and mem["cur_pm"] > 0

    raw_pwm = _pm_to_pwm(mem["cur_pm"], pwm_max)
    return {
        "AdcMax": adc_max,
        "PwmMax": pwm_max,
        "PwmFreqHz": freq_hz,
        "MaxChannels": max_ch,
        "TargetPermille": target_pm,
        "CurrentPermille": mem["cur_pm"],
        "ActiveDir": mem["active_dir"],
        "RawPwm": raw_pwm,
        "DriveEnabled": en or mem["cur_pm"] > 0,
        "ChannelFault": False,
        "AdcFault": False,
        "FaultLatched": False,
        "FaultLight": False,
        "ReversingWait": rev_wait,
    }


def expect(label, row, values):
    got = tuple(int(bool(v)) if isinstance(v, bool) else int(v) for v in values)
    want = tuple(
        int(row[k])
        for k in (
            "adc_max",
            "pwm_max",
            "pwm_freq_hz",
            "max_channels",
            "target_pm",
            "current_pm",
            "active_dir",
            "raw_pwm",
            "drive_enabled",
            "channel_fault",
            "adc_fault",
            "fault_latched",
            "fault_light",
            "rev_wait",
        )
    )
    if got != want:
        raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: {got} != {want}")


def _write_trace():
    # Common logical ramp sequence verified across Uno (50%=128), ESP32 (50%=512), Pico (50%=2048)
    s1 = [
        (0, 0, 1, 0, 512, 3, 0, 0),
        (0, 10, 1, 0, 512, 3, 0, 0),
        (0, 20, 1, 0, 512, 3, 0, 0),
        (0, 30, 1, 0, 512, 3, 0, 0),
        (0, 40, 1, 0, 512, 3, 0, 0),   # 500‰ -> PWM=128
        (0, 50, 1, 1, 512, 3, 0, 0),   # 400‰
        (0, 60, 1, 1, 512, 3, 0, 0),   # 300‰
        (0, 70, 1, 1, 512, 3, 0, 0),   # 200‰
        (0, 80, 1, 1, 512, 3, 0, 0),   # 100‰
        (0, 90, 1, 1, 512, 3, 0, 0),   # 0‰ -> flips active_dir=1 safely at 0 PWM!
        (0, 100, 1, 1, 1023, 3, 0, 0), # 100‰ reverse
        (0, 140, 1, 1, 1023, 3, 0, 0), # 200‰
    ]
    # Test ESP32 50% = 512 and 100% = 1023, Pico 50% = 2048 and 100% = 4095, and deadband
    s2 = [
        (1, 0, 1, 0, 40, 6, 0, 0),     # deadband <50‰ -> 0, channel 6 valid on ESP32!
        (1, 10, 1, 0, 2048, 6, 0, 0),  # 100‰
        (1, 20, 1, 0, 2048, 6, 0, 0),
        (1, 30, 1, 0, 2048, 6, 0, 0),
        (1, 40, 1, 0, 2048, 6, 0, 0),
        (1, 50, 1, 0, 2048, 6, 0, 0),  # 500‰ -> ESP32 PWM=512!
        (2, 60, 1, 0, 2048, 15, 0, 0), # Pico profile: 600‰? Wait 2048/4095=500‰ -> reaches 500‰ target -> PWM=2048!
        (2, 70, 1, 0, 4095, 15, 0, 0), # 600‰ -> 2457
    ]
    # Channel 6 rejected on Uno (max 6) and fault latch + reset recovery
    s3 = [
        (0, 0, 1, 0, 512, 5, 0, 0),    # channel 5 valid
        (0, 10, 1, 0, 512, 6, 0, 0),   # channel 6 rejected on Uno -> instant cutoff!
        (0, 20, 1, 0, 512, 5, 0, 1),   # ResetCmd clears fault -> resumes 100‰
        (0, 30, 1, 0, 1024, 5, 0, 0),  # ADC 1024 > 1023 -> AdcFault cutoff
        (0, 40, 1, 0, 512, 5, 0, 1),   # Reset clears
    ]
    raw_scenarios = [
        ("uno_ramp_reverse_and_scale", s1),
        ("esp32_pico_scales_and_ch15", s2),
        ("channel_capacity_and_adc_fault", s3),
    ]
    lines = [
        "scenario,scan,profile_id,now_ms,enable_cmd,dir_req,raw_adc,pwm_channel,fault_in,reset_cmd,"
        "adc_max,pwm_max,pwm_freq_hz,max_channels,target_pm,current_pm,active_dir,raw_pwm,"
        "drive_enabled,channel_fault,adc_fault,fault_latched,fault_light,rev_wait"
    ]
    for scen, steps in raw_scenarios:
        mem = {}
        for idx, (prof, now_ms, en, dir_r, adc, chan, flt, rst) in enumerate(steps, 1):
            out = drive_step(
                {
                    "ProfileId": prof,
                    "NowMs": now_ms,
                    "EnableCmd": bool(en),
                    "DirReq": bool(dir_r),
                    "RawAdc": adc,
                    "PwmChannel": chan,
                    "FaultIn": bool(flt),
                    "ResetCmd": bool(rst),
                },
                mem,
            )
            lines.append(
                ",".join(
                    [
                        scen,
                        str(idx),
                        str(prof),
                        str(now_ms),
                        str(en),
                        str(dir_r),
                        str(adc),
                        str(chan),
                        str(flt),
                        str(rst),
                        str(out["AdcMax"]),
                        str(out["PwmMax"]),
                        str(out["PwmFreqHz"]),
                        str(out["MaxChannels"]),
                        str(out["TargetPermille"]),
                        str(out["CurrentPermille"]),
                        str(int(out["ActiveDir"])),
                        str(out["RawPwm"]),
                        str(int(out["DriveEnabled"])),
                        str(int(out["ChannelFault"])),
                        str(int(out["AdcFault"])),
                        str(int(out["FaultLatched"])),
                        str(int(out["FaultLight"])),
                        str(int(out["ReversingWait"])),
                    ]
                )
            )
    (CASE / "trace.csv").write_text("\n".join(lines) + "\n", encoding="utf-8")


def check_model(scenarios):
    for _, rows in scenarios:
        mem = {}
        for row in rows:
            out = drive_step(read_inputs(row), mem)
            expect("Reference model", row, tuple(out[k] for k in OUTPUTS))


def check_native(args, source, scenarios, directory):
    exe = compile_native(args.plc, args.cc, [source], DRIVER, directory, "multi_profile_drive")
    for _, rows in scenarios:
        samples = "\n".join(
            f"{r['profile_id']} {r['now_ms']} {r['enable_cmd']} {r['dir_req']} "
            f"{r['raw_adc']} {r['pwm_channel']} {r['fault_in']} {r['reset_cmd']}"
            for r in rows
        ) + "\n"
        lines = run([exe], samples).splitlines()
        if len(lines) != len(rows):
            raise ValueError("Native scan count mismatch")
        for row, line in zip(rows, lines, strict=True):
            expect("ST/RuSTy", row, tuple(int(part) for part in line.split(",")))


def build_diagrams(fbd_path, cfc_path, grafcet_path):
    """Build editable FBD, CFC, and GRAFCET diagrams for ST-027."""
    fbd = FbdBuilder("OB_MAIN", "ST-027 Multi-Profile Drive")
    for name, typ, init in (
        ("ProfileId", "DINT", "0"),
        ("NowMs", "DINT", "0"),
        ("EnableCmd", "BOOL", "FALSE"),
        ("DirReq", "BOOL", "FALSE"),
        ("RawAdc", "DINT", "0"),
        ("PwmChannel", "DINT", "0"),
        ("FaultIn", "BOOL", "FALSE"),
        ("ResetCmd", "BOOL", "FALSE"),
        ("AdcMax", "DINT", "1023"),
        ("PwmMax", "DINT", "255"),
        ("PwmFreqHz", "DINT", "490"),
        ("MaxChannels", "DINT", "6"),
        ("TargetPermille", "DINT", "0"),
        ("CurrentPermille", "DINT", "0"),
        ("ActiveDir", "BOOL", "FALSE"),
        ("RawPwm", "DINT", "0"),
        ("DriveEnabled", "BOOL", "FALSE"),
        ("ChannelFault", "BOOL", "FALSE"),
        ("AdcFault", "BOOL", "FALSE"),
        ("FaultLatched", "BOOL", "FALSE"),
        ("FaultLight", "BOOL", "FALSE"),
        ("ReversingWait", "BOOL", "FALSE"),
    ):
        fbd.variable(name, typ, init)
    sources = {pin: fbd.source(pin) for pin in PINS}
    blk = fbd.block("MultiProfileDriveCtrl", sources, outputs=OUTPUTS, instance="DriveInst")
    for name in OUTPUTS:
        fbd.sink(name, blk, port=name)
    fbd.write(fbd_path)

    cfc = DrawioBuilder("ST-027 CFC", "st-027-cfc")
    cfc_sources = {
        pin: cfc.source(pin, "FALSE" if pin in ("EnableCmd", "DirReq", "FaultIn", "ResetCmd") else "0")
        for pin in PINS
    }
    cfc_blk = cfc.block("MultiProfileDriveCtrl", instance="DriveInst", outputs=OUTPUTS)
    for pin, src_id in cfc_sources.items():
        cfc.wire(src_id, cfc_blk, port=pin)
    for name in OUTPUTS:
        sink_id = cfc.sink(name)
        cfc.wire(cfc_blk, sink_id, out_port=name)
    cfc.write(cfc_path)

    graf = DrawioBuilder("ST-027 GRAFCET", "st-027-grafcet")
    s_idle = graf.step("Idle", initial=True, on_scan="Tick()")
    s_run = graf.step("Running", on_scan="Tick()")
    s_rev = graf.step("Reversing", on_scan="Tick()")
    s_flt = graf.step("FaultStop", on_scan="Tick()")
    for src, dst, cond in (
        (s_idle, s_flt, "FaultLatched"),
        (s_idle, s_rev, "(NOT FaultLatched) AND ReversingWait"),
        (s_idle, s_run, "(NOT FaultLatched) AND (NOT ReversingWait) AND (CurrentPermille > 0)"),
        (s_run, s_flt, "FaultLatched"),
        (s_run, s_rev, "(NOT FaultLatched) AND ReversingWait"),
        (s_run, s_idle, "(NOT FaultLatched) AND (NOT ReversingWait) AND (CurrentPermille = 0)"),
        (s_rev, s_flt, "FaultLatched"),
        (s_rev, s_run, "(NOT FaultLatched) AND (NOT ReversingWait) AND (CurrentPermille > 0)"),
        (s_rev, s_idle, "(NOT FaultLatched) AND (NOT ReversingWait) AND (CurrentPermille = 0)"),
        (s_flt, s_idle, "NOT FaultLatched"),
    ):
        graf.transition(cond, (src,), (dst,))
    graf.write(grafcet_path)


def main():
    parser = add_common_args(argparse.ArgumentParser(description=__doc__))
    parser.add_argument("--write-diagrams", action="store_true")
    parser.add_argument("--write-trace", action="store_true")
    args = parser.parse_args()

    fbd = CASE / "fbd/multi-profile-drive.xml"
    cfc = CASE / "cfc/multi-profile-drive.drawio"
    graf = CASE / "grafcet/multi-profile-drive.drawio"
    if args.write_diagrams:
        fbd.parent.mkdir(parents=True, exist_ok=True)
        cfc.parent.mkdir(parents=True, exist_ok=True)
        graf.parent.mkdir(parents=True, exist_ok=True)
        build_diagrams(fbd, cfc, graf)
    if args.write_trace:
        _write_trace()
    if args.write_diagrams or args.write_trace:
        return

    source = compose_or_verify(CASE, ("multi-profile-drive",), CASE / "st/multi-profile-drive.st", args.compose)
    tc6_schema = Path(args.tc6_schema) if args.tc6_schema else None
    verify_ld_xml(
        CASE / "ld/multi-profile-drive.ladder",
        CASE / "ld/multi-profile-drive.xml",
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
        ("ladder", CASE / "ld/multi-profile-drive.ladder"),
        ("sfc", CASE / "sfc/multi-profile-drive.sfc"),
    ):
        print(roundtrip(args.dendri.resolve(), lang, path), flush=True)
    probe = subprocess.run(
        [str(args.dendri.resolve()), "roundtrip", "--lang", "st", str(CASE / "st/probe_configuration_at.st")],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if probe.returncode == 0 or "ERR_TOML_SYNTAX" not in (probe.stdout + probe.stderr):
        raise ValueError("CONFIGURATION/AT probe did not reproduce ERR_TOML_SYNTAX as expected")
    plc_probe = subprocess.run(
        [str(args.plc), "--check", str(CASE / "st/probe_configuration_at.st")],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if plc_probe.returncode == 0 or "E007" not in (plc_probe.stdout + plc_probe.stderr):
        raise ValueError("CONFIGURATION/AT probe did not reproduce RuSTy E007 as expected")
    print("CONFIGURATION / AT boundary probe verified")

    ld_st_text = translate(args.dendri.resolve(), "ladder", "st", CASE / "ld/multi-profile-drive.ladder")
    with TemporaryDirectory(prefix="st-027-") as tmpdir:
        directory = Path(tmpdir)
        ld_st = directory / "ld_as_st.st"
        ld_st.write_text(ld_st_text, encoding="utf-8")
        print(roundtrip(args.dendri.resolve(), "st", ld_st), flush=True)
        run([args.plc, "--check", str(source)])
        check_native(args, source, scenarios, directory)
        print(f"ST/RuSTy: Uno/ESP32/Pico scales, channel capacity, and safe reversal match {count} scans")

    callback = lambda kind, pins, memory: drive_step(pins, memory)
    execute_network("FBD", read_fbd(fbd, decode), scenarios, read_inputs, expect, OUTPUTS, decode,
                    function_blocks={"MultiProfileDriveCtrl": callback})
    print(f"FBD: PLCopen TC6 network matches {count} scans")
    execute_network("CFC", read_cfc(cfc, decode), scenarios, read_inputs, expect, OUTPUTS, decode,
                    function_blocks={"MultiProfileDriveCtrl": callback})
    print(f"CFC: editable network matches {count} scans")

    def make_helpers(state, inputs):
        def step():
            state.update(drive_step(inputs, state.setdefault("_mem", {})))
            return 0
        return {"Tick": step}

    initial = {
        "AdcMax": 1023,
        "PwmMax": 255,
        "PwmFreqHz": 490,
        "MaxChannels": 6,
        "TargetPermille": 0,
        "CurrentPermille": 0,
        "ActiveDir": False,
        "RawPwm": 0,
        "DriveEnabled": False,
        "ChannelFault": False,
        "AdcFault": False,
        "FaultLatched": False,
        "FaultLight": False,
        "ReversingWait": False,
    }
    execute_grafcet(read_grafcet(graf), scenarios, read_inputs, expect, OUTPUTS,
                    initial_state=initial, helpers_factory=make_helpers)
    print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
