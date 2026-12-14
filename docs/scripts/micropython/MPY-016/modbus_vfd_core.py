# Pure Modbus RTU slave state machine for a VFD (MPY-016, MCU-agnostic, MicroPython 1.29.0).
# Demonstrates pre-allocated bytearray buffers, zero-copy memoryview CRC-16 slicing,
# explicit Big-Endian/Little-Endian byte packing, frame silence timeout, and watchdog.

TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALFPERIOD = 1 << 29

SLAVE_ID = 0x01
BUF_SIZE = 64

FRAME_TIMEOUT_MS = 10
WATCHDOG_TIMEOUT_MS = 5000

FUNC_READ_HOLDING = 0x03
FUNC_WRITE_SINGLE = 0x06
FUNC_EXCEPTION_BIT = 0x80

EXC_ILLEGAL_FUNCTION = 0x01
EXC_ILLEGAL_DATA_ADDRESS = 0x02
EXC_ILLEGAL_DATA_VALUE = 0x03

REG_CONTROL_WORD = 0x0000
REG_FREQ_REF = 0x0001
REG_STATUS_WORD = 0x0002
REG_ACTUAL_FREQ = 0x0003
NUM_REGS = 4

CTRL_STOP = 0x0000
CTRL_RUN = 0x0001
CTRL_FAULT_RESET = 0x0002
MAX_CONTROL_WORD = 2
MAX_FREQ_REF = 500

STATUS_RUNNING = 0x0001
STATUS_COMM_WATCHDOG_FAULT = 0x0002


def ticks_diff_30(end: int, start: int) -> int:
    """Return the signed difference on a 30-bit tick ring."""
    return ((end - start + TICKS_HALFPERIOD) & TICKS_MAX) - TICKS_HALFPERIOD


def unpack_u16_be(buf, offset: int) -> int:
    return ((buf[offset] & 0xFF) << 8) | (buf[offset + 1] & 0xFF)


def pack_u16_be(buf, offset: int, val: int) -> None:
    buf[offset] = (val >> 8) & 0xFF
    buf[offset + 1] = val & 0xFF


def crc16_modbus(view) -> int:
    """Compute CRC-16/MODBUS with seed 0xFFFF and reflected polynomial 0xA001."""
    crc = 0xFFFF
    for byte in view:
        crc ^= byte & 0xFF
        for _ in range(8):
            if (crc & 0x0001) != 0:
                crc = (crc >> 1) ^ 0xA001
            else:
                crc >>= 1
    return crc & 0xFFFF


def append_crc_le(buf, payload_len: int) -> int:
    """Append the CRC in low-byte-first order."""
    crc = crc16_modbus(memoryview(buf)[:payload_len])
    buf[payload_len] = crc & 0xFF
    buf[payload_len + 1] = (crc >> 8) & 0xFF
    return payload_len + 2


