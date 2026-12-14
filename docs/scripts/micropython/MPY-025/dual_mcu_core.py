# Portable camera, wire protocol, and drive logic for MPY-025.
# Share the six-byte observation format and integer control rules with CPP-025.

LINK_BAUD = 9600
START_BYTE = 0xA5
PACKET_SIZE = 6
SEQUENCE_MASK = 0x7F
STEERING_LIMIT = 63

PUBLISH_MS = 100
MAX_FRAME_AGE_MS = 150
CAMERA_TIMEOUT_MS = 300
RANGE_TIMEOUT_MS = 150
PING_PERIOD_US = 65_000
ECHO_TIMEOUT_US = 25_000
STOP_DISTANCE_MM = 250
SLOW_DISTANCE_MM = 450


def ticks_diff_30(end: int, start: int) -> int:
    """Return the signed difference on a 30-bit tick ring."""
    return ((end - start + (1 << 29)) & ((1 << 30) - 1)) - (1 << 29)


def _trunc_div(numerator: int, denominator: int) -> int:
    """Match C++ signed integer division for a positive denominator."""
    if numerator < 0:
        return -((-numerator) // denominator)
    return numerator // denominator


def _crc8(values, start: int) -> int:
    """Calculate CRC-8 with polynomial 0x07 over three payload bytes."""
    crc = 0
    for i in range(start, start + 3):
        crc ^= values[i]
        for _ in range(8):
            high_bit = crc & 0x80
            crc = (crc << 1) & 0xFF
            if high_bit:
                crc ^= 0x07
    return crc


def encode_observation(sequence: int, valid: bool, offset: int) -> bytes:
    """Encode sequence, validity, deviation, and two CRC nibbles."""
    valid = valid and -STEERING_LIMIT <= offset <= STEERING_LIMIT
    packet = bytearray(PACKET_SIZE)
    packet[0] = START_BYTE
    packet[1] = sequence & SEQUENCE_MASK
    packet[2] = 1 if valid else 0
    packet[3] = STEERING_LIMIT + (offset if valid else 0)
    checksum = _crc8(packet, 1)
    packet[4] = checksum >> 4
    packet[5] = checksum & 0x0F
    return bytes(packet)


class ObservationDecoder:
    def __init__(self) -> None:
        self._body = bytearray(PACKET_SIZE - 1)
        self._used = -1

    def reset(self) -> None:
        self._used = -1

    def push(self, byte: int):
        """Return (sequence, valid, offset) only when a valid packet completes."""
        if byte == START_BYTE:
            self._used = 0
            return None
        if self._used < 0 or byte & 0x80:
            self.reset()
            return None
        self._body[self._used] = byte
        self._used += 1
        if self._used < PACKET_SIZE - 1:
            return None

        self.reset()
        sequence, flag, position, check_high, check_low = self._body
        if flag > 1 or position > 2 * STEERING_LIMIT or (flag == 0 and position != STEERING_LIMIT):
            return None
        checksum = _crc8(self._body, 0)
        if check_high != (checksum >> 4) or check_low != (checksum & 0x0F):
            return None
        return (sequence, flag == 1, position - STEERING_LIMIT)


GRID_COLUMNS = 12
GRID_ROWS = 6
DARK_MAX = 80
LIGHT_MIN = 160


def detect_guide(pixels, width: int, height: int) -> tuple:
    """Estimate the horizontal position of a dark guide on a light floor."""
    if pixels is None or width < GRID_COLUMNS or height < 2 * GRID_ROWS or len(pixels) != width * height:
        return (False, 0)
    bottom = height // 2
    dark = 0
    light = 0
    column_sum = 0
    for y in range(GRID_ROWS):
        row = bottom + ((2 * y + 1) * (height - bottom)) // (2 * GRID_ROWS)
        for x in range(GRID_COLUMNS):
            column = ((2 * x + 1) * width) // (2 * GRID_COLUMNS)
            sample = pixels[row * width + column]
            if sample <= DARK_MAX:
                dark += 1
                column_sum += 2 * x - (GRID_COLUMNS - 1)
            elif sample >= LIGHT_MIN:
                light += 1
    if not 4 <= dark <= 36 or light < 24:
        return (False, 0)
    return (True, _trunc_div(column_sum * STEERING_LIMIT, (GRID_COLUMNS - 1) * dark))


class CameraPublisher:
    def __init__(self, ticks_diff_fn=ticks_diff_30) -> None:
        self._ticks_diff = ticks_diff_fn
        self._last_publish_ms = None
        self._sequence = 0

    def step(self, capture, ticks_ms):
        """Publish the next observation when due using a grayscale capture callback."""
        now_ms = ticks_ms()
        if self._last_publish_ms is not None and self._ticks_diff(now_ms, self._last_publish_ms) < PUBLISH_MS:
            return None
        try:
            frame = capture() if capture is not None else None
        except OSError:
            frame = None
        now_ms = ticks_ms()
        valid, offset = False, 0
        if frame is not None:
            pixels, width, height, captured_ms = frame
            if 0 <= self._ticks_diff(now_ms, captured_ms) <= MAX_FRAME_AGE_MS:
                valid, offset = detect_guide(pixels, width, height)
        packet = encode_observation(self._sequence, valid, offset)
        self._sequence = (self._sequence + 1) & SEQUENCE_MASK
        self._last_publish_ms = ticks_ms()
        return packet


def echo_distance_mm(pulse_us: int) -> int:
    """Convert an HC-SR04 pulse to rounded millimeters, using zero for an invalid echo."""
    if not 116 <= pulse_us <= 23_200:
        return 0
    return (pulse_us * 10 + 29) // 58


_ECHO_IDLE = 0
_ECHO_WAIT_RISE = 1
_ECHO_WAIT_FALL = 2
_ECHO_READY = 3


class EchoCapture:
    """Store GPIO edge timestamps so the scanning loop never waits for the echo."""

    def __init__(self, ticks_diff_fn=ticks_diff_30) -> None:
        self._ticks_diff = ticks_diff_fn
        self._state = _ECHO_IDLE
        self._trigger_us = 0
        self._rise_us = 0
        self.finished_us = 0

    def arm(self, now_us: int) -> None:
        self._trigger_us = now_us
        self._state = _ECHO_WAIT_RISE

    def edge(self, high: int, now_us: int) -> None:
        # This path only changes pre-existing small integer fields in the GPIO IRQ.
        if self._state == _ECHO_WAIT_RISE and high:
            self._rise_us = now_us
            self._state = _ECHO_WAIT_FALL
        elif self._state == _ECHO_WAIT_FALL and not high:
            self.finished_us = now_us
            self._state = _ECHO_READY

    def take(self, now_us: int) -> int | None:
        """Return pulse duration, zero for timeout, or None while awaiting an echo."""
        if self._state == _ECHO_READY:
            self._state = _ECHO_IDLE
            if self._ticks_diff(self.finished_us, self._trigger_us) <= ECHO_TIMEOUT_US:
                return self._ticks_diff(self.finished_us, self._rise_us)
            return 0
        if self._state != _ECHO_IDLE and self._ticks_diff(now_us, self._trigger_us) >= ECHO_TIMEOUT_US:
            self._state = _ECHO_IDLE
            return 0
        return None


STOP = (0, 0)


class MotionController:
    def __init__(self, ticks_diff_fn=ticks_diff_30) -> None:
        self._ticks_diff = ticks_diff_fn
        self._decoder = ObservationDecoder()
        self._last_camera_ms = None
        self._last_sequence = 0
        self._valid_frames = 0
        self._offset = 0
        self._raw_mm = 0
        self._ema_q8 = 0
        self._last_range_ms = 0

    def _expire(self, now_ms: int) -> None:
        if self._last_camera_ms is not None and self._ticks_diff(now_ms, self._last_camera_ms) >= CAMERA_TIMEOUT_MS:
            self._last_camera_ms = None
            self._valid_frames = 0
            self._decoder.reset()
        if self._raw_mm and self._ticks_diff(now_ms, self._last_range_ms) >= RANGE_TIMEOUT_MS:
            self._raw_mm = 0
            self._ema_q8 = 0

    def receive(self, byte: int, now_ms: int) -> None:
        self._expire(now_ms)
        observation = self._decoder.push(byte)
        if observation is None:
            return
        sequence, valid, offset = observation
        forward = (sequence - self._last_sequence) & SEQUENCE_MASK
        if self._last_camera_ms is not None and not 1 <= forward <= 63:
            return
        self._last_sequence = sequence
        self._last_camera_ms = now_ms
        self._offset = offset
        if not valid:
            self._valid_frames = 0
        elif self._valid_frames < 2:
            self._valid_frames += 1

    def range_sample(self, distance_mm: int, now_ms: int) -> None:
        self._expire(now_ms)
        if not 20 <= distance_mm <= 4000:
            self._raw_mm = 0
            self._ema_q8 = 0
            return
        sample_q8 = distance_mm << 8
        self._ema_q8 = (3 * self._ema_q8 + sample_q8) // 4 if self._raw_mm else sample_q8
        self._raw_mm = distance_mm
        self._last_range_ms = now_ms

    def filtered_distance_mm(self) -> int:
        return (self._ema_q8 + 128) >> 8

    def command(self, now_ms: int) -> tuple:
        """Return left and right forward PWM commands in units of 0..255."""
        self._expire(now_ms)
        if self._valid_frames < 2 or self._raw_mm <= STOP_DISTANCE_MM:
            return STOP
        slow = self._raw_mm <= SLOW_DISTANCE_MM or self.filtered_distance_mm() <= SLOW_DISTANCE_MM
        base = 64 if slow else 120
        turn = _trunc_div(self._offset, 2)
        return (base + turn, base - turn)
