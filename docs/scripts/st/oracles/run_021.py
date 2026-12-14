#!/usr/bin/env python3
"""Verify ST-021 embedded HTTP/1.1 telemetry server across six views."""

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

CASE = ROOT / "docs/scripts/st/ST-021"
PINS = ("NowMs", "TempTenths", "PressTenths", "ExtFault", "RxChunkValid", "RxChunk")
OUTPUTS = (
    "PumpEnabled",
    "PumpOutput",
    "SetpointTenths",
    "SafetyLockout",
    "RequestCount",
    "ResponseReady",
    "HttpStatus",
    "BodyLen",
    "HttpErrorLight",
    "ResponseHead",
    "ResponseBody",
)

NATIVE_STRINGS = """\
FUNCTION STR_LEN : DINT
VAR_INPUT S : STRING[255]; END_VAR
    STR_LEN := LEN(S);
END_FUNCTION
FUNCTION STR_CHAR_AT : STRING[255]
VAR_INPUT S : STRING[255]; IDX : DINT; END_VAR
    STR_CHAR_AT := '';
    IF (IDX >= 0) AND (IDX < LEN(S)) THEN STR_CHAR_AT := MID(S, 1, IDX + 1); END_IF;
END_FUNCTION
{external}
FUNCTION UTF8_ORD : DINT
VAR_INPUT {ref} S : STRING[255]; END_VAR
END_FUNCTION
FUNCTION STR_ORD : DINT
VAR_INPUT S : STRING[255]; END_VAR
    STR_ORD := UTF8_ORD(S);
END_FUNCTION
FUNCTION Utf8WidthNative : DINT
VAR_INPUT S : STRING[255]; END_VAR
VAR_TEMP C : DINT; END_VAR
    C := STR_ORD(S);
    Utf8WidthNative := 1;
    IF C >= 65536 THEN Utf8WidthNative := 4;
    ELSIF C >= 2048 THEN Utf8WidthNative := 3;
    ELSIF C >= 128 THEN Utf8WidthNative := 2;
    END_IF;
END_FUNCTION
FUNCTION STR_CONCAT : STRING[255]
VAR_INPUT A : STRING[255]; B : STRING[255]; END_VAR
VAR_TEMP I : DINT; Used : DINT; Ch : STRING[4]; Result : STRING[255]; Full : BOOL; END_VAR
    Used := 0; Result := ''; Full := FALSE;
    FOR I := 0 TO LEN(A)-1 DO
        Ch := MID(A, 1, I+1);
        IF Used + Utf8WidthNative(Ch) > 255 THEN Full := TRUE; EXIT; END_IF;
        Result := CONCAT(Result, Ch);
        Used := Used + Utf8WidthNative(Ch);
    END_FOR;
    IF NOT Full THEN
    FOR I := 0 TO LEN(B)-1 DO
        Ch := MID(B, 1, I+1);
        IF Used + Utf8WidthNative(Ch) > 255 THEN EXIT; END_IF;
        Result := CONCAT(Result, Ch);
        Used := Used + Utf8WidthNative(Ch);
    END_FOR;
    END_IF;
    STR_CONCAT := Result;
END_FUNCTION
"""

