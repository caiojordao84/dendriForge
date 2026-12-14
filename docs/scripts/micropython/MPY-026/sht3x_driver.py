# External SHT3x-compatible I2C sensor driver adapter for MPY-026 (MCU-agnostic).
# Implements CRC-8 (polynomial 0x31, initial value 0xFF, no final XOR) and
# pure integer decicelsius/decipercent frame encoding and decoding.

SHT3X_DEFAULT_ADDR = 0x44
SHT3X_FRAME_BYTES = 6
SHT3X_CMD_MEAS_HIGH = b"\x24\x00"
SHT3X_CONVERSION_MS = 15


def crc8_sht3x(data) -> int:
    """Compute SHT3x CRC-8 over a byte sequence (poly 0x31, init 0xFF)."""
    crc = 0xFF
    for byte in data:
        crc ^= byte & 0xFF
        for _ in range(8):
            if (crc & 0x80) != 0:
                crc = ((crc << 1) ^ 0x31) & 0xFF
            else:
                crc = (crc << 1) & 0xFF
    return crc


def encode_sht3x_frame(temp_dc: int, hum_dp: int) -> bytes:
    """Build a valid 6-byte SHT3x frame from decicelsius and decipercent."""
    raw_t = ((temp_dc + 450) * 65535 + 875) // 1750
    if raw_t < 0:
        raw_t = 0
    elif raw_t > 65535:
        raw_t = 65535

    raw_rh = (hum_dp * 65535 + 500) // 1000
    if raw_rh < 0:
        raw_rh = 0
    elif raw_rh > 65535:
        raw_rh = 65535

    t_pair = bytes(((raw_t >> 8) & 0xFF, raw_t & 0xFF))
    h_pair = bytes(((raw_rh >> 8) & 0xFF, raw_rh & 0xFF))
    return t_pair + bytes((crc8_sht3x(t_pair),)) + h_pair + bytes((crc8_sht3x(h_pair),))


def decode_sht3x_frame(frame: bytes):
    """Validate 6-byte SHT3x frame CRC-8 and bounds; return (temp_dc, hum_dp) or None."""
    if (not frame) or (len(frame) != SHT3X_FRAME_BYTES):
        return None
    if crc8_sht3x(frame[0:2]) != frame[2]:
        return None
    if crc8_sht3x(frame[3:5]) != frame[5]:
        return None

    raw_t = ((frame[0] & 0xFF) << 8) | (frame[1] & 0xFF)
    raw_rh = ((frame[3] & 0xFF) << 8) | (frame[4] & 0xFF)

    temp_dc = -450 + ((raw_t * 1750 + 32767) // 65535)
    hum_dp = (raw_rh * 1000 + 32767) // 65535

    if (temp_dc < -400) or (temp_dc > 850) or (hum_dp < 0) or (hum_dp > 1000):
        return None
    return (temp_dc, hum_dp)


class Sht3xDriver:
    """Bus-agnostic SHT3x driver delegating I2C frame reads to an injected transport."""

    def __init__(self, transport, i2c_addr: int = SHT3X_DEFAULT_ADDR) -> None:
        self._transport = transport
        self.i2c_addr = i2c_addr

    def read(self) -> tuple:
        """Read sensor frame and return (temp_dc, hum_dp, valid)."""
        frame = self._transport.read_frame(self.i2c_addr, SHT3X_FRAME_BYTES)
        if frame is None:
            return (0, 0, False)
        decoded = decode_sht3x_frame(frame)
        if decoded is None:
            return (0, 0, False)
        return (decoded[0], decoded[1], True)
