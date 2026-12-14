#!/usr/bin/env python3
"""Host deterministic oracle for MPY-021 (Embedded HTTP Telemetry Server & Closures)."""

import ast
import json
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-021"
CORE_SRC = CASE_DIR / "http_server_core.py"
BOARD_SRC = CASE_DIR / "mpy-021-http-telemetry-server.py"


def check_syntax_and_ast() -> None:
    core_text = CORE_SRC.read_text(encoding="utf-8")
    board_text = BOARD_SRC.read_text(encoding="utf-8")
    with warnings.catch_warnings():
        warnings.simplefilter("error", SyntaxWarning)
        core_tree = ast.parse(core_text, filename=str(CORE_SRC))
        compile(core_tree, str(CORE_SRC), "exec")
        board_tree = ast.parse(board_text, filename=str(BOARD_SRC))
        compile(board_tree, str(BOARD_SRC), "exec")

    # Zero global statements allowed in core or adapter
    core_globals = [n for n in ast.walk(core_tree) if isinstance(n, ast.Global)]
    board_globals = [n for n in ast.walk(board_tree) if isinstance(n, ast.Global)]
    assert not core_globals and not board_globals, (core_globals, board_globals)

    create_app_fn = next(
        n for n in core_tree.body if isinstance(n, ast.FunctionDef) and n.name == "create_app"
    )
    lambdas = [n for n in ast.walk(create_app_fn) if isinstance(n, ast.Lambda)]
    inner_defs = [
        n.name for n in create_app_fn.body if isinstance(n, ast.FunctionDef)
    ]
    assert len(lambdas) >= 4, len(lambdas)
    assert "handle_request" in inner_defs


def assert_valid_http(raw_resp: bytes, expected_code: int) -> tuple:
    assert isinstance(raw_resp, bytes)
    sep = raw_resp.find(b"\r\n\r\n")
    assert sep > 0, raw_resp
    head_raw = raw_resp[:sep]
    body_bytes = raw_resp[sep + 4 :]

    # Verify strict CRLF framing in headers
    head_text = head_raw.decode("utf-8")
    assert "\n" not in head_text.replace("\r\n", ""), head_text

    lines = head_text.split("\r\n")
    status_parts = lines[0].split(" ", 2)
    assert len(status_parts) == 3 and status_parts[0] == "HTTP/1.1", lines[0]
    code = int(status_parts[1])
    assert code == expected_code, (code, expected_code, body_bytes)

    headers = {}
    for line in lines[1:]:
        k, v = line.split(":", 1)
        headers[k.strip()] = v.strip()

    assert headers["Content-Type"] == "application/json"
    assert headers["Connection"] == "close"
    assert int(headers["Content-Length"]) == len(body_bytes), (headers["Content-Length"], body_bytes)
    data = json.loads(body_bytes.decode("utf-8"))
    return (headers, data)


def _req(method: str, path: str, body: bytes = b"", headers: dict = None) -> bytes:
    hdr_lines = [f"{method} {path} HTTP/1.1", "Host: desk-companion.local"]
    extra = dict(headers or {})
    if body and ("Content-Length" not in extra):
        extra["Content-Length"] = str(len(body))
    for k, v in extra.items():
        hdr_lines.append(f"{k}: {v}")
    return ("\r\n".join(hdr_lines) + "\r\n\r\n").encode("utf-8") + body


