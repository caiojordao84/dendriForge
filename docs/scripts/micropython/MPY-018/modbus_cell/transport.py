# Abstracted socket transport layer for MPY-018 Modbus TCP client.
# Isolates socket.socket from the protocol and sync state machine.

class BaseTransport:
    """Transport interface shared by the board and bench fixtures."""

    def connect(self):
        """Return True when connected, False on failure, or None while pending."""
        return False

    def close(self) -> None:
        pass

    def send(self, data: bytes) -> bool:
        return False

    def recv_nonblocking(self) -> bytes:
        return b""

    def is_connected(self) -> bool:
        return False


class TcpSocketTransport(BaseTransport):
    """TCP socket transport for MicroPython."""

    def __init__(self, host: str, port: int = 502) -> None:
        import errno
        import select
        import socket

        self._socket = socket
        self._select = select
        self._would_block = (errno.EAGAIN, getattr(errno, "EWOULDBLOCK", errno.EAGAIN))
        self._connecting = self._would_block + (errno.EINPROGRESS, getattr(errno, "EALREADY", errno.EINPROGRESS))
        self._address = socket.getaddrinfo(host, port, 0, socket.SOCK_STREAM)[0]
        self._sock = None
        self._poll = None
        self._connected = False
        self._tx_view = None

    def connect(self):
        if self._connected:
            return True
        try:
            if self._sock is None:
                family, kind, proto, _, address = self._address
                self._sock = self._socket.socket(family, kind, proto)
                self._sock.setblocking(False)
                try:
                    self._sock.connect(address)
                except OSError as exc:
                    if not exc.args or exc.args[0] not in self._connecting:
                        raise
                    self._poll = self._select.poll()
                    self._poll.register(self._sock, self._select.POLLOUT)
                    return None
            else:
                events = self._poll.poll(0)
                if not events:
                    return None
                flags = events[0][1]
                if flags & (self._select.POLLERR | self._select.POLLHUP | getattr(self._select, "POLLNVAL", 0)):
                    self.close()
                    return False
                if not flags & self._select.POLLOUT:
                    return None
                if hasattr(self._sock, "getsockopt") and hasattr(self._socket, "SO_ERROR"):
                    if self._sock.getsockopt(self._socket.SOL_SOCKET, self._socket.SO_ERROR):
                        self.close()
                        return False
            self._poll = None
            self._connected = True
            return True
        except OSError:
            self.close()
            return False

    def close(self) -> None:
        self._connected = False
        self._poll = None
        self._tx_view = None
        if self._sock is not None:
            try:
                self._sock.close()
            except OSError:
                pass
            self._sock = None

    def _flush_tx(self) -> bool:
        if self._tx_view is None:
            return True
        try:
            sent = self._sock.send(self._tx_view)
        except OSError as exc:
            if exc.args and exc.args[0] in self._would_block:
                return True
            self.close()
            return False
        if not sent:
            return True
        self._tx_view = None if sent == len(self._tx_view) else self._tx_view[sent:]
        return True

    def send(self, data: bytes) -> bool:
        if not self._connected or self._tx_view is not None:
            return False
        self._tx_view = memoryview(data)
        return self._flush_tx()

    def recv_nonblocking(self) -> bytes:
        if not self._connected or not self._flush_tx() or self._tx_view is not None:
            return b""
        try:
            chunk = self._sock.recv(260)
        except OSError as exc:
            if not exc.args or exc.args[0] not in self._would_block:
                self.close()
            return b""
        if chunk is None:
            return b""
        if chunk == b"":
            self.close()
        return chunk

    def is_connected(self) -> bool:
        return self._connected
