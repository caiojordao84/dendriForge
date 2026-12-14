# Pure HTTP/1.1 JSON telemetry router for MPY-021 (MCU-agnostic, MicroPython 1.29.0).
# Demonstrates closures (create_app without global), route callbacks (routes[path][method]),
# lambda expressions, exact UTF-8 Content-Length calculation, and state integrity.

import json

TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALFPERIOD = 1 << 29

STATE_IDLE = "IDLE"
STATE_REACT = "REACT"
STATE_WARN = "WARN"
STATE_DEEP_SLEEP = "DEEP_SLEEP"

CHECKIN_INTERVAL_MS = 3_600_000
UNLOCK_PASSWORD = "TECH-2026"

HTTP_REASONS = {
    200: "OK",
    400: "Bad Request",
    404: "Not Found",
    405: "Method Not Allowed",
    409: "Conflict",
}


def ticks_diff_30(end: int, start: int) -> int:
    """Return the signed difference on a 30-bit tick ring."""
    return ((end - start + TICKS_HALFPERIOD) & TICKS_MAX) - TICKS_HALFPERIOD


def _escape_json_str(text: str) -> str:
    out = '"'
    for ch in text:
        if ch == "\\":
            out += "\\\\"
        elif ch == '"':
            out += '\\"'
        elif ch == "\n":
            out += "\\n"
        elif ch == "\r":
            out += "\\r"
        elif ch == "\t":
            out += "\\t"
        else:
            out += ch
    out += '"'
    return out


def encode_json(value) -> str:
    """Serialize compact JSON consistently on CPython and MicroPython."""
    if value is None:
        return "null"
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, int):
        return str(value)
    if isinstance(value, str):
        return _escape_json_str(value)
    if isinstance(value, dict):
        items = []
        for k, v in value.items():
            items.append(_escape_json_str(str(k)) + ":" + encode_json(v))
        return "{" + ",".join(items) + "}"
    if isinstance(value, (list, tuple)):
        return "[" + ",".join(encode_json(v) for v in value) + "]"
    return _escape_json_str(str(value))


class CompanionState:
    def __init__(
        self,
        now_ms: int = 0,
        checkin_interval_ms: int = CHECKIN_INTERVAL_MS,
        state: str = STATE_IDLE,
        warning_count: int = 0,
        last_event: str = "BOOT_IDLE",
    ) -> None:
        self.state = state
        self.warning_count = warning_count
        self.checkin_interval_ms = checkin_interval_ms
        self.last_checkin_ms = now_ms
        self.last_event = last_event

    def remaining_ms(self, now_ms: int, ticks_diff_fn=ticks_diff_30) -> int:
        if (self.state == STATE_DEEP_SLEEP) or (self.state == STATE_WARN):
            return 0
        elapsed = ticks_diff_fn(now_ms, self.last_checkin_ms)
        if elapsed < 0:
            elapsed = 0
        rem = self.checkin_interval_ms - elapsed
        return rem if rem > 0 else 0

    def snapshot(self, now_ms: int, ticks_diff_fn=ticks_diff_30) -> dict:
        return {
            "state": self.state,
            "warning_count": self.warning_count,
            "remaining_ms": self.remaining_ms(now_ms, ticks_diff_fn),
            "locked": self.state == STATE_DEEP_SLEEP,
            "last_event": self.last_event,
        }


def build_http_response(status_code: int, payload: dict, extra_headers=None) -> bytes:
    """Build an HTTP/1.1 response with CRLF and an exact UTF-8 byte length."""
    reason = HTTP_REASONS.get(status_code, "OK")
    body_bytes = encode_json(payload).encode("utf-8")
    content_length = len(body_bytes)

    lines = [
        "HTTP/1.1 " + str(status_code) + " " + reason,
        "Content-Type: application/json",
        "Content-Length: " + str(content_length),
    ]
    if extra_headers:
        for key, val in extra_headers.items():
            lines.append(str(key) + ": " + str(val))
    lines.append("Connection: close")

    head_bytes = ("\r\n".join(lines) + "\r\n\r\n").encode("utf-8")
    return head_bytes + body_bytes


