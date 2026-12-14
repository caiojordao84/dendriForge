#!/usr/bin/env python3
"""Verify ST-016 Modbus RTU VFD slave over UART views and watchdog against trace.csv."""

import argparse
from pathlib import Path
import re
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
    stdlib_flags,
    trace_scenarios,
    translate,
    validate_diagrams,
)

CASE = ROOT / "docs/scripts/st/ST-016"
PINS = ("Now", "EmergencyOk", "RxByteValid", "RxByte", "TxBudget")
OUTPUTS = (
    "ControlWord",
    "FreqSetpoint",
    "ActualFreq",
    "MotorTemp",
    "FaultStatus",
    "MotorRunLight",
    "CommOkLight",
    "CrcErrLight",
    "TimeoutLight",
    "TxFrameLen",
    "TxChunkStart",
    "TxChunkLen",
    "TxPending",
    "TxHex",
)

NATIVE_BITS = """\
FUNCTION BIT_AND : WORD
VAR_INPUT Left : WORD; Right : WORD; END_VAR
    BIT_AND := Left AND Right;
END_FUNCTION
FUNCTION BIT_OR : BYTE
VAR_INPUT Left : BYTE; Right : BYTE; END_VAR
    BIT_OR := Left OR Right;
END_FUNCTION
FUNCTION BIT_XOR : WORD
VAR_INPUT Left : WORD; Right : WORD; END_VAR
    BIT_XOR := Left XOR Right;
END_FUNCTION
"""

DRIVER = r"""
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>

extern int64_t Now;
extern uint8_t EmergencyOk, RxByteValid, RxByte;
extern int32_t TxBudget;
extern uint16_t ControlWord, FreqSetpoint, ActualFreq, MotorTemp, FaultStatus;
extern uint8_t MotorRunLight, CommOkLight, CrcErrLight, TimeoutLight;
extern int32_t TxFrameLen, TxChunkStart, TxChunkLen, TxPending;
extern uint8_t TxBuf[16];
extern char OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int main(void) {
    int64_t now_us;
    unsigned emerg, rx_valid, rx_byte;
    int32_t budget;
    int fields;
    while ((fields = scanf("%" SCNd64 " %u %u %u %d",
                           &now_us, &emerg, &rx_valid, &rx_byte, &budget)) == 5) {
        Now = now_us * 1000LL;
        EmergencyOk = emerg != 0;
        RxByteValid = rx_valid != 0;
        RxByte = (uint8_t)rx_byte;
        TxBudget = budget;
        OB_MAIN(OB_MAIN_instance);
        printf("%u,%u,%u,%u,%u,%u,%u,%u,%u,%d,%d,%d,%d,",
               (unsigned)ControlWord, (unsigned)FreqSetpoint, (unsigned)ActualFreq,
               (unsigned)MotorTemp, (unsigned)FaultStatus,
               (unsigned)MotorRunLight, (unsigned)CommOkLight,
               (unsigned)CrcErrLight, (unsigned)TimeoutLight,
               TxFrameLen, TxChunkStart, TxChunkLen, TxPending);
        for (int i = 0; i < TxFrameLen && i < 16; ++i) {
            printf("%02X", (unsigned)TxBuf[i]);
        }
        putchar('\n');
    }
    return fields == EOF ? 0 : 1;
}
"""


def crc16_modbus(data: bytes) -> int:
    crc = 0xFFFF
    for byte in data:
        crc ^= byte
        for _ in range(8):
            if crc & 1:
                crc = (crc >> 1) ^ 0xA001
            else:
                crc >>= 1
    return crc & 0xFFFF


def append_crc(payload: bytes) -> bytes:
    crc = crc16_modbus(payload)
    return payload + bytes((crc & 0xFF, (crc >> 8) & 0xFF))


def decode(text):
    if text in ("TRUE", "FALSE"):
        return text == "TRUE"
    if text in ("", "''"):
        return ""
    if text.startswith("T#"):
        return 0
    text = re.sub(r"^(?:BYTE|WORD|DINT)#", "", text).replace("_", "")
    if "#" in text:
        base, digits = text.split("#", 1)
        return int(digits, int(base))
    return int(text)