DRIVER = r"""
#include <stdint.h>
#include <stdio.h>
#include <string.h>

extern int32_t NowMs, TempTenths, PressTenths;
extern uint8_t ExtFault, RxChunkValid;
extern char RxChunk[];
extern uint8_t PumpEnabled, PumpOutput, SafetyLockout, ResponseReady, HttpErrorLight;
extern int32_t SetpointTenths, RequestCount, HttpStatus, BodyLen;
extern char ResponseHead[], ResponseBody[], OB_MAIN_instance[];
extern void OB_MAIN(void *instance);

int32_t UTF8_ORD(const char *s) {
    const unsigned char *p = (const unsigned char *)s;
    if (!p[0]) return 0;
    if (p[0] < 0x80) return p[0];
    if (p[0] < 0xE0) return ((p[0] & 31) << 6) | (p[1] & 63);
    if (p[0] < 0xF0) return ((p[0] & 15) << 12) | ((p[1] & 63) << 6) | (p[2] & 63);
    return ((p[0] & 7) << 18) | ((p[1] & 63) << 12) | ((p[2] & 63) << 6) | (p[3] & 63);
}

static int nibble(char c) {
    return c <= '9' ? c - '0' : c <= 'F' ? c - 'A' + 10 : c - 'a' + 10;
}

static void print_hex_or_dash(const char *s) {
    size_t n = strlen(s);
    if (n == 0) {
        putchar('-');
        return;
    }
    for (size_t i = 0; i < n; i++) {
        printf("%02X", (unsigned char)s[i]);
    }
}

int main(void) {
    int32_t now_ms, temp_t, press_t;
    unsigned ext_f, rx_v;
    char hex[260];
    int fields;
    while ((fields = scanf("%d %d %d %u %u %259s",
                           &now_ms, &temp_t, &press_t, &ext_f, &rx_v, hex)) == 6) {
        NowMs = now_ms;
        TempTenths = temp_t;
        PressTenths = press_t;
        ExtFault = ext_f != 0;
        RxChunkValid = rx_v != 0;
        memset(RxChunk, 0, 129);
        if (strcmp(hex, "-") != 0) {
            size_t n = strlen(hex) / 2;
            if (n > 128) return 2;
            for (size_t i = 0; i < n; i++) {
                RxChunk[i] = (char)(nibble(hex[2 * i]) * 16 + nibble(hex[2 * i + 1]));
            }
        }
        OB_MAIN(OB_MAIN_instance);
        printf("%u,%u,%d,%u,%d,%u,%d,%d,%u,",
               (unsigned)PumpEnabled,
               (unsigned)PumpOutput,
               SetpointTenths,
               (unsigned)SafetyLockout,
               RequestCount,
               (unsigned)ResponseReady,
               HttpStatus,
               BodyLen,
               (unsigned)HttpErrorLight);
        print_hex_or_dash(ResponseHead);
        putchar(',');
        print_hex_or_dash(ResponseBody);
        putchar('\n');
    }
    return fields == EOF ? 0 : 1;
}
"""

REASONS = {
    200: "200 OK",
    400: "400 Bad Request",
    404: "404 Not Found",
    405: "405 Method Not Allowed",
    409: "409 Conflict",
}


def decode(value):
    up = value.upper()
    if up in ("TRUE", "FALSE"):
        return up == "TRUE"
    if value in ("", "''", '""'):
        return ""
    if value.startswith("DINT#"):
        return int(value.split("#", 1)[1])
    return int(value)


def read_inputs(row):
    rx_hex = row["rx_chunk_hex"]
    chunk = "" if rx_hex == "-" else bytes.fromhex(rx_hex).decode("utf-8")
    return {
        "NowMs": int(row["now_ms"]),
        "TempTenths": int(row["temp_tenths"]),
        "PressTenths": int(row["press_tenths"]),
        "ExtFault": row["ext_fault"] == "1",
        "RxChunkValid": row["rx_chunk_valid"] == "1",
        "RxChunk": chunk,
    }


def _format_tenths(val):
    sign = "-" if val < 0 else ""
    work = abs(val)
    return f"{sign}{work // 10}.{work % 10}"


def _parse_tenths(text):
    s = text.strip(" \t\r\n")
    if not s or len(s) > 8:
        return -1
    if "." in s:
        parts = s.split(".")
        if len(parts) != 2 or not parts[0].isdigit() or len(parts[1]) != 1 or not parts[1].isdigit():
            return -1
        return int(parts[0]) * 10 + int(parts[1])
    if not s.isdigit():
        return -1
    return int(s) * 10


def _emit_http(code, body, allow=""):
    body_bytes = len(body.encode("utf-8"))
    head = (
        f"HTTP/1.1 {REASONS[code]}\r\n"
        f"Content-Type: application/json\r\n"
        f"Content-Length: {body_bytes}\r\n"
        f"Cache-Control: no-store\r\n"
    )
    if allow:
        head += f"Allow: {allow}\r\n"
    head += "\r\n"
    return True, code, body_bytes, head, body


