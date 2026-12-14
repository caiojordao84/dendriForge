# Pure Modbus TCP MBAP (7-byte Big-Endian header) and PDU codec for MPY-018.
# Contains zero socket/machine dependencies for direct host and board reuse.

MBAP_HEADER_LEN = 7
MAX_MBAP_LENGTH = 254
MODBUS_PROTOCOL_ID = 0x0000
DEFAULT_UNIT_ID = 0x01
MAX_TX_ID = 0xFFFF

FUNC_READ_HOLDING = 0x03
FUNC_WRITE_SINGLE = 0x06
FUNC_WRITE_MULTIPLE = 0x10

# Shared Holding Register map (0x0000..0x0005)
REG_PLC_CMD_WORD = 0x0000
REG_PLC_WEIGHT_SP = 0x0001
REG_PLC_HEARTBEAT = 0x0002
REG_MCU_STATUS_WORD = 0x0003
REG_MCU_MEASURED_G = 0x0004
REG_MCU_PART_COUNT = 0x0005

PLC_CMD_STOP = 0
PLC_CMD_RUN = 1
PLC_CMD_RESET = 2

STATUS_READY = 0x0001
STATUS_RUNNING = 0x0002
STATUS_COMM_LOST_SAFE = 0x0004


def next_tx_id(current: int) -> int:
    """Advance the 16-bit transaction ID, skipping zero."""
    if (current <= 0) or (current >= MAX_TX_ID):
        return 1
    return current + 1


def _pack_u16_be(val: int) -> bytes:
    return bytes(((val >> 8) & 0xFF, val & 0xFF))


def _unpack_u16_be(buf: bytes, offset: int) -> int:
    return ((buf[offset] & 0xFF) << 8) | (buf[offset + 1] & 0xFF)


def build_mbap_frame(tx_id: int, unit_id: int, pdu: bytes) -> bytes:
    """Build the MBAP header and append the PDU."""
    length = 1 + len(pdu)
    header = (
        _pack_u16_be(tx_id)
        + _pack_u16_be(MODBUS_PROTOCOL_ID)
        + _pack_u16_be(length)
        + bytes((unit_id & 0xFF,))
    )
    return header + bytes(pdu)


def parse_mbap_frame(raw: bytes):
    """Decode a complete MBAP frame or return None."""
    if (not raw) or (len(raw) < MBAP_HEADER_LEN):
        return None
    tx_id = _unpack_u16_be(raw, 0)
    proto_id = _unpack_u16_be(raw, 2)
    length = _unpack_u16_be(raw, 4)
    unit_id = raw[6] & 0xFF
    if not 2 <= length <= MAX_MBAP_LENGTH or len(raw) != 6 + length:
        return None
    pdu = bytes(raw[MBAP_HEADER_LEN : 6 + length])
    return (tx_id, proto_id, length, unit_id, pdu)


def build_read_holding_req(tx_id: int, unit_id: int, start_addr: int, qty: int) -> bytes:
    pdu = bytes((FUNC_READ_HOLDING,)) + _pack_u16_be(start_addr) + _pack_u16_be(qty)
    return build_mbap_frame(tx_id, unit_id, pdu)


def parse_read_holding_resp(pdu: bytes, expected_qty: int):
    expected_bytes = expected_qty * 2
    if (not pdu) or (len(pdu) != (2 + expected_bytes)):
        return None
    if (pdu[0] != FUNC_READ_HOLDING) or (pdu[1] != expected_bytes):
        return None
    regs = []
    for idx in range(expected_qty):
        regs.append(_unpack_u16_be(pdu, 2 + (idx * 2)))
    return tuple(regs)


def build_write_single_req(tx_id: int, unit_id: int, addr: int, value: int) -> bytes:
    pdu = bytes((FUNC_WRITE_SINGLE,)) + _pack_u16_be(addr) + _pack_u16_be(value)
    return build_mbap_frame(tx_id, unit_id, pdu)


def build_write_multiple_req(tx_id: int, unit_id: int, start_addr: int, values: tuple) -> bytes:
    qty = len(values)
    byte_count = qty * 2
    payload = bytearray((FUNC_WRITE_MULTIPLE,))
    payload.extend(_pack_u16_be(start_addr))
    payload.extend(_pack_u16_be(qty))
    payload.append(byte_count & 0xFF)
    for val in values:
        payload.extend(_pack_u16_be(val))
    return build_mbap_frame(tx_id, unit_id, bytes(payload))


def parse_write_multiple_resp(pdu: bytes, expected_addr: int, expected_qty: int) -> bool:
    if (not pdu) or (len(pdu) != 5) or (pdu[0] != FUNC_WRITE_MULTIPLE):
        return False
    addr = _unpack_u16_be(pdu, 1)
    qty = _unpack_u16_be(pdu, 3)
    return (addr == expected_addr) and (qty == expected_qty)