def read_inputs_us(row):
    return {
        "Now": int(row["now_us"]),
        "EmergencyOk": row["emergency_ok"] == "1",
        "RxByteValid": row["rx_valid"] == "1",
        "RxByte": int(row["rx_byte"], 16),
        "TxBudget": int(row["tx_budget"]),
    }


def _apply_safety_and_telemetry(state, now_us, emerg_ok):
    if not emerg_ok:
        state["control_word"] = 0
        state["fault_status"] = 1
    elif (
        state.get("control_word", 0) == 1
        and state.get("comm_ever_valid", False)
        and (now_us - state.get("last_valid_us", 0)) >= 5_000_000
    ):
        state["watchdog_fault"] = True
        state["control_word"] = 0
        state["timeout_light"] = True
        state["fault_status"] = 2
    elif state.get("watchdog_fault", False):
        state["control_word"] = 0
        state["fault_status"] = 2
    else:
        state["fault_status"] = 0

    run_light = (
        emerg_ok
        and (not state.get("watchdog_fault", False))
        and (state.get("control_word", 0) == 1)
    )
    actual_freq = state.get("freq_setpoint", 0) if run_light else 0
    motor_temp = 355 + actual_freq // 10
    comm_ok = state.get("comm_ever_valid", False) and (now_us - state.get("last_valid_us", 0)) < 100_000
    state.update(
        {
            "actual_freq": actual_freq,
            "motor_temp": motor_temp,
            "motor_run_light": run_light,
            "comm_ok_light": comm_ok,
        }
    )


def _clear_tx(state):
    state["tx_buf"] = []
    state["tx_frame_len"] = 0
    state["tx_chunk_start"] = 0
    state["tx_chunk_len"] = 0
    state["tx_pending"] = 0
    state["tx_offset"] = 0


def _build_exc(state, func, exc):
    frame = append_crc(bytes((0x01, func | 0x80, exc)))
    state["tx_buf"] = list(frame)
    state["tx_frame_len"] = len(frame)
    state["tx_pending"] = len(frame)
    state["tx_offset"] = 0


def _read_reg(state, addr):
    return (
        state.get("control_word", 0),
        state.get("freq_setpoint", 0),
        state.get("actual_freq", 0),
        state.get("motor_temp", 355),
        state.get("fault_status", 0),
    )[addr] if 0 <= addr <= 4 else 0


def _dispatch_rx(state, frame, overflow, now_us, emerg_ok):
    if overflow or len(frame) < 4 or frame[0] != 0x01:
        _clear_tx(state)
        return

    calc_crc = crc16_modbus(bytes(frame[:-2]))
    recv_crc = (frame[-1] << 8) | frame[-2]
    if calc_crc != recv_crc:
        state["crc_err_light"] = True
        _clear_tx(state)
        return

    state["crc_err_light"] = False
    state["last_valid_us"] = now_us
    state["comm_ever_valid"] = True
    func = frame[1]

    if func == 0x03:
        if len(frame) != 8:
            _build_exc(state, func, 0x03)
            return
        addr = (frame[2] << 8) | frame[3]
        qty = (frame[4] << 8) | frame[5]
        if qty < 1 or qty > 5:
            _build_exc(state, func, 0x03)
            return
        if addr < 0 or addr + qty > 5:
            _build_exc(state, func, 0x02)
            return
        _apply_safety_and_telemetry(state, now_us, emerg_ok)
        payload = bytearray((0x01, 0x03, qty * 2))
        for idx in range(qty):
            val = _read_reg(state, addr + idx)
            payload.append((val >> 8) & 0xFF)
            payload.append(val & 0xFF)
        out = append_crc(bytes(payload))
        state["tx_buf"] = list(out)
        state["tx_frame_len"] = len(out)
        state["tx_pending"] = len(out)
        state["tx_offset"] = 0
        return

    if func == 0x06:
        if len(frame) != 8:
            _build_exc(state, func, 0x03)
            return
        addr = (frame[2] << 8) | frame[3]
        val = (frame[4] << 8) | frame[5]
        if addr < 0 or addr > 4 or addr >= 2:
            _build_exc(state, func, 0x02)
            return
        if addr == 0:
            if val > 2:
                _build_exc(state, func, 0x03)
                return
            if val == 2:
                state["watchdog_fault"] = False
                state["timeout_light"] = False
                state["control_word"] = 0
            elif val == 0:
                state["control_word"] = 0
            elif emerg_ok and (not state.get("watchdog_fault", False)):
                state["control_word"] = 1
        else:
            if val > 500:
                _build_exc(state, func, 0x03)
                return
            state["freq_setpoint"] = val
        state["tx_buf"] = list(frame)
        state["tx_frame_len"] = 8
        state["tx_pending"] = 8
        state["tx_offset"] = 0
        return

    _build_exc(state, func, 0x01)