def http_step(pins, memory):
    if "tcp_buf" not in memory:
        memory.update(
            {
                "tcp_buf": "",
                "overflow": False,
                "pump_enabled": False,
                "setpoint_tenths": 250,
                "safety_lockout": False,
                "request_count": 0,
            }
        )
    cur_ms = int(pins["NowMs"])
    temp_t = int(pins["TempTenths"])
    press_t = int(pins["PressTenths"])
    ext_fault = bool(pins["ExtFault"])
    rx_valid = bool(pins["RxChunkValid"])
    rx_chunk = str(pins["RxChunk"])

    if temp_t >= 850 or ext_fault:
        memory["safety_lockout"] = True
    if memory["safety_lockout"]:
        memory["pump_enabled"] = False

    if rx_valid:
        if len(memory["tcp_buf"]) + len(rx_chunk) > 255:
            memory["overflow"] = True
        else:
            memory["tcp_buf"] += rx_chunk

    resp_ready, status, body_len, head, body = False, 0, 0, "", ""
    if memory["overflow"]:
        memory["tcp_buf"] = ""
        memory["overflow"] = False
        memory["request_count"] += 1
        resp_ready, status, body_len, head, body = _emit_http(400, '{"error":"bad_request"}')
    elif memory["tcp_buf"]:
        buf = memory["tcp_buf"]
        hdr_end = buf.find("\r\n\r\n")
        if hdr_end >= 0:
            hdr_block = buf[:hdr_end]
            first_end = hdr_block.find("\r\n")
            if first_end < 0:
                first_end = hdr_end
            req_line = hdr_block[:first_end]
            parts = req_line.split(" ")
            if len(parts) != 3 or not parts[0] or not parts[1] or parts[2] not in ("HTTP/1.1", "HTTP/1.0"):
                memory["tcp_buf"] = ""
                memory["request_count"] += 1
                resp_ready, status, body_len, head, body = _emit_http(400, '{"error":"bad_request"}')
            else:
                method, path, _ = parts
                content_len = 0
                bad_hdr = False
                for line in hdr_block[first_end + 2 :].split("\r\n"):
                    if line.lower().startswith("content-length:"):
                        raw_len = line[15:].strip(" \t\r\n")
                        if not raw_len.isdigit() or len(raw_len) > 6:
                            bad_hdr = True
                            break
                        content_len = int(raw_len)
                        break
                if bad_hdr:
                    memory["tcp_buf"] = ""
                    memory["request_count"] += 1
                    resp_ready, status, body_len, head, body = _emit_http(400, '{"error":"bad_request"}')
                else:
                    body_start = hdr_end + 4
                    avail = len(buf) - body_start
                    if avail >= content_len:
                        req_body = buf[body_start : body_start + content_len].strip(" \t\r\n")
                        memory["tcp_buf"] = buf[body_start + content_len :]
                        memory["request_count"] += 1
                        if path == "/api/telemetry":
                            if method != "GET":
                                resp_ready, status, body_len, head, body = _emit_http(
                                    405, '{"error":"method_not_allowed"}', "GET"
                                )
                            else:
                                json_body = (
                                    f'{{"temperature_c":{_format_tenths(temp_t)},'
                                    f'"pressure_bar":{_format_tenths(press_t)},'
                                    f'"setpoint_c":{_format_tenths(memory["setpoint_tenths"])},'
                                    f'"pump_enabled":{"true" if memory["pump_enabled"] else "false"},'
                                    f'"safety_lockout":{"true" if memory["safety_lockout"] else "false"},'
                                    f'"uptime_ms":{cur_ms},'
                                    f'"request_count":{memory["request_count"]}}}'
                                )
                                resp_ready, status, body_len, head, body = _emit_http(200, json_body)
                        elif path == "/api/pump":
                            if method != "POST":
                                resp_ready, status, body_len, head, body = _emit_http(
                                    405, '{"error":"method_not_allowed"}', "POST"
                                )
                            elif req_body in ("on", "state=on"):
                                if memory["safety_lockout"]:
                                    memory["pump_enabled"] = False
                                    resp_ready, status, body_len, head, body = _emit_http(
                                        409, '{"error":"safety_lockout"}'
                                    )
                                else:
                                    memory["pump_enabled"] = True
                                    resp_ready, status, body_len, head, body = _emit_http(
                                        200, '{"pump_enabled":true}'
                                    )
                            elif req_body in ("off", "state=off"):
                                memory["pump_enabled"] = False
                                resp_ready, status, body_len, head, body = _emit_http(
                                    200, '{"pump_enabled":false}'
                                )
                            else:
                                resp_ready, status, body_len, head, body = _emit_http(
                                    400, '{"error":"invalid_pump_cmd"}'
                                )
                        elif path == "/api/setpoint":
                            if method != "POST":
                                resp_ready, status, body_len, head, body = _emit_http(
                                    405, '{"error":"method_not_allowed"}', "POST"
                                )
                            else:
                                sp = _parse_tenths(req_body)
                                if sp < 150 or sp > 600:
                                    resp_ready, status, body_len, head, body = _emit_http(
                                        400, '{"error":"invalid_setpoint"}'
                                    )
                                else:
                                    memory["setpoint_tenths"] = sp
                                    resp_ready, status, body_len, head, body = _emit_http(
                                        200, f'{{"setpoint_c":{_format_tenths(sp)}}}'
                                    )
                        elif path == "/api/reset":
                            if method != "POST":
                                resp_ready, status, body_len, head, body = _emit_http(
                                    405, '{"error":"method_not_allowed"}', "POST"
                                )
                            elif req_body:
                                resp_ready, status, body_len, head, body = _emit_http(
                                    400, '{"error":"bad_request"}'
                                )
                            elif temp_t >= 850 or ext_fault:
                                memory["pump_enabled"] = False
                                resp_ready, status, body_len, head, body = _emit_http(
                                    409, '{"error":"fault_active"}'
                                )
                            else:
                                memory["safety_lockout"] = False
                                memory["pump_enabled"] = False
                                resp_ready, status, body_len, head, body = _emit_http(
                                    200, '{"safety_lockout":false,"pump_enabled":false}'
                                )
                        else:
                            resp_ready, status, body_len, head, body = _emit_http(404, '{"error":"not_found"}')

    pump_out = memory["pump_enabled"] and (not memory["safety_lockout"])
    err_light = resp_ready and status >= 400
    return {
        "PumpEnabled": memory["pump_enabled"],
        "PumpOutput": pump_out,
        "SetpointTenths": memory["setpoint_tenths"],
        "SafetyLockout": memory["safety_lockout"],
        "RequestCount": memory["request_count"],
        "ResponseReady": resp_ready,
        "HttpStatus": status,
        "BodyLen": body_len,
        "HttpErrorLight": err_light,
        "ResponseHead": head,
        "ResponseBody": body,
    }


