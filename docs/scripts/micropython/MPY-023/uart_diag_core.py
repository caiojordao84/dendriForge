# Portable byte-oriented UART diagnostic console for MPY-023.
# Match the CPP-023 wire contract with MicroPython literals and formatting.

MAX_LINE_BYTES = 32
MAX_VOLTAGE_MV = 5000

ERR_NONE = 0
ERR_UNKNOWN = 1
ERR_OVERFLOW = 2
ERR_ARG = 3

_HELP = (
    "DIAG " "v1.0\r\n"
    "\tCMDS: HELP|INFO|RAW|UTF8|ESC|ENC|BIN|SET <mV>|CLR\r\n"
    r"""PATH=C:\diag\log "ok" '1'""" "\r\n"
)
_RAW = r'''A\nB''' "|" r"C\tD" "|" r'E\"F' "\r\n"
_DEGREE = u"\u00b0"
_OMEGA = "\U000003a9"
_UTF8 = f"caf\u00e9 25{_DEGREE}C 10{_OMEGA}\r\n"
_ENC = f"ENC:{ord('A'):02X},{ord(_DEGREE):04X},{ord(_OMEGA):08X},{ord('Z'):04X}\r\n"
_ESC = b"\033[0m\a\b\f\v\t?\\\"'\x1b\r\n"
_BIN = b"\xaa\x00\xff" b"\x80\x00\x55"

_REPLIES = {
    b"HELP": bytes(_HELP, "utf-8"),
    b"RAW": bytes(_RAW, "utf-8"),
    b"UTF8": bytes(_UTF8, "utf-8"),
    b"ESC": _ESC,
    b"ENC": bytes(_ENC, "utf-8"),
    b"BIN": _BIN,
}


def _parse_voltage(argument: bytes) -> int | None:
    """Parse up to five ASCII digits and reject values beyond the diagnostic range."""
    if not 1 <= len(argument) <= 5:
        return None
    voltage = 0
    for digit in argument:
        if not 0x30 <= digit <= 0x39:
            return None
        voltage = voltage * 10 + digit - 0x30
    return voltage if voltage <= MAX_VOLTAGE_MV else None


class DiagnosticConsole:
    def __init__(self) -> None:
        self.voltage_mv = 3300
        self.error_code = ERR_NONE
        self.mode = 1
        self.offset = 12
        self._line = bytearray(MAX_LINE_BYTES)
        self._length = 0
        self._overflow = False
        self._last_was_cr = False

    def feed_byte(self, byte: int) -> bytes | None:
        """Consume one UART byte and return a reply when it completes a line."""
        if byte == 0x0A and self._last_was_cr:
            self._last_was_cr = False
            return None
        self._last_was_cr = byte == 0x0D

        if byte in (0x0A, 0x0D):
            return self._finish_line()
        if self._overflow:
            return None
        if byte in (0x08, 0x7F):
            if self._length:
                self._length -= 1
        elif self._length == MAX_LINE_BYTES:
            self._overflow = True
        else:
            self._line[self._length] = byte
            self._length += 1
        return None

    def _finish_line(self) -> bytes:
        if self._overflow:
            self._overflow = False
            self._length = 0
            self.error_code = ERR_OVERFLOW
            return b"ERR:OVERFLOW\r\n"
        line = bytes(memoryview(self._line)[:self._length])
        self._length = 0
        return self._dispatch(line)

    def _dispatch(self, line: bytes) -> bytes:
        if not line:
            return b"> "

        reply = _REPLIES.get(line)
        if reply is not None:
            return reply
        if line == b"INFO":
            text = (
                f"V={self.voltage_mv}mV ERR={self.error_code} "
                f"MODE={self.mode} OFF={self.offset}\r\n"
            )
            return bytes(text, "utf-8")
        if line == b"CLR":
            self.error_code = ERR_NONE
            return b"OK:CLR\r\n"
        if line == b"SET" or line.startswith(b"SET "):
            voltage = _parse_voltage(line[4:])
            if voltage is None:
                self.error_code = ERR_ARG
                return b"ERR:ARG\r\n"
            self.voltage_mv = voltage
            self.error_code = ERR_NONE
            return bytes(f"OK:V={voltage}mV\r\n", "utf-8")

        self.error_code = ERR_UNKNOWN
        return b"ERR:UNKNOWN\r\n"