def vfd_step(pins, memory):
    """Reference VFD Modbus RTU slave scan shared across reference model, FBD, CFC, and GRAFCET."""
    if not memory:
        memory.update(
            {
                "control_word": 0,
                "freq_setpoint": 0,
                "actual_freq": 0,
                "motor_temp": 355,
                "fault_status": 0,
                "motor_run_light": False,
                "comm_ok_light": False,
                "crc_err_light": False,
                "timeout_light": False,
                "tx_buf": [],
                "tx_frame_len": 0,
                "tx_chunk_start": 0,
                "tx_chunk_len": 0,
                "tx_pending": 0,
                "tx_offset": 0,
                "rx_buf": [],
                "rx_overflow": False,
                "last_rx_us": 0,
                "last_valid_us": 0,
                "comm_ever_valid": False,
                "watchdog_fault": False,
            }
        )

    now_us = int(pins["Now"])
    emerg_ok = bool(pins["EmergencyOk"])
    rx_valid = bool(pins["RxByteValid"])
    rx_byte = int(pins["RxByte"])
    budget = int(pins["TxBudget"])

    if memory["tx_pending"] == 0 and memory["tx_frame_len"] > 0:
        _clear_tx(memory)

    _apply_safety_and_telemetry(memory, now_us, emerg_ok)

    if rx_valid:
        if len(memory["rx_buf"]) < 16:
            memory["rx_buf"].append(rx_byte)
        else:
            memory["rx_overflow"] = True
        memory["last_rx_us"] = now_us
    elif memory["rx_buf"] and (now_us - memory["last_rx_us"]) >= 10_000:
        frame = list(memory["rx_buf"])
        overflow = memory["rx_overflow"]
        memory["rx_buf"] = []
        memory["rx_overflow"] = False
        _dispatch_rx(memory, frame, overflow, now_us, emerg_ok)
        _apply_safety_and_telemetry(memory, now_us, emerg_ok)

    if memory["tx_pending"] > 0 and budget > 0:
        chunk = min(budget, memory["tx_pending"])
        memory["tx_chunk_start"] = memory["tx_offset"]
        memory["tx_chunk_len"] = chunk
        memory["tx_offset"] += chunk
        memory["tx_pending"] -= chunk
    else:
        memory["tx_chunk_start"] = 0
        memory["tx_chunk_len"] = 0

    tx_hex = "".join(f"{b:02X}" for b in memory["tx_buf"][: memory["tx_frame_len"]])
    return {
        "ControlWord": memory["control_word"],
        "FreqSetpoint": memory["freq_setpoint"],
        "ActualFreq": memory["actual_freq"],
        "MotorTemp": memory["motor_temp"],
        "FaultStatus": memory["fault_status"],
        "MotorRunLight": memory["motor_run_light"],
        "CommOkLight": memory["comm_ok_light"],
        "CrcErrLight": memory["crc_err_light"],
        "TimeoutLight": memory["timeout_light"],
        "TxFrameLen": memory["tx_frame_len"],
        "TxChunkStart": memory["tx_chunk_start"],
        "TxChunkLen": memory["tx_chunk_len"],
        "TxPending": memory["tx_pending"],
        "TxHex": tx_hex,
    }


def expected(row):
    return (
        int(row["control_word"]),
        int(row["freq_setpoint"]),
        int(row["actual_freq"]),
        int(row["motor_temp"]),
        int(row["fault_status"]),
        int(row["motor_run_light"]),
        int(row["comm_ok_light"]),
        int(row["crc_err_light"]),
        int(row["timeout_light"]),
        int(row["tx_frame_len"]),
        int(row["tx_chunk_start"]),
        int(row["tx_chunk_len"]),
        int(row["tx_pending"]),
        row["tx_hex"],
    )