class VfdModbusSlave:
    def __init__(self, now_ms: int = 0) -> None:
        self.rx_buf = bytearray(BUF_SIZE)
        self.tx_buf = bytearray(BUF_SIZE)
        self._rx_view = memoryview(self.rx_buf)
        self._tx_view = memoryview(self.tx_buf)

        self.rx_len = 0
        self.rx_overflow = False
        self.last_rx_ms = now_ms
        self.last_valid_frame_ms = now_ms

        self.control_word = 0
        self.freq_ref = 0
        self.status_word = 0
        self.actual_freq = 0

    def rx_write_view(self, max_bytes: int):
        """Return a view of the available receive buffer space."""
        space = len(self.rx_buf) - self.rx_len
        if space <= 0:
            return self._rx_view[0:0]
        count = max_bytes if max_bytes < space else space
        return self._rx_view[self.rx_len : self.rx_len + count]

    def notify_rx_bytes(self, count: int, now_ms: int, overflow: bool = False) -> None:
        if overflow:
            self.rx_overflow = True
        if count > 0:
            new_len = self.rx_len + count
            self.rx_len = len(self.rx_buf) if new_len > len(self.rx_buf) else new_len
        self.last_rx_ms = now_ms

    def feed_bytes(self, data, now_ms: int) -> None:
        """Accumulate bytes up to the receive buffer capacity."""
        for byte in data:
            if self.rx_len < len(self.rx_buf):
                self.rx_buf[self.rx_len] = byte & 0xFF
                self.rx_len += 1
            else:
                self.rx_overflow = True
        self.last_rx_ms = now_ms

    def _read_reg(self, addr: int) -> int:
        if addr == REG_CONTROL_WORD:
            return self.control_word
        if addr == REG_FREQ_REF:
            return self.freq_ref
        if addr == REG_STATUS_WORD:
            return self.status_word
        return self.actual_freq

    def _build_exception(self, func: int, exc_code: int):
        self.tx_buf[0] = SLAVE_ID
        self.tx_buf[1] = (func | FUNC_EXCEPTION_BIT) & 0xFF
        self.tx_buf[2] = exc_code & 0xFF
        tx_len = append_crc_le(self.tx_buf, 3)
        return self._tx_view[:tx_len]

    def process_rx_frame(self, now_ms: int):
        """Validate unit ID, length and CRC, then return a view of the reply or None."""
        frame_len = self.rx_len
        overflow = self.rx_overflow
        self.rx_len = 0
        self.rx_overflow = False

        if overflow or (frame_len < 4):
            return None

        if self.rx_buf[0] != SLAVE_ID:
            return None

        payload_len = frame_len - 2
        calc_crc = crc16_modbus(self._rx_view[:payload_len])
        recv_crc = (self.rx_buf[payload_len] & 0xFF) | ((self.rx_buf[payload_len + 1] & 0xFF) << 8)
        if calc_crc != recv_crc:
            return None

        func = self.rx_buf[1]
        if func in (FUNC_READ_HOLDING, FUNC_WRITE_SINGLE) and frame_len != 8:
            return None

        # A complete, CRC-checked request refreshes the communication watchdog.
        self.last_valid_frame_ms = now_ms
        if func == FUNC_READ_HOLDING:
            start_addr = unpack_u16_be(self.rx_buf, 2)
            qty = unpack_u16_be(self.rx_buf, 4)
            if qty == 0:
                return self._build_exception(func, EXC_ILLEGAL_DATA_VALUE)
            if (start_addr >= NUM_REGS) or ((start_addr + qty) > NUM_REGS):
                return self._build_exception(func, EXC_ILLEGAL_DATA_ADDRESS)

            self.tx_buf[0] = SLAVE_ID
            self.tx_buf[1] = FUNC_READ_HOLDING
            self.tx_buf[2] = (qty * 2) & 0xFF
            offset = 3
            for i in range(qty):
                pack_u16_be(self.tx_buf, offset, self._read_reg(start_addr + i))
                offset += 2
            tx_len = append_crc_le(self.tx_buf, offset)
            return self._tx_view[:tx_len]

        if func == FUNC_WRITE_SINGLE:
            addr = unpack_u16_be(self.rx_buf, 2)
            val = unpack_u16_be(self.rx_buf, 4)
            if (addr >= NUM_REGS) or (addr in (REG_STATUS_WORD, REG_ACTUAL_FREQ)):
                return self._build_exception(func, EXC_ILLEGAL_DATA_ADDRESS)

            if addr == REG_CONTROL_WORD:
                if val > MAX_CONTROL_WORD:
                    return self._build_exception(func, EXC_ILLEGAL_DATA_VALUE)
                if val == CTRL_STOP:
                    self.control_word = CTRL_STOP
                    self.status_word &= ~STATUS_RUNNING
                    self.actual_freq = 0
                elif val == CTRL_RUN:
                    if (self.status_word & STATUS_COMM_WATCHDOG_FAULT) == 0:
                        self.control_word = CTRL_RUN
                        self.status_word |= STATUS_RUNNING
                        self.actual_freq = self.freq_ref
                elif val == CTRL_FAULT_RESET:
                    self.control_word = CTRL_STOP
                    self.status_word &= ~(STATUS_COMM_WATCHDOG_FAULT | STATUS_RUNNING)
                    self.actual_freq = 0
            elif addr == REG_FREQ_REF:
                if val > MAX_FREQ_REF:
                    return self._build_exception(func, EXC_ILLEGAL_DATA_VALUE)
                self.freq_ref = val
                if (self.status_word & STATUS_RUNNING) != 0:
                    self.actual_freq = val

            for i in range(8):
                self.tx_buf[i] = self.rx_buf[i]
            return self._tx_view[:8]

        return self._build_exception(func, EXC_ILLEGAL_FUNCTION)

    def check_watchdog(self, now_ms: int, ticks_diff_fn=ticks_diff_30) -> bool:
        if ticks_diff_fn(now_ms, self.last_valid_frame_ms) >= WATCHDOG_TIMEOUT_MS:
            self.control_word = CTRL_STOP
            self.actual_freq = 0
            self.status_word = (self.status_word & ~STATUS_RUNNING) | STATUS_COMM_WATCHDOG_FAULT
            return True
        return False

    def step(self, now_ms: int, ticks_diff_fn=ticks_diff_30):
        """Process a frame after 10 ms of silence and check the 5000 ms watchdog."""
        resp = None
        if (self.rx_len > 0) and (ticks_diff_fn(now_ms, self.last_rx_ms) >= FRAME_TIMEOUT_MS):
            resp = self.process_rx_frame(now_ms)
        self.check_watchdog(now_ms, ticks_diff_fn)
        return resp
