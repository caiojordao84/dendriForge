#!/usr/bin/env python3
"""Verify the CPP-025 wire and motion contract on CPython and MicroPython."""

import sys

if sys.implementation.name == "cpython":
    from pathlib import Path

    from mpy_shim import SimEnvironment

    CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-025"
    FRAMES = str(CASE_DIR.parent.parent / "cpp" / "CPP-025" / "frames") + "/"
    sys.path.insert(0, str(CASE_DIR))
else:
    FRAMES = "docs/scripts/cpp/CPP-025/frames/"

import dual_mcu_core as core


TICK_MASK = (1 << 30) - 1


def read_frame(name):
    with open(FRAMES + name + ".pgm", "rb") as source:
        fields = source.read().split()
    assert fields[0] == b"P2" and fields[3] == b"255"
    width = int(fields[1])
    height = int(fields[2])
    pixels = bytes(int(value) for value in fields[4:])
    assert len(pixels) == width * height
    return (pixels, width, height)


def deliver(controller, sequence, reading, now_ms, corrupt=False):
    sample = bytearray(core.encode_observation(sequence, reading[0], reading[1]))
    if corrupt:
        sample[-1] ^= 1
    for byte in sample:
        controller.receive(byte, now_ms & TICK_MASK)


def check_wire() -> None:
    packet = core.encode_observation(127, True, 34)
    assert packet == b"\xa5\x7f\x01\x61\x01\x05"
    decoder = core.ObservationDecoder()
    assert decoder.push(0x55) is None
    assert decoder.push(packet[0]) is None and decoder.push(packet[1]) is None
    for i in range(len(packet) - 1):
        assert decoder.push(packet[i]) is None
    assert decoder.push(packet[-1]) == (127, True, 34)

    corrupt = bytearray(packet)
    corrupt[-1] ^= 1
    for byte in corrupt:
        assert decoder.push(byte) is None

    # A missing start byte, invalid validity fields, and a damaged frame never decode.
    for body in ((1, 0, 0), (1, 2, 63), (1, 1, 127)):
        checksum = core._crc8(body, 0)
        for byte in (core.START_BYTE,) + body + (checksum >> 4, checksum & 0x0F):
            assert decoder.push(byte) is None
    for byte in packet[1:]:
        assert decoder.push(byte) is None

    invalid = core.encode_observation(128, True, 64)
    for i in range(len(invalid) - 1):
        assert decoder.push(invalid[i]) is None
    assert decoder.push(invalid[-1]) == (0, False, 0)


def check_vision_and_motion() -> None:
    left = core.detect_guide(*read_frame("left"))
    center = core.detect_guide(*read_frame("center"))
    right = core.detect_guide(*read_frame("right"))
    blank = core.detect_guide(*read_frame("blank"))
    assert left == (True, -34) and center == (True, 0) and right == (True, 34)
    assert blank == core.detect_guide(*read_frame("dark")) == (False, 0)
    assert core.detect_guide(bytes(4), 12, 12) == (False, 0)
    assert core.detect_guide(b"", 0, 0) == (False, 0)

    controller = core.MotionController()
    assert core.echo_distance_mm(3480) == 600
    assert core.echo_distance_mm(-1) == core.echo_distance_mm(25_000) == 0
    assert core.echo_distance_mm(116) == 20 and core.echo_distance_mm(23_200) == 4000

    controller.range_sample(600, 0)
    deliver(controller, 126, left, 0)
    assert controller.command(50) == (0, 0)
    deliver(controller, 127, center, 100)
    assert controller.command(100) == (120, 120)
    controller.range_sample(600, 175)
    deliver(controller, 0, right, 200)
    assert controller.command(200) == (137, 103)
    controller.range_sample(400, 205)
    assert controller.filtered_distance_mm() == 550
    assert controller.command(205) == (81, 47)
    controller.range_sample(200, 210)
    assert controller.filtered_distance_mm() == 463
    assert controller.command(210) == (0, 0)
    controller.range_sample(600, 230)
    deliver(controller, 1, blank, 250)
    assert controller.command(250) == (0, 0)
    deliver(controller, 2, left, 260)
    assert controller.command(260) == (0, 0)
    deliver(controller, 3, left, 360)
    assert controller.command(360) == (103, 137)
    assert controller.command(380) == (0, 0)
    controller.range_sample(600, 400)
    deliver(controller, 4, (True, -35), 400)
    assert controller.command(400) == (103, 137)  # Negative division truncates toward zero.
    controller.range_sample(250, 401)
    assert controller.command(401) == (0, 0)
    controller.range_sample(0, 402)
    assert controller.filtered_distance_mm() == 0