def expect(label, row, values):
    (
        cw,
        sp,
        af,
        temp,
        fault,
        run_l,
        comm_l,
        crc_l,
        to_l,
        flen,
        cstart,
        clen,
        pend,
        tx_hex,
    ) = values
    got = (
        int(cw),
        int(sp),
        int(af),
        int(temp),
        int(fault),
        int(bool(run_l)),
        int(bool(comm_l)),
        int(bool(crc_l)),
        int(bool(to_l)),
        int(flen),
        int(cstart),
        int(clen),
        int(pend),
        str(tx_hex),
    )
    want = expected(row)
    if got != want:
        raise ValueError(f"{label}: {row['scenario']}/{row['now_us']}: {got} != {want}")
    if got[5] and got[4] != 0:
        raise ValueError(f"{label}: motor running while FaultStatus={got[4]}")


def check_model(scenarios):
    for _, rows in scenarios:
        memory = {}
        for row in rows:
            out = vfd_step(read_inputs_us(row), memory)
            expect("Reference model", row, tuple(out[name] for name in OUTPUTS))


def check_native(args, source, scenarios, directory):
    includes, lib = stdlib_flags(args)
    native = directory / "native_vfd.st"
    native.write_text(NATIVE_BITS + "\n" + source.read_text(encoding="utf-8"), encoding="utf-8")
    exe = compile_native(args.plc, args.cc, [native], DRIVER, directory, "vfd_modbus", includes, lib / "libiec61131std.a")
    for _, rows in scenarios:
        samples = "\n".join(
            f"{r['now_us']} {r['emergency_ok']} {r['rx_valid']} {int(r['rx_byte'], 16)} {r['tx_budget']}"
            for r in rows
        ) + "\n"
        lines = run([exe], samples).splitlines()
        if len(lines) != len(rows):
            raise ValueError(f"RuSTy scan count mismatch: {len(lines)} != {len(rows)}")
        for row, line in zip(rows, lines, strict=True):
            parts = line.split(",")
            got = (*parts[:-1], parts[-1])
            expect("ST/RuSTy", row, tuple(int(x) for x in got[:-1]) + (got[-1],))


def build_diagrams(fbd_path, cfc_path, grafcet_path):
    """Build editable FBD (PLCopen TC6), CFC, and GRAFCET diagrams for ST-016."""
    fbd = FbdBuilder("OB_MAIN", "ST-016 VFD Modbus RTU Slave")
    fbd.variable("Now", "TIME", "T#0ms")
    fbd.variable("EmergencyOk", "BOOL", "TRUE")
    fbd.variable("RxByteValid", "BOOL", "FALSE")
    fbd.variable("RxByte", "BYTE", "0")
    fbd.variable("TxBudget", "DINT", "16")
    for name, typ, init in (
        ("ControlWord", "WORD", "0"),
        ("FreqSetpoint", "WORD", "0"),
        ("ActualFreq", "WORD", "0"),
        ("MotorTemp", "WORD", "355"),
        ("FaultStatus", "WORD", "0"),
        ("MotorRunLight", "BOOL", "FALSE"),
        ("CommOkLight", "BOOL", "FALSE"),
        ("CrcErrLight", "BOOL", "FALSE"),
        ("TimeoutLight", "BOOL", "FALSE"),
        ("TxFrameLen", "DINT", "0"),
        ("TxChunkStart", "DINT", "0"),
        ("TxChunkLen", "DINT", "0"),
        ("TxPending", "DINT", "0"),
        ("TxHex", "string", ""),
    ):
        fbd.variable(name, typ, init)
    sources = {pin: fbd.source(pin) for pin in PINS}
    blk = fbd.block("VfdModbusRtu", sources, outputs=OUTPUTS, instance="VfdSlaveInst")
    for name in OUTPUTS:
        fbd.sink(name, blk, port=name)
    fbd.write(fbd_path)

    cfc = DrawioBuilder("ST-016 CFC", "st-016-cfc")
    cfc_sources = {pin: cfc.source(pin, "0") for pin in PINS}
    cfc_blk = cfc.block("VfdModbusRtu", instance="VfdSlaveInst", outputs=OUTPUTS)
    for pin, src_id in cfc_sources.items():
        cfc.wire(src_id, cfc_blk, port=pin)
    for name in OUTPUTS:
        sink_id = cfc.sink(name)
        cfc.wire(cfc_blk, sink_id, out_port=name)
    cfc.write(cfc_path)

    graf = DrawioBuilder("ST-016 GRAFCET", "st-016-grafcet")
    s_standby = graf.step("Standby", initial=True, on_scan="Tick()")
    s_run = graf.step("Running", on_scan="Tick()")
    s_fault = graf.step("Faulted", on_scan="Tick()")
    graf.transition("MotorRunLight", (s_standby,), (s_run,))
    graf.transition("(NOT MotorRunLight) AND (FaultStatus = 0)", (s_run,), (s_standby,))
    graf.transition("(NOT EmergencyOk) OR TimeoutLight", (s_standby,), (s_fault,))
    graf.transition("(NOT EmergencyOk) OR TimeoutLight", (s_run,), (s_fault,))
    graf.transition("EmergencyOk AND (NOT TimeoutLight)", (s_fault,), (s_standby,))
    graf.write(grafcet_path)