def check_routes_content_length_and_state_integrity() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import http_server_core as hsc
    finally:
        sys.path.pop(0)

    clock = [TICKS_MAX - 500]
    state = hsc.CompanionState(now_ms=clock[0])
    app = hsc.create_app(state, "TECH-2026", lambda: clock[0] & TICKS_MAX, hsc.ticks_diff_30)

    # 1. GET /health (lambda callback)
    _h, body = assert_valid_http(app(_req("GET", "/health")), 200)
    assert body == {"status": "ok"}

    # 2. GET /status across 30-bit rollover
    clock[0] += 1200
    _h, body = assert_valid_http(app(_req("GET", "/status")), 200)
    assert body == {
        "state": "IDLE",
        "warning_count": 0,
        "remaining_ms": hsc.CHECKIN_INTERVAL_MS - 1200,
        "locked": False,
        "last_event": "BOOT_IDLE",
    }

    # 3. 404 Not Found & 405 Method Not Allowed preserve state
    _h404, b404 = assert_valid_http(app(_req("GET", "/unknown")), 404)
    assert b404 == {"error": "not_found"}

    h405, b405 = assert_valid_http(app(_req("POST", "/status")), 405)
    assert b405 == {"error": "method_not_allowed"} and h405["Allow"] == "GET"

    h405_u, b405_u = assert_valid_http(app(_req("GET", "/unlock")), 405)
    assert b405_u == {"error": "method_not_allowed"} and h405_u["Allow"] == "POST"

    # 4. Malformed requests -> 400 without exceptions or state mutation
    for bad in (
        b"",
        b"INVALID REQUEST\r\n\r\n",
        b"GET /status HTTP/2.0\r\n\r\n",
        b"GET status HTTP/1.1\r\n\r\n",
        b"GET /status HTTP/1.1\r\nBadHeader\r\n\r\n",
        b"POST /checkin HTTP/1.1\r\nContent-Length: abc\r\n\r\n",
        b"POST /checkin HTTP/1.1\r\nContent-Length: 10\r\n\r\n{}",
        b"GET /status HTTP/1.1\r\nX-Bad: \xff\r\n\r\n",
    ):
        assert_valid_http(app(bad), 400)

    # Confirm state was NOT altered by 400/404/405
    assert state.state == hsc.STATE_IDLE
    assert state.warning_count == 0
    assert state.last_event == "BOOT_IDLE"

    # 5. POST /checkin from WARN (warning_count = 2) resets timer and warnings
    state.state = hsc.STATE_WARN
    state.warning_count = 2
    state.last_event = "WARN_2"
    clock[0] += 500
    _h, body = assert_valid_http(app(_req("POST", "/checkin", b"{}")), 200)
    assert body["state"] == "IDLE" and body["warning_count"] == 0
    assert body["remaining_ms"] == hsc.CHECKIN_INTERVAL_MS
    assert body["last_event"] == "HTTP_CHECKIN"

    # Invalid JSON on /checkin -> 400 preserves state
    clock[0] += 250
    assert_valid_http(app(_req("POST", "/checkin", b"{bad")), 400)
    assert state.state == "IDLE" and state.last_event == "HTTP_CHECKIN"

    # POST /unlock while NOT in DEEP_SLEEP with wrong vs right password
    assert_valid_http(app(_req("POST", "/unlock", b"{}")), 400)
    assert_valid_http(app(_req("POST", "/unlock", b'{"password":"WRONG"}')), 400)
    assert_valid_http(app(_req("POST", "/unlock", b'{"password":"TECH-2026"}')), 409)

    # 6. Enter DEEP_SLEEP: /checkin -> 409; invalid unlock -> 400; valid unlock -> 200
    state.state = hsc.STATE_DEEP_SLEEP
    state.warning_count = 3
    state.last_event = "ENTER_DEEP_SLEEP"
    saved_checkin_ms = state.last_checkin_ms

    assert_valid_http(app(_req("POST", "/checkin")), 409)
    assert (state.state, state.warning_count, state.last_checkin_ms) == (
        "DEEP_SLEEP",
        3,
        saved_checkin_ms,
    )

    assert_valid_http(app(_req("POST", "/unlock", b'{"password":123}')), 400)
    assert_valid_http(app(_req("POST", "/unlock", b'{"password":"NOPE"}')), 400)
    assert state.state == "DEEP_SLEEP" and state.warning_count == 3

    clock[0] += 1000
    _h, unlocked = assert_valid_http(
        app(_req("POST", "/unlock", b'{"password":"TECH-2026"}')), 200
    )
    assert unlocked == {
        "state": "IDLE",
        "warning_count": 0,
        "remaining_ms": hsc.CHECKIN_INTERVAL_MS,
        "locked": False,
        "last_event": "HTTP_UNLOCK",
    }

    # 7. Closure isolation: second instance maintains independent state & password
    state2 = hsc.CompanionState(now_ms=0, state=hsc.STATE_DEEP_SLEEP, warning_count=3)
    app2 = hsc.create_app(state2, "ALT-PASS", lambda: 100)
    assert_valid_http(app2(_req("POST", "/unlock", b'{"password":"TECH-2026"}')), 400)
    assert_valid_http(app2(_req("POST", "/unlock", b'{"password":"ALT-PASS"}')), 200)
    assert state2.state == "IDLE" and state.last_event == "HTTP_UNLOCK"