def parse_http_request(raw_request: bytes):
    """Parse an HTTP/1.x request into (method, path, headers, body_bytes) or None."""
    if not isinstance(raw_request, (bytes, bytearray, memoryview)):
        return None
    raw = bytes(raw_request)
    sep_idx = raw.find(b"\r\n\r\n")
    if sep_idx < 0:
        return None

    head_bytes = raw[:sep_idx]
    body_bytes = raw[sep_idx + 4 :]
    try:
        head_text = head_bytes.decode("utf-8")
    except UnicodeError:
        return None

    lines = head_text.split("\r\n")
    if (not lines) or (not lines[0]):
        return None

    req_parts = lines[0].split(" ")
    if len(req_parts) != 3:
        return None

    method, raw_target, version = req_parts
    if (not method) or (not method.isalpha()) or (not method.isupper()):
        return None
    if (not raw_target.startswith("/")) or (version not in ("HTTP/1.0", "HTTP/1.1")):
        return None

    headers = {}
    for line in lines[1:]:
        if ":" not in line:
            return None
        key, val = line.split(":", 1)
        key_clean = key.strip().lower()
        if not key_clean:
            return None
        headers[key_clean] = val.strip()

    if "content-length" in headers:
        try:
            declared_len = int(headers["content-length"])
        except ValueError:
            return None
        if (declared_len < 0) or (len(body_bytes) < declared_len):
            return None
        body_bytes = body_bytes[:declared_len]

    path = raw_target.split("?", 1)[0]
    return (method, path, headers, body_bytes)


def create_app(
    companion_state: CompanionState,
    unlock_password: str = UNLOCK_PASSWORD,
    clock_fn=None,
    ticks_diff_fn=ticks_diff_30,
):
    """Bind the application state to an independent request handler."""
    now_ms = clock_fn if (clock_fn is not None) else (lambda: 0)
    is_locked = lambda: companion_state.state == STATE_DEEP_SLEEP
    password_matches = lambda candidate: isinstance(candidate, str) and (candidate == unlock_password)
    make_error = lambda code, msg, extra=None: build_http_response(code, {"error": msg}, extra)

    def handle_status(_req) -> bytes:
        return build_http_response(200, companion_state.snapshot(now_ms(), ticks_diff_fn))

    def handle_checkin(req) -> bytes:
        body_bytes = req[3]
        try:
            body_text = body_bytes.decode("utf-8").strip()
        except UnicodeError:
            return make_error(400, "invalid_utf8")

        if body_text:
            try:
                parsed = json.loads(body_text)
            except ValueError:
                return make_error(400, "invalid_json")
            if not isinstance(parsed, dict):
                return make_error(400, "invalid_payload")

        if is_locked():
            return make_error(409, "locked")

        current_ms = now_ms()
        companion_state.state = STATE_IDLE
        companion_state.warning_count = 0
        companion_state.last_checkin_ms = current_ms
        companion_state.last_event = "HTTP_CHECKIN"
        return build_http_response(200, companion_state.snapshot(current_ms, ticks_diff_fn))

    def handle_unlock(req) -> bytes:
        body_bytes = req[3]
        try:
            body_text = body_bytes.decode("utf-8").strip()
        except UnicodeError:
            return make_error(400, "invalid_utf8")

        if not body_text:
            return make_error(400, "missing_body")

        try:
            parsed = json.loads(body_text)
        except ValueError:
            return make_error(400, "invalid_json")

        if (not isinstance(parsed, dict)) or ("password" not in parsed):
            return make_error(400, "missing_password")

        pw = parsed["password"]
        if not isinstance(pw, str):
            return make_error(400, "invalid_password_type")

        if not password_matches(pw):
            return make_error(400, "invalid_password")

        if not is_locked():
            return make_error(409, "not_locked")

        current_ms = now_ms()
        companion_state.state = STATE_IDLE
        companion_state.warning_count = 0
        companion_state.last_checkin_ms = current_ms
        companion_state.last_event = "HTTP_UNLOCK"
        return build_http_response(200, companion_state.snapshot(current_ms, ticks_diff_fn))

    routes = {
        "/health": {
            "GET": lambda _req: build_http_response(200, {"status": "ok"}),
        },
        "/status": {
            "GET": handle_status,
        },
        "/checkin": {
            "POST": handle_checkin,
        },
        "/unlock": {
            "POST": handle_unlock,
        },
    }

    def handle_request(raw_request: bytes) -> bytes:
        parsed = parse_http_request(raw_request)
        if parsed is None:
            return make_error(400, "bad_request")

        method = parsed[0]
        path = parsed[1]

        method_map = routes.get(path)
        if method_map is None:
            return make_error(404, "not_found")

        callback = method_map.get(method)
        if callback is None:
            allow = ", ".join(sorted(method_map.keys()))
            return make_error(405, "method_not_allowed", {"Allow": allow})

        return callback(parsed)

    return handle_request