def _hex_or_dash(text):
    return text.encode("utf-8").hex().upper() if text else "-"


def expect(label, row, values):
    (
        pump_en,
        pump_out,
        sp,
        lockout,
        req_cnt,
        ready,
        status,
        blen,
        err_light,
        head,
        body,
    ) = values
    got = (
        int(bool(pump_en)),
        int(bool(pump_out)),
        int(sp),
        int(bool(lockout)),
        int(req_cnt),
        int(bool(ready)),
        int(status),
        int(blen),
        int(bool(err_light)),
        _hex_or_dash(str(head)),
        _hex_or_dash(str(body)),
    )
    want = (
        int(row["pump_enabled"]),
        int(row["pump_output"]),
        int(row["setpoint_tenths"]),
        int(row["safety_lockout"]),
        int(row["request_count"]),
        int(row["response_ready"]),
        int(row["http_status"]),
        int(row["body_len"]),
        int(row["http_error_light"]),
        row["head_hex"],
        row["body_hex"],
    )
    if got != want:
        raise ValueError(f"{label}: {row['scenario']}/{row['scan']}: {got} != {want}")
    if got[5]:
        body_raw = bytes.fromhex(got[10]) if got[10] != "-" else b""
        if len(body_raw) != got[7]:
            raise ValueError(f"{label}: Content-Length mismatch {len(body_raw)} != {got[7]}")