def check_socket_adapter() -> None:
    sim = SimEnvironment(start_ms=TICKS_MAX - 100)
    mod = sim.load_module(BOARD_SRC, "mpy_021")
    state, handler = mod.create_server(password="TECH-2026")

    class FakeConn:
        def __init__(self, rx_bytes: bytes) -> None:
            self.rx = [rx_bytes]
            self.stall_send = False
            self.tx = bytearray()
            self.closed = False

        def setblocking(self, enabled) -> None:
            assert not enabled

        def recv(self, _n: int) -> bytes:
            if not self.rx:
                raise OSError(11)
            return self.rx.pop(0)

        def send(self, data) -> int:
            if self.stall_send:
                raise OSError(11)
            chunk = bytes(data[:16])  # simulate partial TCP write
            self.tx.extend(chunk)
            return len(chunk)

        def close(self) -> None:
            self.closed = True

    class FakeListenSocket:
        def __init__(self) -> None:
            self.queue: list[FakeConn] = []

        def accept(self):
            if not self.queue:
                raise OSError(11)
            return (self.queue.pop(0), ("192.168.1.50", 51234))

    sock = FakeListenSocket()
    # Non-blocking empty queue returns False
    assert mod.serve_once(sock, handler) is False

    # Serve GET /status across 30-bit rollover
    sim.advance_ms(300)
    conn = FakeConn(_req("GET", "/status"))
    sock.queue.append(conn)
    assert mod.serve_once(sock, handler) is True
    assert conn.closed is True
    _hdrs, data = assert_valid_http(bytes(conn.tx), 200)
    assert data["remaining_ms"] == 3_600_000 - 300
    assert state.warning_count == 0

    # The firmware loop keeps a client until the full request and response have crossed TCP.
    mod._runtime["sock"] = sock
    mod._runtime["handler"] = handler
    body = b'{"value":1}'
    request = _req("POST", "/checkin", body)
    split = request.index(b"\r\n\r\n") + 6
    conn = FakeConn(request[:split])
    sock.queue.append(conn)
    assert mod.loop() is False and not conn.closed and not conn.tx
    assert mod.loop() is False and not conn.closed  # Body bytes have not arrived.
    conn.rx.append(request[split:])
    assert mod.loop() is False and not conn.closed
    conn.stall_send = True
    assert mod.loop() is False and not conn.tx
    conn.stall_send = False
    for _ in range(32):
        if mod.loop():
            break
    assert conn.closed
    assert_valid_http(bytes(conn.tx), 200)

    conn = FakeConn(b"GET /status")
    sock.queue.append(conn)
    assert mod.loop() is False
    sim.advance_ms(mod.CLIENT_TIMEOUT_MS)
    assert mod.loop() is True and conn.closed
    assert sim.sleep_calls == 0


def run() -> None:
    check_syntax_and_ast()
    check_routes_content_length_and_state_integrity()
    check_socket_adapter()


if __name__ == "__main__":
    run()
