# MPY-021: TCP adapter for the Desk Companion HTTP telemetry server.
# Target: ESP32 or Raspberry Pi Pico W.

import errno
from micropython import const
import socket
import time

from http_server_core import (
    CompanionState,
    UNLOCK_PASSWORD,
    build_http_response,
    create_app,
)

HTTP_PORT = const(8080)
RECV_BUF_SIZE = const(1024)
LISTEN_BACKLOG = const(2)
CLIENT_TIMEOUT_MS = const(2000)
_WOULD_BLOCK = (errno.EAGAIN, getattr(errno, "EWOULDBLOCK", errno.EAGAIN))

_runtime = {
    "sock": None,
    "state": None,
    "handler": None,
    "client": None,
}


def _request_complete(data: bytes) -> bool:
    boundary = data.find(b"\r\n\r\n")
    if boundary < 0:
        return False
    content_length = 0
    for line in data[:boundary].split(b"\r\n")[1:]:
        fields = line.split(b":", 1)
        if len(fields) == 2 and fields[0].strip().lower() == b"content-length":
            try:
                content_length = int(fields[1])
            except ValueError:
                return True  # Let the HTTP parser report the malformed request.
    return len(data) >= boundary + 4 + content_length


class _Client:
    def __init__(self, conn, handler) -> None:
        conn.setblocking(False)
        self._conn = conn
        self._handler = handler
        self._since_ms = time.ticks_ms()
        self._rx = bytearray()
        self._tx = None
        self.closed = False

    def close(self) -> None:
        self.closed = True
        self._conn.close()

    def step(self) -> bool:
        """Advance one nonblocking socket operation and report forward progress."""
        if time.ticks_diff(time.ticks_ms(), self._since_ms) >= CLIENT_TIMEOUT_MS:
            self.close()
            return False
        try:
            if self._tx is not None:
                count = self._conn.send(self._tx)
                if not count:
                    return False
                if count == len(self._tx):
                    self.close()
                else:
                    self._tx = self._tx[count:]
                return True

            chunk = self._conn.recv(RECV_BUF_SIZE - len(self._rx))
            if chunk is None:
                return False
            if not chunk and not self._rx:
                self.close()
                return False
            self._rx.extend(chunk)
            data = bytes(self._rx)
            if _request_complete(data) or not chunk:
                self._tx = memoryview(self._handler(data))
            elif len(data) == RECV_BUF_SIZE:
                self._tx = memoryview(build_http_response(400, {"error": "request_too_large"}))
            return True
        except OSError as exc:
            if not exc.args or exc.args[0] not in _WOULD_BLOCK:
                self.close()
            return False


def create_server(companion_state=None, password: str = UNLOCK_PASSWORD) -> tuple:
    """Create the state and bind the request handler to the MicroPython clock."""
    state = companion_state if (companion_state is not None) else CompanionState(now_ms=time.ticks_ms())
    handler = create_app(state, password, time.ticks_ms, time.ticks_diff)
    return (state, handler)


def _accept(listen_sock, handle_request):
    try:
        conn, _addr = listen_sock.accept()
    except OSError:
        return None
    return _Client(conn, handle_request)


def serve_once(listen_sock, handle_request) -> bool:
    """Process one queued connection while its request and response can advance."""
    client = _accept(listen_sock, handle_request)
    if client is None:
        return False
    try:
        while not client.closed and client.step():
            pass
    finally:
        if not client.closed:
            client.close()
    return True


def get_state():
    return _runtime["state"]


def get_handler():
    return _runtime["handler"]


def setup(port: int = HTTP_PORT, password: str = UNLOCK_PASSWORD, host: str = "0.0.0.0") -> None:
    """Open the listening socket and initialize the application state."""
    if _runtime["client"] is not None:
        _runtime["client"].close()
        _runtime["client"] = None
    if _runtime["sock"] is not None:
        _runtime["sock"].close()
        _runtime["sock"] = None
    state, handler = create_server(None, password)
    sock = socket.socket()
    try:
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        sock.bind(socket.getaddrinfo(host, port, socket.AF_INET, socket.SOCK_STREAM)[0][-1])
        sock.listen(LISTEN_BACKLOG)
        sock.setblocking(False)
    except OSError:
        sock.close()
        raise
    _runtime["sock"] = sock
    _runtime["state"] = state
    _runtime["handler"] = handler


def loop() -> bool:
    """Advance the pending HTTP connection by one socket operation."""
    sock = _runtime["sock"]
    handler = _runtime["handler"]
    if (sock is None) or (handler is None):
        return False
    client = _runtime["client"]
    if client is None:
        client = _accept(sock, handler)
        if client is None:
            return False
        _runtime["client"] = client
    client.step()
    if client.closed:
        _runtime["client"] = None
        return True
    return False