def main():
    parser = add_common_args(argparse.ArgumentParser(description=__doc__))
    parser.add_argument("--write-diagrams", action="store_true")
    args = parser.parse_args()

    fbd = CASE / "fbd/vfd-modbus.xml"
    cfc = CASE / "cfc/vfd-modbus.drawio"
    graf = CASE / "grafcet/vfd-modbus.drawio"
    if args.write_diagrams:
        fbd.parent.mkdir(parents=True, exist_ok=True)
        cfc.parent.mkdir(parents=True, exist_ok=True)
        graf.parent.mkdir(parents=True, exist_ok=True)
        build_diagrams(fbd, cfc, graf)
        return

    source = compose_or_verify(CASE, ("vfd-modbus",), CASE / "st/vfd-modbus.st", args.compose)
    if args.compose:
        return

    scenarios = trace_scenarios(CASE / "trace.csv")
    count = sum(len(rows) for _, rows in scenarios)
    check_model(scenarios)
    validate_diagrams(args, fbd, cfc, graf)

    for lang, path in (
        ("st", source),
        ("ladder", CASE / "ld/vfd-modbus.ladder"),
        ("sfc", CASE / "sfc/vfd-modbus.sfc"),
    ):
        print(roundtrip(args.dendri.resolve(), lang, path), flush=True)

    ld_st_text = translate(args.dendri.resolve(), "ladder", "st", CASE / "ld/vfd-modbus.ladder")
    with TemporaryDirectory(prefix="st-016-") as name:
        directory = Path(name)
        ld_st = directory / "ld_as_st.st"
        ld_st.write_text(ld_st_text, encoding="utf-8")
        print(roundtrip(args.dendri.resolve(), "st", ld_st), flush=True)
        check_native(args, source, scenarios, directory)
        print(f"ST/RuSTy: RTU frames, CRC-16, exceptions, and watchdog match {count} scans")

    callback = lambda kind, pins, memory: vfd_step(pins, memory)
    execute_network("FBD", read_fbd(fbd, decode), scenarios, read_inputs_us, expect, OUTPUTS, decode,
                    function_blocks={"VfdModbusRtu": callback})
    print(f"FBD: PLCopen TC6 RTU network matches {count} scans")

    execute_network("CFC", read_cfc(cfc, decode), scenarios, read_inputs_us, expect, OUTPUTS, decode,
                    function_blocks={"VfdModbusRtu": callback})
    print(f"CFC: editable network matches {count} scans")

    def make_helpers(state, inputs):
        def step():
            outputs = vfd_step(inputs, state.setdefault("_mem", {}))
            state.update(outputs)
            return 0
        return {"Tick": step}

    initial = {
        "ControlWord": 0,
        "FreqSetpoint": 0,
        "ActualFreq": 0,
        "MotorTemp": 355,
        "FaultStatus": 0,
        "MotorRunLight": False,
        "CommOkLight": False,
        "CrcErrLight": False,
        "TimeoutLight": False,
        "TxFrameLen": 0,
        "TxChunkStart": 0,
        "TxChunkLen": 0,
        "TxPending": 0,
        "TxHex": "",
    }
    execute_grafcet(read_grafcet(graf), scenarios, read_inputs_us, expect, OUTPUTS,
                    initial_state=initial, helpers_factory=make_helpers)
    print(f"GRAFCET: stable situations match {count} scans")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or error.stdout) from error