def check_deadlines_and_rearming() -> None:
    controller = core.MotionController()
    start = TICK_MASK - 100
    center = (True, 0)
    deliver(controller, 20, center, start)
    deliver(controller, 21, center, start + 100)
    controller.range_sample(600, (start + 100) & TICK_MASK)
    assert controller.command((start + 100) & TICK_MASK) == (120, 120)

    deliver(controller, 21, center, start + 200)  # Duplicate.
    deliver(controller, 20, center, start + 250)  # Older sequence.
    deliver(controller, 85, center, start + 275)  # Ambiguous half-turn in the sequence ring.
    deliver(controller, 22, center, start + 300, corrupt=True)
    controller.range_sample(600, (start + 350) & TICK_MASK)
    assert controller.command((start + 399) & TICK_MASK) == (120, 120)
    assert controller.command((start + 400) & TICK_MASK) == (0, 0)

    deliver(controller, 0, center, start + 410)
    assert controller.command((start + 420) & TICK_MASK) == (0, 0)
    deliver(controller, 1, center, start + 450)
    assert controller.command((start + 450) & TICK_MASK) == (120, 120)
    assert controller.command((start + 500) & TICK_MASK) == (0, 0)

    echo = core.EchoCapture()
    echo.arm(TICK_MASK - 50)
    echo.edge(1, 149)
    echo.edge(0, 3629)
    assert echo.take(3700) == 3480
    assert echo.take(3800) is None
    echo.arm(4000)
    assert echo.take(28_999) is None and echo.take(29_000) == 0
    echo.arm(30_000)
    echo.edge(1, 52_000)
    echo.edge(0, 55_001)
    assert echo.take(55_100) == 0  # Pulse ended after the trigger deadline.


def check_camera_publisher() -> None:
    publisher = core.CameraPublisher()
    pixels, width, height = read_frame("right")
    clock = [TICK_MASK - 80]
    age = [150]
    captures = []

    def ticks_ms():
        return clock[0] & TICK_MASK

    def capture():
        captures.append(ticks_ms())
        clock[0] += 5  # Capture can finish after the initial clock read.
        return (pixels, width, height, (ticks_ms() - age[0]) & TICK_MASK)

    assert publisher.step(capture, ticks_ms) == core.encode_observation(0, True, 34)
    clock[0] += 99
    assert publisher.step(capture, ticks_ms) is None and len(captures) == 1
    clock[0] += 1
    age[0] = 151
    assert publisher.step(capture, ticks_ms) == core.encode_observation(1, False, 0)
    clock[0] += 100
    age[0] = -1
    assert publisher.step(capture, ticks_ms) == core.encode_observation(2, False, 0)
    clock[0] += 100

    def camera_error():
        raise OSError("Camera unavailable")

    assert publisher.step(camera_error, ticks_ms) == core.encode_observation(3, False, 0)
    clock[0] += 100
    assert publisher.step(None, ticks_ms) == core.encode_observation(4, False, 0)