def _write_trace():
    raw_scenarios = [
        (
            "nominal_telemetry_and_pump",
            [
                (100, 245, 32, 0, 1, "GET /api/telemetry HTTP/1.1\r\nHost: plc\r\n\r\n"),
                (200, 245, 32, 0, 1, "POST /api/pump HTTP/1.1\r\nContent-Length: 2\r\n\r\non"),
                (300, 245, 32, 0, 1, "POST /api/setpoint HTTP/1.1\r\nContent-Length: 4\r\n\r\n32.5"),
                (400, 245, 32, 0, 1, "GET /api/telemetry HTTP/1.1\r\n\r\n"),
                (500, 245, 32, 0, 1, "POST /api/pump HTTP/1.1\r\nContent-Length: 9\r\n\r\nstate=off"),
            ],
        ),
        (
            "fragmented_tcp_chunks",
            [
                (100, 300, 35, 0, 1, "POST /api/setpoint HTTP/1.1\r\n"),
                (120, 300, 35, 0, 1, "Content-Length: 4\r\n\r\n38"),
                (140, 300, 35, 0, 0, ""),
                (160, 300, 35, 0, 1, ".5"),
                (200, 300, 35, 0, 1, "POST /api/pump HTTP/1.1\r\nContent-Length: 8\r\n\r\nstate=on"),
            ],
        ),
        (
            "validation_and_error_invariants",
            [
                (100, 245, 32, 0, 1, "POST /api/setpoint HTTP/1.1\r\nContent-Length: 4\r\n\r\n99.0"),
                (200, 245, 32, 0, 1, "POST /api/setpoint HTTP/1.1\r\nContent-Length: 3\r\n\r\nabc"),
                (300, 245, 32, 0, 1, "POST /api/setpoint HTTP/1.1\r\nContent-Length: 4\r\n\r\n14.9"),
                (310, 245, 32, 0, 1, "POST /api/pump HTTP/1.1\r\nContent-Length: 5\r\n\r\nboost"),
                (400, 245, 32, 0, 1, "GET /api/pump HTTP/1.1\r\n\r\n"),
                (500, 245, 32, 0, 1, "GET /api/unknown HTTP/1.1\r\n\r\n"),
                (600, 245, 32, 0, 1, "BADREQUEST\r\n\r\n"),
                (700, 245, 32, 0, 1, "GET /api/telemetry HTTP/1.1\r\n\r\n"),
            ],
        ),
        (
            "safety_lockout_conflict_and_reset",
            [
                (100, 245, 32, 0, 1, "POST /api/pump HTTP/1.1\r\nContent-Length: 2\r\n\r\non"),
                (200, 860, 40, 0, 0, ""),
                (300, 860, 40, 0, 1, "POST /api/pump HTTP/1.1\r\nContent-Length: 2\r\n\r\non"),
                (400, 860, 40, 0, 1, "POST /api/reset HTTP/1.1\r\n\r\n"),
                (500, 450, 31, 0, 1, "POST /api/reset HTTP/1.1\r\n\r\n"),
                (600, 450, 31, 0, 1, "POST /api/pump HTTP/1.1\r\nContent-Length: 2\r\n\r\non"),
            ],
        ),
    ]
    lines = [
        "scenario,scan,now_ms,temp_tenths,press_tenths,ext_fault,rx_chunk_valid,rx_chunk_hex,"
        "pump_enabled,pump_output,setpoint_tenths,safety_lockout,request_count,response_ready,"
        "http_status,body_len,http_error_light,head_hex,body_hex"
    ]
    # All 4 scenarios are defined cleanly above.
    for scen, steps in raw_scenarios:
        mem = {}
        for scan_idx, (now_ms, temp_t, press_t, ext_f, rx_v, chunk) in enumerate(steps, 1):
            out = http_step(
                {
                    "NowMs": now_ms,
                    "TempTenths": temp_t,
                    "PressTenths": press_t,
                    "ExtFault": bool(ext_f),
                    "RxChunkValid": bool(rx_v),
                    "RxChunk": chunk,
                },
                mem,
            )
            lines.append(
                ",".join(
                    [
                        scen,
                        str(scan_idx),
                        str(now_ms),
                        str(temp_t),
                        str(press_t),
                        str(ext_f),
                        str(rx_v),
                        _hex_or_dash(chunk),
                        str(int(out["PumpEnabled"])),
                        str(int(out["PumpOutput"])),
                        str(out["SetpointTenths"]),
                        str(int(out["SafetyLockout"])),
                        str(out["RequestCount"]),
                        str(int(out["ResponseReady"])),
                        str(out["HttpStatus"]),
                        str(out["BodyLen"]),
                        str(int(out["HttpErrorLight"])),
                        _hex_or_dash(out["ResponseHead"]),
                        _hex_or_dash(out["ResponseBody"]),
                    ]
                )
            )
    (CASE / "trace.csv").write_text("\n".join(lines) + "\n", encoding="utf-8")


def check_model(scenarios):
    for _, rows in scenarios:
        memory = {}
        for row in rows:
            out = http_step(read_inputs(row), memory)
            expect("Reference model", row, tuple(out[name] for name in OUTPUTS))


