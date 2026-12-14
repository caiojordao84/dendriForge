#!/usr/bin/env python3
"""Verify ST-025 dual-MCU vision inspection cell across six views."""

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

CASE = ROOT / "docs/scripts/st/ST-025"
PINS = ("NowMs", "RxByteValid", "RxByte", "RangeSampleValid", "RangeSampleMm")
OUTPUTS = (
    "CameraLinked",
    "LastSeq",
    "ValidFrames",
    "ObsValid",
    "ObsOffset",
    "CrcErrors",
    "StaleSeqCount",
    "RawDistMm",
    "FilteredDistMm",
    "MotionActive",
    "LinkLostLight",
    "BasePwm",
    "LeftPwm",
    "RightPwm",
)

DRIVER = r"""
#include <stdint.h>
#include <stdio.h>

extern int32_t NowMs, RangeSampleMm;
extern uint8_t RxByteValid, RxByte, RangeSampleValid;
extern uint8_t CameraLinked, ObsValid, MotionActive, LinkLostLight;
extern int32_t LastSeq, ValidFrames, ObsOffset, CrcErrors, StaleSeqCount;
extern int32_t RawDistMm, FilteredDistMm, BasePwm, LeftPwm, RightPwm;
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    int32_t now_ms, range_mm;
    unsigned rx_v, rx_b, rng_v;
    int fields;
    while ((fields = scanf("%d %u %u %u %d", &now_ms, &rx_v, &rx_b, &rng_v, &range_mm)) == 5) {
        NowMs = now_ms;
        RxByteValid = rx_v != 0;
        RxByte = (uint8_t)rx_b;
        RangeSampleValid = rng_v != 0;
        RangeSampleMm = range_mm;
        OB_MAIN(OB_MAIN_instance);
        printf("%u,%d,%d,%u,%d,%d,%d,%d,%d,%u,%u,%d,%d,%d\n",
               (unsigned)CameraLinked, LastSeq, ValidFrames, (unsigned)ObsValid,
               ObsOffset, CrcErrors, StaleSeqCount, RawDistMm, FilteredDistMm,
               (unsigned)MotionActive, (unsigned)LinkLostLight, BasePwm, LeftPwm, RightPwm);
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
        "RxByteValid": row["rx_byte_valid"] == "1",
        "RxByte": int(row["rx_byte"]),
        "RangeSampleValid": row["range_valid"] == "1",
        "RangeSampleMm": int(row["range_mm"]),
    }


def _crc8(b1, b2, b3):
    crc = 0
    for byte in (b1, b2, b3):
        crc ^= byte
        for _ in range(8):
            crc = ((crc << 1) ^ 0x07) & 0xFF if (crc & 0x80) else (crc << 1) & 0xFF
    return crc


def make_frame(seq, valid, offset):
    enc_off = offset + 63
    crc = _crc8(seq, valid, enc_off)
    return [0xA5, seq, valid, enc_off, (crc >> 4) & 0x0F, crc & 0x0F]


def _trunc_div(a, b):
    return int(a / b)


def vision_step(pins, mem):
    if not mem:
        mem.update(
            linked=False,
            last_seq=0,
            valid_frames=0,
            obs_valid=False,
            obs_offset=0,
            last_cam_ms=0,
            crc_errors=0,
            stale_seq=0,
            raw_dist=0,
            ema_q8=0,
            filt_dist=0,
            last_range_ms=0,
            rx_buf=[],
        )
    now = int(pins["NowMs"])
    rx_valid = bool(pins["RxByteValid"])
    rx_byte = int(pins["RxByte"]) & 0xFF
    rng_valid = bool(pins["RangeSampleValid"])
    rng_mm = int(pins["RangeSampleMm"])

    if mem["linked"] and now - mem["last_cam_ms"] >= 300:
        mem["linked"] = False
        mem["valid_frames"] = 0
        mem["rx_buf"] = []
    if mem["raw_dist"] > 0 and now - mem["last_range_ms"] >= 150:
        mem["raw_dist"] = 0
        mem["ema_q8"] = 0
        mem["filt_dist"] = 0

    if rx_valid:
        buf = mem["rx_buf"]
        if not buf:
            if rx_byte == 0xA5:
                mem["rx_buf"] = [rx_byte]
        elif rx_byte == 0xA5:
            mem["rx_buf"] = [rx_byte]
        else:
            buf.append(rx_byte)
            if len(buf) == 6:
                mem["rx_buf"] = []
                _, seq, v, enc_off, hi, lo = buf
                if seq > 127 or v > 1 or enc_off > 126 or hi > 15 or lo > 15:
                    mem["crc_errors"] += 1
                elif (hi * 16 + lo) != _crc8(seq, v, enc_off):
                    mem["crc_errors"] += 1
                else:
                    forward = (seq + 128 - mem["last_seq"]) % 128
                    if mem["linked"] and (forward == 0 or forward >= 64):
                        mem["stale_seq"] += 1
                    else:
                        mem["linked"] = True
                        mem["last_seq"] = seq
                        mem["last_cam_ms"] = now
                        mem["obs_valid"] = v == 1
                        mem["obs_offset"] = enc_off - 63
                        if not mem["obs_valid"]:
                            mem["valid_frames"] = 0
                        elif mem["valid_frames"] < 2:
                            mem["valid_frames"] += 1

    if rng_valid:
        if rng_mm < 20 or rng_mm > 4000:
            mem["raw_dist"] = 0
            mem["ema_q8"] = 0
            mem["filt_dist"] = 0
        else:
            sample_q8 = rng_mm * 256
            mem["ema_q8"] = sample_q8 if mem["raw_dist"] == 0 else (3 * mem["ema_q8"] + sample_q8) // 4
            mem["raw_dist"] = rng_mm
            mem["last_range_ms"] = now
            mem["filt_dist"] = (mem["ema_q8"] + 128) // 256

    motion = mem["linked"] and mem["valid_frames"] >= 2 and mem["raw_dist"] > 250
    if not motion:
        base = left = right = 0
    else:
        base = 64 if (mem["raw_dist"] <= 450 or mem["filt_dist"] <= 450) else 120
        turn = _trunc_div(mem["obs_offset"], 2)
        left = max(0, min(255, base + turn))
        right = max(0, min(255, base - turn))

    return {
        "CameraLinked": mem["linked"],
        "LastSeq": mem["last_seq"],
        "ValidFrames": mem["valid_frames"],
        "ObsValid": mem["obs_valid"],
        "ObsOffset": mem["obs_offset"],
        "CrcErrors": mem["crc_errors"],
        "StaleSeqCount": mem["stale_seq"],
        "RawDistMm": mem["raw_dist"],
        "FilteredDistMm": mem["filt_dist"],
        "MotionActive": motion,
        "LinkLostLight": not mem["linked"],
        "BasePwm": base,
        "LeftPwm": left,
        "RightPwm": right,
    }


def expect(label, row, values):
    got = tuple(int(bool(v)) if isinstance(v, bool) else int(v) for v in values)
    want = tuple(
        int(row[k])
        for k in (
            "camera_linked",
            "last_seq",
            "valid_frames",
            "obs_valid",
            "obs_offset",
            "crc_errors",
            "stale_seq",
            "raw_dist_mm",
            "filt_dist_mm",
            "motion_active",
            "link_lost_light",
            "base_pwm",
            "left_pwm",
            "right_pwm",
        )
    )
    if got != want:
        raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: {got} != {want}")


def _write_trace():
    # Golden frame A5 7F 01 61 01 05 sanity check
    golden = make_frame(127, 1, 34)
    assert golden == [0xA5, 0x7F, 0x01, 0x61, 0x01, 0x05], golden

    def byte_stream(start_t, dt, raw_bytes, rng_at=None):
        rng_at = rng_at or {}
        out = []
        for idx, b in enumerate(raw_bytes):
            t = start_t + idx * dt
            rv, rm = rng_at.get(idx, (0, 0))
            out.append((t, 1, b, rv, rm))
        return out

    s1 = (
        # First observation left.pgm (-34, seq=126) + 600 mm range
        byte_stream(0, 1, make_frame(126, 1, -34), {5: (1, 600)})
        # Second observation golden frame (seq=127, +34 = right.pgm) -> arms! 120 +/- 17 -> 137/103
        + byte_stream(50, 1, golden)
        # Rollover seq=0 center.pgm (0) -> differential 120/120
        + byte_stream(120, 1, make_frame(0, 1, 0), {5: (1, 420)})
    )

    bad_crc = make_frame(2, 1, 0)
    bad_crc[5] ^= 0x01
    s2 = (
        # Arm with seq 0 & seq 1 at 600 mm
        byte_stream(0, 1, make_frame(0, 1, 0), {5: (1, 600)})
        + byte_stream(20, 1, make_frame(1, 1, 34))
        # Truncated prefix [0xA5, 0x02] followed immediately by valid resync seq=2 + blank/dark (valid=0) -> stops!
        + byte_stream(50, 1, [0xA5, 0x02] + make_frame(2, 0, 0))
        # Bad CRC frame does not break resync or update state
        + byte_stream(80, 1, bad_crc)
        # Stale repeat seq=2 ignored; then valid seq=3 & seq=4 re-arm at 240 mm (stopped because <=250 mm!)
        + byte_stream(100, 1, make_frame(2, 1, 0))
        + byte_stream(120, 1, make_frame(3, 1, 0), {5: (1, 240)})
        + byte_stream(140, 1, make_frame(4, 1, 0))
    )

    s3 = (
        # Arm at 600 mm
        byte_stream(0, 1, make_frame(10, 1, 0), {5: (1, 600)})
        + byte_stream(20, 1, make_frame(11, 1, 0))
        # At t=155 ms (>=150 ms since t=5), range expires!
        + [(155, 0, 0, 0, 0)]
        # Fresh range 500 mm rearms at t=170; then t=320 (>=300 ms since t=25) UART expires -> stops!
        + [(170, 0, 0, 1, 500), (320, 0, 0, 0, 0), (330, 0, 0, 1, 500)]
        # Rearm requires TWO valid frames (seq 12 then seq 13)
        + byte_stream(340, 1, make_frame(12, 1, 0))
        + byte_stream(360, 1, make_frame(13, 1, -34))
    )

    raw_scenarios = [
        ("golden_frames_and_ema_slowdown", s1),
        ("resync_bad_crc_stale_and_stop", s2),
        ("timeouts_and_two_frame_rearm", s3),
    ]
    lines = [
        "scenario,scan,now_ms,rx_byte_valid,rx_byte,range_valid,range_mm,"
        "camera_linked,last_seq,valid_frames,obs_valid,obs_offset,crc_errors,stale_seq,"
        "raw_dist_mm,filt_dist_mm,motion_active,link_lost_light,base_pwm,left_pwm,right_pwm"
    ]
    for scen, steps in raw_scenarios:
        mem = {}
        for idx, (now_ms, rx_v, rx_b, rng_v, rng_mm) in enumerate(steps, 1):
            out = vision_step(
                {
                    "NowMs": now_ms,
                    "RxByteValid": bool(rx_v),
                    "RxByte": rx_b,
                    "RangeSampleValid": bool(rng_v),
                    "RangeSampleMm": rng_mm,
                },
                mem,
            )
            lines.append(
                ",".join(
                    [
                        scen,
                        str(idx),
                        str(now_ms),
                        str(rx_v),
                        str(rx_b),
                        str(rng_v),
                        str(rng_mm),
                        str(int(out["CameraLinked"])),
                        str(out["LastSeq"]),
                        str(out["ValidFrames"]),
                        str(int(out["ObsValid"])),
                        str(out["ObsOffset"]),
                        str(out["CrcErrors"]),
                        str(out["StaleSeqCount"]),
                        str(out["RawDistMm"]),
                        str(out["FilteredDistMm"]),
                        str(int(out["MotionActive"])),
                        str(int(out["LinkLostLight"])),
                        str(out["BasePwm"]),
                        str(out["LeftPwm"]),
                        str(out["RightPwm"]),
                    ]
                )
            )
    (CASE / "trace.csv").write_text("\n".join(lines) + "\n", encoding="utf-8")


def check_model(scenarios):
    for _, rows in scenarios:
        mem = {}
        for row in rows:
            out = vision_step(read_inputs(row), mem)
            expect("Reference model", row, tuple(out[k] for k in OUTPUTS))


def check_native(args, source, scenarios, directory, includes, lib):
    exe = compile_native(
        args.plc,
        args.cc,
        [source],
        DRIVER,
        directory,
        "vision_inspection",
        includes,
        lib / "libiec61131std.a",
    )
    for _, rows in scenarios:
        samples = "\n".join(
            f"{r['now_ms']} {r['rx_byte_valid']} {r['rx_byte']} {r['range_valid']} {r['range_mm']}"
            for r in rows
        ) + "\n"
        lines = run([exe], samples).splitlines()
        if len(lines) != len(rows):
            raise ValueError("Native scan count mismatch")
        for row, line in zip(rows, lines, strict=True):
            expect("ST/RuSTy", row, tuple(int(part) for part in line.split(",")))


def build_diagrams(fbd_path, cfc_path, grafcet_path):
    """Build editable FBD, CFC, and GRAFCET diagrams for ST-025."""
    fbd = FbdBuilder("OB_MAIN", "ST-025 Vision Inspection Cell")
    for name, typ, init in (
        ("NowMs", "DINT", "0"),
        ("RxByteValid", "BOOL", "FALSE"),
        ("RxByte", "BYTE", "0"),
        ("RangeSampleValid", "BOOL", "FALSE"),
        ("RangeSampleMm", "DINT", "0"),
        ("CameraLinked", "BOOL", "FALSE"),
        ("LastSeq", "DINT", "0"),
        ("ValidFrames", "DINT", "0"),
        ("ObsValid", "BOOL", "FALSE"),
        ("ObsOffset", "DINT", "0"),
        ("CrcErrors", "DINT", "0"),
        ("StaleSeqCount", "DINT", "0"),
        ("RawDistMm", "DINT", "0"),
        ("FilteredDistMm", "DINT", "0"),
        ("MotionActive", "BOOL", "FALSE"),
        ("LinkLostLight", "BOOL", "TRUE"),
        ("BasePwm", "DINT", "0"),
        ("LeftPwm", "DINT", "0"),
        ("RightPwm", "DINT", "0"),
    ):
        fbd.variable(name, typ, init)
    sources = {pin: fbd.source(pin) for pin in PINS}
    blk = fbd.block("VisionCellCtrl", sources, outputs=OUTPUTS, instance="VisionInst")
    for name in OUTPUTS:
        fbd.sink(name, blk, port=name)
    fbd.write(fbd_path)

    cfc = DrawioBuilder("ST-025 CFC", "st-025-cfc")
    cfc_sources = {
        pin: cfc.source(pin, "FALSE" if pin in ("RxByteValid", "RangeSampleValid") else "0")
        for pin in PINS
    }
    cfc_blk = cfc.block("VisionCellCtrl", instance="VisionInst", outputs=OUTPUTS)
    for pin, src_id in cfc_sources.items():
        cfc.wire(src_id, cfc_blk, port=pin)
    for name in OUTPUTS:
        sink_id = cfc.sink(name)
        cfc.wire(cfc_blk, sink_id, out_port=name)
    cfc.write(cfc_path)

    graf = DrawioBuilder("ST-025 GRAFCET", "st-025-grafcet")
    s_standby = graf.step("Standby", initial=True, on_scan="Tick()")
    s_cruise = graf.step("TrackingCruise", on_scan="Tick()")
    s_slow = graf.step("TrackingSlow", on_scan="Tick()")
    for src, dst, cond in (
        (s_standby, s_cruise, "MotionActive AND (BasePwm = 120)"),
        (s_standby, s_slow, "MotionActive AND (BasePwm = 64)"),
        (s_cruise, s_slow, "MotionActive AND (BasePwm = 64)"),
        (s_cruise, s_standby, "NOT MotionActive"),
        (s_slow, s_cruise, "MotionActive AND (BasePwm = 120)"),
        (s_slow, s_standby, "NOT MotionActive"),
    ):
        graf.transition(cond, (src,), (dst,))
    graf.write(grafcet_path)


def main():
    parser = add_common_args(argparse.ArgumentParser(description=__doc__))
    parser.add_argument("--write-diagrams", action="store_true")
    parser.add_argument("--write-trace", action="store_true")
    args = parser.parse_args()

    fbd = CASE / "fbd/vision-inspection.xml"
    cfc = CASE / "cfc/vision-inspection.drawio"
    graf = CASE / "grafcet/vision-inspection.drawio"
    if args.write_diagrams:
        fbd.parent.mkdir(parents=True, exist_ok=True)
        cfc.parent.mkdir(parents=True, exist_ok=True)
        graf.parent.mkdir(parents=True, exist_ok=True)
        build_diagrams(fbd, cfc, graf)
    if args.write_trace:
        _write_trace()
    if args.write_diagrams or args.write_trace:
        return

    source = compose_or_verify(CASE, ("vision-inspection",), CASE / "st/vision-inspection.st", args.compose)
    tc6_schema = Path(args.tc6_schema) if args.tc6_schema else None
    verify_ld_xml(
        CASE / "ld/vision-inspection.ladder",
        CASE / "ld/vision-inspection.xml",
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
        ("ladder", CASE / "ld/vision-inspection.ladder"),
        ("sfc", CASE / "sfc/vision-inspection.sfc"),
    ):
        print(roundtrip(args.dendri.resolve(), lang, path), flush=True)
    probe = subprocess.run(
        [str(args.dendri.resolve()), "roundtrip", "--lang", "st", str(CASE / "st/probe_ref_null.st")],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if probe.returncode == 0 or "ERR_UNRESOLVED_FUNCTION" not in (probe.stdout + probe.stderr):
        raise ValueError("REF/NULL probe did not reproduce ERR_UNRESOLVED_FUNCTION as expected")
    run([args.plc, "--check", str(CASE / "st/probe_ref_null.st")])
    print("REF_TO / REF() / NULL boundary probe verified")

    ld_st_text = translate(args.dendri.resolve(), "ladder", "st", CASE / "ld/vision-inspection.ladder")
    includes, lib = stdlib_flags(args)
    with TemporaryDirectory(prefix="st-025-") as tmpdir:
        directory = Path(tmpdir)
        ld_st = directory / "ld_as_st.st"
        ld_st.write_text(ld_st_text, encoding="utf-8")
        print(roundtrip(args.dendri.resolve(), "st", ld_st), flush=True)
        run([args.plc, *includes, "--check", str(source)])
        check_native(args, source, scenarios, directory, includes, lib)
        print(f"ST/RuSTy: CRC-8 UART frames, sequence rollover, EMA and timeouts match {count} scans")

    callback = lambda kind, pins, memory: vision_step(pins, memory)
    execute_network("FBD", read_fbd(fbd, decode), scenarios, read_inputs, expect, OUTPUTS, decode,
                    function_blocks={"VisionCellCtrl": callback})
    print(f"FBD: PLCopen TC6 network matches {count} scans")
    execute_network("CFC", read_cfc(cfc, decode), scenarios, read_inputs, expect, OUTPUTS, decode,
                    function_blocks={"VisionCellCtrl": callback})
    print(f"CFC: editable network matches {count} scans")

    def make_helpers(state, inputs):
        def step():
            state.update(vision_step(inputs, state.setdefault("_mem", {})))
            return 0
        return {"Tick": step}

    initial = {
        "CameraLinked": False,
        "LastSeq": 0,
        "ValidFrames": 0,
        "ObsValid": False,
        "ObsOffset": 0,
        "CrcErrors": 0,
        "StaleSeqCount": 0,
        "RawDistMm": 0,
        "FilteredDistMm": 0,
        "MotionActive": False,
        "LinkLostLight": True,
        "BasePwm": 0,
        "LeftPwm": 0,
        "RightPwm": 0,
    }
    execute_grafcet(read_grafcet(graf), scenarios, read_inputs, expect, OUTPUTS,
                    initial_state=initial, helpers_factory=make_helpers)
    print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