def check_board_profiles() -> None:
    class Bench(SimEnvironment):
        def make_modules(self):
            modules = super().make_modules()
            modules["machine"].disable_irq = lambda: 0
            modules["machine"].enable_irq = lambda state: None
            return modules

    sim = Bench()
    motion = sim.load_module(CASE_DIR / "mpy-025-pico-camera-car.py", "mpy_025_pico")
    camera_sim = Bench()
    camera = camera_sim.load_module(CASE_DIR / "mpy-025-esp32-camera-node.py", "mpy_025_camera")
    pixels, width, height = read_frame("right")
    camera.setup(lambda: (pixels, width, height, camera_sim.now_ms & TICK_MASK))
    motion.setup()

    assert sim.uart_settings[:2] == (0, 9600) and camera_sim.uart_settings[:2] == (2, 9600)
    assert motion.PIN_ECHO in sim.hard_irq_pins
    assert sim.get_pin(motion.PIN_STANDBY) == 0 and motion.loop() == (0, 0)
    assert sim.sleep_us_log == [10]

    def at(ms):
        sim.advance_ms(ms - sim.now_ms)

    def echo_pulse(width_us):
        sim.set_input_pin(motion.PIN_ECHO, 1)
        sim.now_us += width_us
        sim.now_ms = sim.now_us // 1000
        sim.set_input_pin(motion.PIN_ECHO, 0)

    def transfer():
        sim.feed_uart_rx(bytes(camera_sim.uart_tx_bytes))
        camera_sim.uart_tx_bytes = bytearray()
        return motion.loop()

    camera_sim.uart_write_results[:] = [2, None, 4]
    assert camera.loop() == 2 and transfer() == (0, 0)
    assert camera.loop() == 0 and transfer() == (0, 0)
    assert camera.loop() == 4 and transfer() == (0, 0)
    at(1)
    echo_pulse(3480)
    assert motion.loop() == (0, 0)  # A single valid observation never arms motion.

    at(64)
    assert motion.loop() == (0, 0) and sim.sleep_us_log == [10]
    at(65)
    motion.loop()
    assert sim.sleep_us_log == [10, 10]
    at(66)
    echo_pulse(3480)
    motion.loop()
    at(100)
    camera_sim.advance_ms(100)
    assert camera.loop() == 6 and transfer() == (137, 103)
    assert sim.get_pin(motion.PIN_STANDBY) == 1
    assert sim.get_pwm_duty(motion.PIN_LEFT_PWM) == 137 * 257
    assert sim.get_pwm_duty(motion.PIN_RIGHT_PWM) == 103 * 257

    at(130)
    assert motion.loop() == (137, 103)
    at(131)
    echo_pulse(1160)
    assert motion.loop() == (0, 0) and sim.get_pin(motion.PIN_STANDBY) == 0
    assert sim.get_pwm_duty(motion.PIN_LEFT_PWM) == sim.get_pwm_duty(motion.PIN_RIGHT_PWM) == 0

    at(195)
    motion.loop()
    at(196)
    echo_pulse(3480)
    assert motion.loop() == (137, 103)
    at(260)
    motion.loop()
    at(286)
    assert motion.loop() == (0, 0) and sim.get_pin(motion.PIN_STANDBY) == 0

    # Keep distance fresh while the camera stops publishing.
    for ping_ms in (325, 390):
        at(ping_ms)
        motion.loop()
        at(ping_ms + 1)
        echo_pulse(3480)
        assert motion.loop() == (137, 103)
    at(399)
    assert motion.loop() == (137, 103)
    at(400)
    assert motion.loop() == (0, 0) and sim.get_pin(motion.PIN_STANDBY) == 0
    at(410)
    sim.feed_uart_rx(core.encode_observation(0, True, 0))
    assert motion.loop() == (0, 0)
    at(420)
    sim.feed_uart_rx(core.encode_observation(1, True, 0))
    assert motion.loop() == (120, 120)
    assert sim.sleep_ms_calls == 0 and not sim.time_pulse_events


if __name__ == "__main__":
    check_wire()
    check_vision_and_motion()
    check_deadlines_and_rearming()
    check_camera_publisher()
    if sys.implementation.name == "cpython":
        check_board_profiles()