def check_native(args, source, scenarios, directory, includes, lib):
    text = source.read_text(encoding="utf-8").replace("USING std.iec.string;", "")
    native = directory / "native.st"
    native.write_text(text, encoding="utf-8")
    helpers = directory / "string_helpers.st"
    helpers.write_text(NATIVE_STRINGS, encoding="utf-8")
    extra = [
        part
        for name in ("string_functions", "string_conversion", "to_string_conversions")
        for part in ("-i", args.stdlib.resolve() / f"include/{name}.st")
    ]
    exe = compile_native(
        args.plc,
        args.cc,
        [native, helpers],
        DRIVER,
        directory,
        "http_telemetry",
        [*includes, *extra],
        lib / "libiec61131std.a",
    )
    for _, rows in scenarios:
        samples = "\n".join(
            f"{r['now_ms']} {r['temp_tenths']} {r['press_tenths']} {r['ext_fault']} {r['rx_chunk_valid']} {r['rx_chunk_hex']}"
            for r in rows
        ) + "\n"
        lines = run([exe], samples).splitlines()
        if len(lines) != len(rows):
            raise ValueError("Native scan count mismatch")
        for row, line in zip(rows, lines, strict=True):
            parts = line.split(",")
            head_txt = "" if parts[9] == "-" else bytes.fromhex(parts[9]).decode("latin1")
            body_txt = "" if parts[10] == "-" else bytes.fromhex(parts[10]).decode("latin1")
            values = [int(p) for p in parts[:9]] + [head_txt, body_txt]
            expect("ST/RuSTy", row, values)


def build_diagrams(fbd_path, cfc_path, grafcet_path):
    """Build editable FBD (PLCopen TC6), CFC, and GRAFCET diagrams for ST-021."""
    fbd = FbdBuilder("OB_MAIN", "ST-021 HTTP/1.1 Telemetry Server")
    for name, typ, init in (
        ("NowMs", "DINT", "0"),
        ("TempTenths", "DINT", "245"),
        ("PressTenths", "DINT", "32"),
        ("ExtFault", "BOOL", "FALSE"),
        ("RxChunkValid", "BOOL", "FALSE"),
        ("RxChunk", "string", ""),
        ("PumpEnabled", "BOOL", "FALSE"),
        ("PumpOutput", "BOOL", "FALSE"),
        ("SetpointTenths", "DINT", "250"),
        ("SafetyLockout", "BOOL", "FALSE"),
        ("RequestCount", "DINT", "0"),
        ("ResponseReady", "BOOL", "FALSE"),
        ("HttpStatus", "DINT", "0"),
        ("BodyLen", "DINT", "0"),
        ("HttpErrorLight", "BOOL", "FALSE"),
        ("ResponseHead", "string", ""),
        ("ResponseBody", "string", ""),
    ):
        fbd.variable(name, typ, init)
    sources = {pin: fbd.source(pin) for pin in PINS}
    blk = fbd.block("HttpTelemetryCtrl", sources, outputs=OUTPUTS, instance="HttpCtrlInst")
    for name in OUTPUTS:
        fbd.sink(name, blk, port=name)
    fbd.write(fbd_path)

    cfc = DrawioBuilder("ST-021 CFC", "st-021-cfc")
    cfc_sources = {
        pin: cfc.source(pin, "" if pin == "RxChunk" else ("FALSE" if pin in ("ExtFault", "RxChunkValid") else "0"))
        for pin in PINS
    }
    cfc_blk = cfc.block("HttpTelemetryCtrl", instance="HttpCtrlInst", outputs=OUTPUTS)
    for pin, src_id in cfc_sources.items():
        cfc.wire(src_id, cfc_blk, port=pin)
    for name in OUTPUTS:
        sink_id = cfc.sink(name)
        cfc.wire(cfc_blk, sink_id, out_port=name)
    cfc.write(cfc_path)

    graf = DrawioBuilder("ST-021 GRAFCET", "st-021-grafcet")
    s_ready = graf.step("Ready", initial=True, on_scan="Tick()")
    s_buf = graf.step("Buffering", on_scan="Tick()")
    s_err = graf.step("ErrorResponse", on_scan="Tick()")
    s_lock = graf.step("SafetyLocked", on_scan="Tick()")
    transitions = [
        (s_ready, s_lock, "SafetyLockout"),
        (s_ready, s_buf, "(NOT SafetyLockout) AND (NOT ResponseReady) AND (STR_LEN(TcpRxBuf) > 0)"),
        (s_ready, s_err, "(NOT SafetyLockout) AND HttpErrorLight"),
        (s_buf, s_lock, "SafetyLockout"),
        (s_buf, s_err, "(NOT SafetyLockout) AND HttpErrorLight"),
        (s_buf, s_ready, "(NOT SafetyLockout) AND ResponseReady AND (NOT HttpErrorLight)"),
        (s_err, s_lock, "SafetyLockout"),
        (s_err, s_buf, "(NOT SafetyLockout) AND (NOT ResponseReady) AND (STR_LEN(TcpRxBuf) > 0)"),
        (s_err, s_ready, "(NOT SafetyLockout) AND (NOT HttpErrorLight) AND (STR_LEN(TcpRxBuf) = 0)"),
        (s_lock, s_ready, "NOT SafetyLockout"),
    ]
    for src, dst, cond in transitions:
        graf.transition(cond, (src,), (dst,))
    graf.write(grafcet_path)


