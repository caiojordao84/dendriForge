"""Board-independent 1x quadrature decoding and binary telemetry."""

import struct

# Four integer bases with digit separators.
SYNC_HEADER = 0xAA_55
MAX_POS = 10_000
MIN_POS = -10_000
FLAG_SAT_HIGH = 0b0000_0001
FLAG_SAT_LOW = 0b0000_0010
FLAG_DIR_CW = 0b0000_0100
STATUS_MASK = 0o0_7
STATUS_BITS = 3
TELEM_PERIOD_MS = 50


def pack_telemetry_frame(position: int, flags: int) -> bytes:
    """Encode the signed count, status and XOR checksum in a six-byte frame."""
    masked = flags & STATUS_MASK
    payload = struct.pack(">HhB", SYNC_HEADER, position, masked)
    checksum = payload[0] ^ payload[1] ^ payload[2] ^ payload[3] ^ payload[4]
    return struct.pack(">HhBB", SYNC_HEADER, position, masked, checksum)


class EncoderTelemetry:
    def __init__(self, now_ms: int):
        self._sample = 0
        self._last_sample_ms = now_ms

    def on_rising(self, b_level: int) -> None:
        """Sample channel B on a rising edge of channel A."""
        position = self._sample >> STATUS_BITS
        if b_level == 0:
            flags = FLAG_DIR_CW
            if position == MAX_POS:
                flags |= FLAG_SAT_HIGH
            else:
                position += 1
        else:
            flags = 0
            if position == MIN_POS:
                flags |= FLAG_SAT_LOW
            else:
                position -= 1

        # Publish one small integer so main-loop reads cannot mix two edges.
        self._sample = (position << STATUS_BITS) | flags

    def get_state(self) -> tuple:
        sample = self._sample
        return (sample >> STATUS_BITS, sample & STATUS_MASK)

    def next_frame(self, now_ms: int, ticks_diff):
        """Take one telemetry sample when the next period is due."""
        if ticks_diff(now_ms, self._last_sample_ms) < TELEM_PERIOD_MS:
            return None

        sample = self._sample
        self._last_sample_ms = now_ms
        return pack_telemetry_frame(sample >> STATUS_BITS, sample & STATUS_MASK)