def main():
    parser = add_common_args(argparse.ArgumentParser(description=__doc__))
    parser.add_argument("--write-diagrams", action="store_true")
    parser.add_argument("--write-trace", action="store_true")
    args = parser.parse_args()

    fbd = CASE / "fbd/http-telemetry.xml"
    cfc = CASE / "cfc/http-telemetry.drawio"
    grafcet = CASE / "grafcet/http-telemetry.drawio"
    if args.write_diagrams:
        fbd.parent.mkdir(parents=True, exist_ok=True)
        cfc.parent.mkdir(parents=True, exist_ok=True)
        grafcet.parent.mkdir(parents=True, exist_ok=True)
        build_diagrams(fbd, cfc, grafcet)
    if args.write_trace:
        _write_trace()
    if args.write_diagrams or args.write_trace:
        return

    source = compose_or_verify(CASE, ("http-telemetry",), CASE / "st/http-telemetry.st", args.compose)
    tc6_schema = Path(args.tc6_schema) if args.tc6_schema else None
    verify_ld_xml(
        CASE / "ld/http-telemetry.ladder",
        CASE / "ld/http-telemetry.xml",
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
        ("ladder", CASE / "ld/http-telemetry.ladder"),
        ("sfc", CASE / "sfc/http-telemetry.sfc"),
        ("st", CASE / "st/probe_visibility_methods.st"),
    ):
        print(roundtrip(args.dendri.resolve(), lang, path), flush=True)

    ld_st_text = translate(args.dendri.resolve(), "ladder", "st", CASE / "ld/http-telemetry.ladder")
    includes, lib = stdlib_flags(args)
    with TemporaryDirectory(prefix="st-021-") as tmpdir:
        directory = Path(tmpdir)
        ld_st = directory / "ld_as_st.st"
        ld_st.write_text(ld_st_text, encoding="utf-8")
        print(roundtrip(args.dendri.resolve(), "st", ld_st), flush=True)
        check_native(args, source, scenarios, directory, includes, lib)
        print(f"ST/RuSTy: HTTP status, headers, fragmented TCP and invariants match {count} scans")

    callback = lambda kind, pins, memory: http_step(pins, memory)
    execute_network(
        "FBD",
        read_fbd(fbd, decode),
        scenarios,
        read_inputs,
        expect,
        OUTPUTS,
        decode,
        function_blocks={"HttpTelemetryCtrl": callback},
    )
    print(f"FBD: PLCopen TC6 HTTP server network matches {count} scans")

    execute_network(
        "CFC",
        read_cfc(cfc, decode),
        scenarios,
        read_inputs,
        expect,
        OUTPUTS,
        decode,
        function_blocks={"HttpTelemetryCtrl": callback},
    )
    print(f"CFC: editable network matches {count} scans")

    def make_helpers(state, inputs):
        def step():
            mem = state.setdefault("_mem", {})
            outputs = http_step(inputs, mem)
            state.update(outputs)
            state["TcpRxBuf"] = mem.get("tcp_buf", "")
            return 0
        return {"Tick": step, "STR_LEN": len}

    initial = {
        "PumpEnabled": False,
        "PumpOutput": False,
        "SetpointTenths": 250,
        "SafetyLockout": False,
        "RequestCount": 0,
        "ResponseReady": False,
        "HttpStatus": 0,
        "BodyLen": 0,
        "HttpErrorLight": False,
        "ResponseHead": "",
        "ResponseBody": "",
        "TcpRxBuf": "",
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
