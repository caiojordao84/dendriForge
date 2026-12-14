#!/usr/bin/env python3
"""Build each Arduino fixture for the Uno and probe its firmware in simavr."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory


ORACLES = Path(__file__).resolve().parent
UNO = "arduino:avr:uno"
CASES = ("CPP-001", "CPP-002", "CPP-003", "CPP-004", "CPP-005", "CPP-006", "CPP-007", "CPP-008",
         "CPP-015", "CPP-016", "CPP-017", "CPP-018", "CPP-019", "CPP-020", "CPP-022", "CPP-023",
         "CPP-024", "CPP-025", "CPP-027")
ATMEGA328P_CYCLES_PER_US = 16
ADC_LOW, ADC_HIGH, OCR1A_LOW = 0x78, 0x79, 0x88
OCR0A, OCR2A = 0x47, 0xB3
Event = tuple[int, str, int, int]
Row = list[str]


def build_sketch(
    source: Path, work: Path, libraries: Path | None, profile: str | None = None,
    *, board: str = UNO, modules: tuple[Path, ...] = (),
) -> Path:
    case = source.stem[:7].upper().replace("-", "_")
    sketch_name = f"{case}_{profile.replace('=', '_')}" if profile else case
    sketch = work / (sketch_name if board == UNO else f"{sketch_name}_esp32")
    sketch.mkdir()
    (sketch / f"{sketch.name}.ino").touch()
    for path in (source, *modules):
        shutil.copyfile(path, sketch / path.name)
    command = [
        "arduino-cli", "compile", "-b", board, "--jobs", "2",
        "--build-path", str(sketch / "build"),
    ]
    if libraries is not None:
        command.extend(["--libraries", str(libraries)])
    cpp14_cases = {"CPP_002", "CPP_006", "CPP_008", "CPP_024", "CPP_025"}
    cpp17_cases = {"CPP_018", "CPP_022", "CPP_023", "CPP_027"}
    if board == UNO and case in cpp17_cases:
        flags = ["-std=gnu++17"]
    elif board == UNO and case in cpp14_cases:
        flags = ["-std=gnu++14"]
    else:
        flags = []
    if profile:
        flags.append(f"-D{profile}")
    if flags:
        command.extend(["--build-property", "compiler.cpp.extra_flags=" + " ".join(flags)])
    env = dict(os.environ, ARDUINO_BUILD_CACHE_PATH=str(work / "cache"))
    result = subprocess.run(
        [*command, str(sketch)], env=env, capture_output=True, text=True, timeout=120
    )
    if profile == "BLINK_ACTIVE_PROFILE=3":
        assert result.returncode and "#error" in result.stderr, result.stderr
    elif result.returncode:
        raise RuntimeError(result.stdout + result.stderr)
    return sketch / "build" / f"{sketch.name}.ino.elf"


def trace(
    binary: Path, firmware: Path, duration_us: int, events: list[Event], *pins: str
) -> list[Row]:
    path = firmware.with_suffix(".events")
    path.write_text(
        "".join(f"{time} {port} {address} {value}\n"
                for time, port, address, value in sorted(events)),
        encoding="ascii",
    )
    output = subprocess.check_output(
        [binary, firmware, str(duration_us), path, *pins], text=True, timeout=30
    )
    return [line.split() for line in output.splitlines()
            if line.startswith(("PIN ", "REG ", "UART ", "SPI "))]


def edges(rows: list[Row], pin: str, level: int) -> list[float]:
    return [int(row[1]) / ATMEGA328P_CYCLES_PER_US for row in rows
            if row[0] == "PIN" and row[2] == pin and int(row[3]) == level]


def registers(rows: list[Row]) -> dict[int, int]:
    return {int(row[2]): int(row[3]) for row in rows if row[0] == "REG"}


def check_times(actual: list[float], expected: list[int]) -> None:
    assert len(actual) == len(expected), (actual, expected)
    assert all(abs(a - e) <= 1600 for a, e in zip(actual, expected)), (actual, expected)


def check_blink(binary: Path, standard: Path, inverted: Path) -> None:
    rows = trace(binary, standard, 2_010_000, [], "B5")
    check_times(edges(rows, "B5", 1), [500_000, 1_500_000])
    check_times(edges(rows, "B5", 0), [1_000_000, 2_000_000])
    rows = trace(binary, inverted, 2_010_000, [], "D2")
    check_times(edges(rows, "D2", 0), [800_000, 1_800_000])
    check_times(edges(rows, "D2", 1), [0, 1_000_000, 2_000_000])
    print("CPP-001 perfis normal e invertido OK")


def check_encoder(binary: Path, firmware: Path) -> None:
    events = [
        (0, "D", 2, 0), (0, "D", 3, 0),
        (5000, "D", 2, 1), (6000, "D", 2, 0),
        (7000, "D", 3, 1), (8000, "D", 2, 1),
        (9000, "D", 2, 0), (10_000, "D", 3, 0),
    ]
    for pulse in range(400):
        start = 20_000 + 100 * pulse
        events.extend([(start, "D", 2, 1), (start + 50, "D", 2, 0)])
    rows = trace(binary, firmware, 350_000, events, "UART")
    wire = bytes(int(row[2]) for row in rows if row[0] == "UART")
    assert len(wire) % 8 == 0
    frames = [wire[i:i + 8] for i in range(0, len(wire), 8)]
    assert frames[0] == bytes.fromhex("aa 01 00 00 00 01 01 ab")
    assert frames[1] == bytes.fromhex("aa 03 00 00 00 00 ff 56")
    assert frames[-1] == bytes.fromhex("aa 01 00 00 01 90 01 3b")
    assert 0 < len(frames) - 2 < 400
    print(f"CPP-002 400 bordas preservadas em {len(frames) - 2} tramas")


def check_calibration(binary: Path, firmware: Path) -> None:
    rows = trace(binary, firmware, 6000, [
        (0, "A", 0, 1500),
        (5000, "R", ADC_LOW, 0), (5000, "R", ADC_HIGH, 0),
        (5000, "R", OCR1A_LOW, 0),
    ])
    values = registers(rows)
    adc = values[ADC_LOW] + 256 * values[ADC_HIGH]
    assert 305 <= adc <= 308, adc
    assert values[OCR1A_LOW] in (127, 128), values
    print(f"CPP-003 ponto médio a 1,5 V, ADC {adc}/1023, PWM {values[OCR1A_LOW]}/255")


def check_timers(binary: Path, firmware: Path) -> None:
    rows = trace(binary, firmware, 1_000_000, [
        (0, "D", 4, 1), (20_000, "D", 4, 0), (520_000, "D", 4, 1),
    ], "B2", "B3", "B4")
    for pin, start, end in [("B2", 320_000, 520_000),
                            ("B3", 20_000, 920_000),
                            ("B4", 20_000, 270_000)]:
        check_times(edges(rows, pin, 1), [start])
        check_times([t for t in edges(rows, pin, 0) if t > 10_000], [end])
    print("CPP-004 GPIO de TON, TOF e TP OK")


def check_debounce(binary: Path, firmware: Path) -> None:
    rows = trace(binary, firmware, 250_000, [
        (0, "D", 5, 1), (30_000, "D", 5, 0), (40_000, "D", 5, 1),
        (45_000, "D", 5, 0), (150_000, "D", 5, 1),
    ], "B5")
    rising = edges(rows, "B5", 1)
    check_times(rising, [95_000])
    falling = [t for t in edges(rows, "B5", 0) if t > rising[0]]
    assert len(falling) == 1, falling
    duration_us = falling[0] - rising[0]
    check_times([duration_us], [100_000])
    print(f"CPP-005 um clique, LED alto durante {duration_us / 1000:.1f} ms")


def check_display(binary: Path, firmware: Path, active_level: int) -> None:
    pins = ("B2", "B3", "B4", "B5")
    rows = trace(binary, firmware, 2_250_000, [], *pins, "C0")
    selected = sorted((t, pin) for pin in pins for t in edges(rows, pin, active_level)
                      if t > 1000)
    first_scan = selected[:4]
    assert [pin for _, pin in first_scan] == list(pins), first_scan
    check_times([t for t, _ in first_scan], [4000, 8000, 12_000, 16_000])
    check_times(edges(rows, "C0", 1), [2_000_000])
    check_times([t for t in edges(rows, "C0", 0) if t > 1000], [2_200_000])


def check_traffic_light(binary: Path, firmware: Path) -> None:
    # Vehicle and pedestrian indications in the fixture's Uno pin map.
    r1_green, r1_yellow, r1_red = "B2", "B3", "B4"
    r2_green, r2_yellow, r2_red = "C3", "B5", "C4"
    p1_green, p1_red, p2_green, p2_red = "B0", "B1", "D5", "D6"
    p1_tone, p2_tone = "D2", "D3"
    pins = (r1_green, r1_yellow, r1_red, r2_green, r2_yellow, r2_red,
            p1_green, p1_red, p2_green, p2_red, p1_tone, p2_tone)
    idle_buttons = [(0, "D", 7, 1), (0, "D", 4, 1)]
    normal = trace(binary, firmware, 3_900_000, idle_buttons, *pins)
    check_times(edges(normal, r1_green, 1), [250_000, 3_750_000])
    check_times(edges(normal, r2_green, 1), [2_000_000])
    assert not edges(normal, p1_green, 1) and not edges(normal, p2_green, 1)
    assert not edges(normal, p1_tone, 1) and not edges(normal, p2_tone, 1)

    requests = trace(binary, firmware, 12_000_000, idle_buttons + [
        (0, "A", 0, 5000),
        (300_000, "D", 7, 0), (300_000, "D", 4, 0),
        (400_000, "D", 7, 1), (400_000, "D", 4, 1),
    ], *pins)
    check_times(edges(requests, r1_green, 1), [250_000, 11_750_000])
    check_times([t for t in edges(requests, r1_green, 0) if t > 1000], [1_250_000])
    check_times(edges(requests, r2_green, 1), [4_000_000])
    check_times([t for t in edges(requests, r2_green, 0) if t > 1000], [9_000_000])
    check_times(edges(requests, p1_green, 1), [4_000_000])
    check_times(edges(requests, p2_green, 1), [11_750_000])
    check_times([t for t in edges(requests, r1_yellow, 0) if t > 1000], [3_750_000])
    check_times([t for t in edges(requests, r2_yellow, 0) if t > 1000], [11_500_000])
    for pin, walk_pin, period_us in (
        (p1_tone, p1_green, 1000),
        (p2_tone, p2_green, 833),
    ):
        start, = edges(requests, walk_pin, 1)
        end = next((t for t in edges(requests, walk_pin, 0) if t > start), 12_000_000)
        pulses = edges(requests, pin, 1)
        assert len(pulses) >= 2, (pin, pulses)
        assert start <= pulses[0] <= start + period_us and pulses[-1] <= end, (
            pin, pulses[0], pulses[-1], start, end
        )
        assert abs(pulses[1] - pulses[0] - period_us) <= 30, (pin, pulses[:2], period_us)

    for rows in (normal, requests):
        levels = dict.fromkeys(pins, False)
        for _, _, pin, value in rows:
            levels[pin] = value == "1"
            road1_active = levels[r1_green] or levels[r1_yellow]
            road2_active = levels[r2_green] or levels[r2_yellow]
            assert not (road1_active and road2_active)
            assert not (road1_active and levels[p1_green])
            assert not (road2_active and levels[p2_green])
            assert not (levels[p1_green] and levels[p2_green])
    print("CPP-007 ciclo normal, pedidos retidos, tempos e intertravamento OK")


def check_spi_matrix(binary: Path, firmware: Path) -> None:
    font = tuple(bytes.fromhex(glyph) for glyph in (
        "3c 66 6e 76 66 66 3c 00", "18 38 18 18 18 18 7e 00",
        "3c 66 06 1c 30 60 7e 00", "3c 66 06 1c 06 66 3c 00",
        "0c 1c 3c 6c 7e 0c 0c 00", "7e 60 7c 06 06 66 3c 00",
        "3c 60 7c 66 66 66 3c 00", "7e 06 0c 18 30 30 30 00",
        "3c 66 66 3c 66 66 3c 00", "3c 66 66 3e 06 0c 38 00",
    ))
    spcr, spsr = 0x4C, 0x4D  # ATmega328P data-space addresses.
    rows = trace(binary, firmware, 9_100_000, [
        (1000, "R", spcr, 0), (1000, "R", spsr, 0),
    ], "B2", "SPI")
    values = registers(rows)
    assert values[spcr] == 0x51 and (values[spsr] & 1) == 0, values

    frames: list[tuple[float, bytes]] = []
    selected_at = None
    packet = bytearray()
    for kind, cycles, *signal in rows:
        if kind == "SPI":
            assert selected_at is not None, (kind, cycles, signal)
            packet.append(int(signal[0]))
        elif kind == "PIN":
            time_us = int(cycles) / ATMEGA328P_CYCLES_PER_US
            if signal[1] == "0":
                assert selected_at is None
                selected_at = time_us
            elif selected_at is not None:
                assert len(packet) == 2, (selected_at, packet)
                frames.append((selected_at, bytes(packet)))
                selected_at = None
                packet.clear()

    assert len(frames) >= 4500
    for index, (_, payload) in enumerate(frames):
        assert payload[0] == 1 << (index % 8), (index, payload)

    row_periods = [b[0] - a[0] for a, b in zip(frames, frames[1:])]
    assert 1950 <= min(row_periods) and max(row_periods) <= 2250, (
        min(row_periods), max(row_periods)
    )
    screen_periods = [frames[i + 8][0] - frames[i][0] for i in range(0, len(frames) - 8, 8)]
    assert 15_950 <= min(screen_periods) and max(screen_periods) <= 16_400, (
        min(screen_periods), max(screen_periods)
    )

    displayed = []
    origin = frames[0][0]
    for index in range(0, len(frames) - 7, 8):
        glyph = bytes(payload[1] for _, payload in frames[index:index + 8])
        assert glyph in font, (index, glyph.hex())
        digit = font.index(glyph)
        if not displayed or digit != displayed[-1]:
            expected = (9 - digit) * 1_000_000
            elapsed = frames[index][0] - origin
            assert expected - 500 <= elapsed <= expected + 17_000, (digit, elapsed)
            displayed.append(digit)
    assert displayed == list(range(9, -1, -1)), displayed
    print(f"CPP-008 SPI [linha, colunas] OK, 9 → 0, quadro de "
          f"{min(screen_periods) / 1000:.2f} a {max(screen_periods) / 1000:.2f} ms")


def check_ultrasound(binary: Path, firmware: Path) -> None:
    events = [(0, "D", 3, 0)]
    for time in (40_000, 280_000, 410_000, 680_000, 960_000, 1_300_000):
        events.extend([(time, "R", OCR0A, 0), (time, "R", OCR2A, 0)])
    rows = trace(binary, firmware, 1_400_000, events, "D2", "D6", "B3")
    trigger = edges(rows, "D2", 1)
    gaps = [b - a for a, b in zip(trigger, trigger[1:])]
    assert len(gaps) >= 4 and min(gaps) > 60_000, gaps
    assert all(int(row[3]) == 0 for row in rows if row[0] == "REG")
    assert not edges(rows, "D6", 1) and not edges(rows, "B3", 1)

    echo_start = int(trigger[0]) + 300
    rows = trace(binary, firmware, 300_000, [
        (0, "D", 3, 0), (echo_start, "D", 3, 1), (echo_start + 2900, "D", 3, 0),
        (290_000, "R", OCR0A, 0), (290_000, "R", OCR2A, 0),
    ])
    assert registers(rows) == {OCR0A: 191, OCR2A: 191}, rows
    print(f"CPP-024 motores parados sem eco, intervalo mínimo {min(gaps) / 1000:.1f} ms")


def check_vision_link(binary: Path, firmware: Path) -> None:
    standby, trigger_pin = "D3", "B5"
    idle_echo = [(0, "B", 4, 0)]
    idle = trace(binary, firmware, 800_000, idle_echo, standby, trigger_pin)
    assert not edges(idle, standby, 1)

    events = idle_echo.copy()
    for index, ping in enumerate(edges(idle, trigger_pin, 1)[:10]):
        start = int(ping) + 1200
        width = 1160 if index == 3 else 3480
        events.extend([(start, "B", 4, 1), (start + width, "B", 4, 0)])

    # Independent CRC-8/0x07 oracle for the camera's three payload bytes.
    for start, sequence, offset in (
        (30_000, 126, 34), (130_000, 127, 34), (225_000, 127, 34),
        (500_000, 0, -34), (600_000, 1, -34),
    ):
        payload = (sequence, 1, offset + 63)
        crc = 0
        for value in payload:
            crc ^= value
            for _ in range(8):
                crc = ((crc << 1) ^ (7 if crc & 128 else 0)) & 255
        packet = (0xa5, *payload, crc >> 4, crc & 15)
        events.extend((start + index * 1200, "U", 0, byte)
                      for index, byte in enumerate(packet))

    for time in (160_000, 630_000):
        events.extend([(time, "R", 0x47, 0), (time, "R", 0x48, 0)])
    rows = trace(binary, firmware, 800_000, events, standby, trigger_pin)
    levels = [(int(row[1]) / 16, row[3] == "1") for row in rows
              if row[0] == "PIN" and row[2] == standby]
    for time, expected in (
        (80_000, False), (160_000, True), (220_000, False), (300_000, True),
        (460_000, False), (550_000, False), (630_000, True), (720_000, False),
    ):
        observed = next((level for at, level in reversed(levels) if at <= time), False)
        assert observed == expected, (time, levels)
    assert [int(row[3]) for row in rows if row[0] == "REG"] == [137, 103, 103, 137]
    print("CPP-025 ecos, deriva dos motores, perda de UART e rearme OK")


def check_pneumatic_station(binary: Path, firmware: Path) -> None:
    events = [
        # Home, selector 3, and closed NC contacts. NO inputs use the pull-ups.
        (0, "D", 2, 0), (0, "D", 4, 0), (0, "D", 6, 0), (0, "D", 7, 0),
        (0, "B", 3, 0), (0, "B", 4, 0),
        (20_000, "B", 2, 0),
        # Release each old limit before the other limit closes.
        (99_000, "D", 2, 1), (100_000, "D", 3, 0),
        (699_000, "D", 3, 1), (700_000, "D", 2, 0),
        (1_299_000, "D", 4, 1), (1_300_000, "D", 5, 0),
        (1_899_000, "D", 5, 1), (1_900_000, "D", 4, 0),
        # Retry, open and close Stop while Start remains held.
        (2_500_000, "B", 2, 1), (2_520_000, "B", 2, 0),
        (2_600_000, "B", 3, 1), (2_650_000, "B", 3, 0),
        # Emergency, rejected held Reset, then new Reset after recovery.
        (2_700_000, "B", 2, 1), (2_750_000, "B", 2, 0),
        (2_800_000, "B", 4, 1), (2_810_000, "C", 0, 0),
        (2_850_000, "B", 4, 0), (2_875_000, "C", 0, 1),
        (2_900_000, "C", 0, 0),
        # Start again with A1 unconfirmed for the entire movement.
        (2_925_000, "B", 2, 1), (2_950_000, "B", 2, 0),
    ]
    pins = ("C1", "C2", "C3", "C4", "C5", "B5")
    rows = trace(binary, firmware, 6_050_000, events, *pins)
    for pin, rises, falls in (
        ("C1", [20_000, 2_520_000, 2_750_000, 2_950_000],
         [600_000, 2_600_000, 2_800_000, 5_950_000]),
        ("C2", [600_000], [1_200_000]),
        ("C3", [1_200_000], [1_800_000]),
        ("C4", [1_800_000], [2_400_000]),
        ("C5", [20_000, 2_520_000, 2_750_000, 2_950_000],
         [2_400_000, 2_600_000, 2_800_000, 5_950_000]),
        ("B5", [2_800_000, 5_950_000], [2_900_000]),
    ):
        check_times(edges(rows, pin, 1), rises)
        check_times([edge for edge in edges(rows, pin, 0) if edge > 1_000], falls)

    active_coils = set()
    for _, _, pin, level in rows:
        if pin in pins[:4]:
            if level == "1":
                active_coils.add(pin)
            else:
                active_coils.discard(pin)
            assert len(active_coils) <= 1, (pin, active_coils)
    print("CPP-015 sequência, GPIO, intertravamento, Stop, emergência e timeout OK")


def _modbus_crc16(payload: bytes) -> bytes:
    crc = 0xFFFF
    for byte in payload:
        crc ^= byte
        for _ in range(8):
            if crc & 1:
                crc = (crc >> 1) ^ 0xA001
            else:
                crc >>= 1
    return payload + bytes((crc & 0xFF, (crc >> 8) & 0xFF))


def check_modbus_vfd(binary: Path, firmware: Path) -> None:
    def send_at(start_us: int, frame: bytes) -> list[Event]:
        return [(start_us + i * 1200, "U", 0, b) for i, b in enumerate(frame)]

    req_freq = _modbus_crc16(bytes((0x01, 0x06, 0x00, 0x01, 0x01, 0x5E)))
    req_start = _modbus_crc16(bytes((0x01, 0x06, 0x00, 0x00, 0x00, 0x01)))
    req_read_all = _modbus_crc16(bytes((0x01, 0x03, 0x00, 0x00, 0x00, 0x05)))
    bad_crc_payload = bytearray(_modbus_crc16(bytes((0x01, 0x03, 0x00, 0x00, 0x00, 0x01))))
    bad_crc_payload[-1] ^= 0x01
    req_bad_func = _modbus_crc16(bytes((0x01, 0x04, 0x00, 0x00, 0x00, 0x01)))
    req_write_ro = _modbus_crc16(bytes((0x01, 0x06, 0x00, 0x02, 0x00, 0x00)))
    req_bad_val = _modbus_crc16(bytes((0x01, 0x06, 0x00, 0x01, 0x01, 0xF5)))
    req_read_fault = _modbus_crc16(bytes((0x01, 0x03, 0x00, 0x04, 0x00, 0x01)))

    events: list[Event] = [
        (0, "D", 2, 0),  # Emergency_Stop NC closed (normal operation)
        *send_at(50_000, req_freq),
        *send_at(120_000, req_start),
        *send_at(200_000, req_read_all),
        *send_at(280_000, bytes(bad_crc_payload)),
        *send_at(350_000, req_bad_func),
        *send_at(420_000, req_write_ro),
        *send_at(490_000, req_bad_val),
        (560_000, "D", 2, 1),  # Open Emergency_Stop
        *send_at(590_000, req_read_fault),
        *send_at(660_000, req_start),
        (730_000, "D", 2, 0),  # Close Emergency_Stop
        *send_at(760_000, req_start),
    ]

    motor_pin, comm_pin, crc_pin, timeout_pin = "B0", "B1", "B2", "B3"
    rows = trace(binary, firmware, 6_000_000, events,
                 motor_pin, comm_pin, crc_pin, timeout_pin, "UART")

    wire = bytes(int(row[2]) for row in rows if row[0] == "UART")
    expected_wire = (
        req_freq
        + req_start
        + _modbus_crc16(bytes((
            0x01, 0x03, 0x0A,
            0x00, 0x01,  # Control_Word = 1
            0x01, 0x5E,  # Freq_Setpoint = 350
            0x01, 0x5E,  # Actual_Freq = 350
            0x01, 0x86,  # Motor_Temp = 390 (39.0 C)
            0x00, 0x00,  # Fault_Status = 0
        )))
        # req_bad_crc produces no response
        + _modbus_crc16(bytes((0x01, 0x84, 0x01)))
        + _modbus_crc16(bytes((0x01, 0x86, 0x02)))
        + _modbus_crc16(bytes((0x01, 0x86, 0x03)))
        + _modbus_crc16(bytes((0x01, 0x03, 0x02, 0x00, 0x01)))  # Fault_Status = 1
        + req_start  # Echoed even while emergency blocks motor
        + req_start  # Rearm after closing emergency
    )
    assert wire == expected_wire, (wire.hex(), expected_wire.hex())

    motor_rises = edges(rows, motor_pin, 1)
    motor_falls = [t for t in edges(rows, motor_pin, 0) if t > 1000]
    assert len(motor_rises) == 2 and len(motor_falls) == 2, (motor_rises, motor_falls)
    assert 130_000 <= motor_rises[0] <= 155_000, motor_rises
    assert 559_000 <= motor_falls[0] <= 565_000, motor_falls
    assert 770_000 <= motor_rises[1] <= 795_000, motor_rises
    assert 5_770_000 <= motor_falls[1] <= 5_800_000, motor_falls

    assert len(edges(rows, comm_pin, 1)) >= 1
    crc_rises = edges(rows, crc_pin, 1)
    crc_falls = [t for t in edges(rows, crc_pin, 0) if t > 1000]
    assert len(crc_rises) == 1 and len(crc_falls) == 1, (crc_rises, crc_falls)
    assert 290_000 <= crc_rises[0] <= 315_000, crc_rises
    assert 360_000 <= crc_falls[0] <= 385_000, crc_falls

    timeout_rises = edges(rows, timeout_pin, 1)
    assert len(timeout_rises) == 1, timeout_rises
    assert 5_770_000 <= timeout_rises[0] <= 5_800_000, timeout_rises
    print("CPP-016 Modbus RTU 0x03/0x06, CRC-16, exceções, emergência e watchdog OK")


def check_reservoir_hysteresis(binary: Path, firmware: Path) -> None:
    events: list[Event] = [
        # Idle inputs (INPUT_PULLUP): NA=1, NC=0 (Stop D3, Emergency D4), level=20% (1000 mV).
        (0, "D", 2, 1), (0, "D", 3, 0), (0, "D", 4, 0),
        (0, "D", 5, 1), (0, "D", 6, 1), (0, "D", 7, 1),
        (0, "B", 0, 0), (0, "B", 1, 1), (0, "B", 2, 1),
        (0, "A", 0, 1000),
        # Press Start_PB -> Filling (inlet B3=1, fill C1=1).
        (20_000, "D", 2, 0), (40_000, "D", 2, 1),
        # Enter band (~51%) -> retains Filling; reach ~80% -> Holding (B3=0, C2=1).
        (60_000, "A", 0, 2500),
        (80_000, "B", 1, 0), (80_000, "A", 0, 3900),
        # Drop back into band (~51%) -> retains Holding; drop to ~20% -> Filling again.
        (100_000, "B", 1, 1), (100_000, "A", 0, 2500),
        (120_000, "A", 0, 1000),
        # High-capacity mode (35/85/92): ~80% still fills; ~87% switches to Holding.
        (140_000, "D", 7, 0), (140_000, "B", 1, 0), (140_000, "A", 0, 3900),
        (160_000, "A", 0, 4250),
        # Overflow (~94% + float B2=0) -> Discarding (B4=1, alarm C3=1, buzzer C4=1).
        (180_000, "B", 2, 0), (180_000, "A", 0, 4600),
        # Silence_PB mutes buzzer while keeping Discard_Valve and Alarm_Light.
        (200_000, "D", 6, 0), (220_000, "D", 6, 1),
        # Out-of-range ADC (5000 mV -> 1023 -> 101%) -> FaultSensor closes B4 and re-enables C4.
        (240_000, "A", 0, 5000),
        # Normalize sensors (~87%), fault stays latched until Reset_PB.
        (260_000, "B", 2, 1), (260_000, "A", 0, 4250),
        (280_000, "D", 5, 0), (300_000, "D", 5, 1),
        # Open Emergency_Stop (D4=1) -> FaultEmergency, then close and reset.
        (320_000, "D", 4, 1),
        (340_000, "D", 4, 0), (360_000, "D", 5, 0), (380_000, "D", 5, 1),
    ]
    inlet, discard, fill_l, ok_l, alarm_l, buzzer = "B3", "B4", "C1", "C2", "C3", "C4"
    rows = trace(binary, firmware, 420_000, events, inlet, discard, fill_l, ok_l, alarm_l, buzzer)

    # Check break-before-make valve interlocking at every pin transition.
    levels = dict.fromkeys((inlet, discard, fill_l, ok_l, alarm_l, buzzer), False)
    for _, _, pin, value in rows:
        levels[pin] = value == "1"
        assert not (levels[inlet] and levels[discard]), levels

    check_times(edges(rows, inlet, 1), [20_000, 120_000])
    check_times([t for t in edges(rows, inlet, 0) if t > 1000], [80_000, 160_000])
    check_times(edges(rows, discard, 1), [180_000])
    check_times([t for t in edges(rows, discard, 0) if t > 1000], [240_000])
    check_times(edges(rows, fill_l, 1), [20_000, 120_000])
    check_times(edges(rows, ok_l, 1), [80_000, 160_000])
    check_times(edges(rows, alarm_l, 1), [180_000, 320_000])
    check_times([t for t in edges(rows, alarm_l, 0) if t > 1000], [280_000, 360_000])
    check_times(edges(rows, buzzer, 1), [180_000, 240_000, 320_000])
    check_times([t for t in edges(rows, buzzer, 0) if t > 1000], [200_000, 280_000, 360_000])
    print("CPP-017 histerese, perfil alta capacidade, silenciamento, falha de sensor e emergência OK")


def _mb_tcp_read_resp(tx_id: int, regs: tuple[int, ...]) -> bytes:
    byte_count = len(regs) * 2
    mbap = tx_id.to_bytes(2, "big") + b"\x00\x00" + (3 + byte_count).to_bytes(2, "big") + b"\x01"
    pdu = bytes((0x03, byte_count)) + b"".join(r.to_bytes(2, "big") for r in regs)
    return mbap + pdu


def _mb_tcp_write_ack(tx_id: int, start_addr: int, qty: int) -> bytes:
    return (
        tx_id.to_bytes(2, "big")
        + b"\x00\x00\x00\x06\x01\x10"
        + start_addr.to_bytes(2, "big")
        + qty.to_bytes(2, "big")
    )


def check_modbus_tcp_cell(binary: Path, firmware: Path) -> None:
    def send_at(start_us: int, frame: bytes) -> list[Event]:
        return [(start_us + i * 1200, "U", 0, b) for i, b in enumerate(frame)]

    events: list[Event] = [
        (0, "D", 2, 0),  # Carrier up
        (0, "D", 3, 0),  # Run switch ON
        (0, "D", 4, 1),  # Reset PB idle
        *send_at(40_000, _mb_tcp_read_resp(99, (0x0001, 500, 1, 1))),   # Stale TxID=99
        *send_at(80_000, _mb_tcp_read_resp(1, (0x0000, 0, 0, 1))),      # Sync OK (TxID=1)
        *send_at(140_000, _mb_tcp_write_ack(2, 0x0000, 3)),             # Write ACK (TxID=2)
        *send_at(340_000, _mb_tcp_read_resp(3, (0x0001, 500, 10, 2))),  # Poll OK (TxID=3)
        # Omit response to TxID=4 -> timeout at ~1.56 s, reconnect at ~3.56 s.
        # Queue a fault-reset while Disconnected: must wait until TxID=5 sync completes.
        (2_000_000, "D", 4, 0), (2_020_000, "D", 4, 1),
        *send_at(3_620_000, _mb_tcp_read_resp(5, (0x0001, 500, 11, 3))), # Re-sync OK (TxID=5)
        *send_at(3_700_000, _mb_tcp_write_ack(6, 0x0000, 3)),            # Post-sync write ACK (TxID=6)
    ]

    run_pin, alarm_pin, sync_pin, fault_pin = "B0", "B1", "B2", "B3"
    rows = trace(binary, firmware, 3_800_000, events,
                 run_pin, alarm_pin, sync_pin, fault_pin, "UART")

    wire = bytes(int(row[2]) for row in rows if row[0] == "UART")
    frames: list[bytes] = []
    pos = 0
    while pos < len(wire):
        assert pos + 6 <= len(wire), (pos, wire.hex())
        mbap_len = int.from_bytes(wire[pos + 4:pos + 6], "big")
        total = 6 + mbap_len
        assert pos + total <= len(wire), (pos, total, wire.hex())
        frames.append(wire[pos:pos + total])
        pos += total

    assert len(frames) == 6, [f.hex() for f in frames]
    # Verify exact sequence of TxIDs and functions: 1:0x03, 2:0x10, 3:0x03, 4:0x03, 5:0x03, 6:0x10
    expected_meta = [
        (1, 0x03, 0x0010, 4),
        (2, 0x10, 0x0000, 3),
        (3, 0x03, 0x0010, 4),
        (4, 0x03, 0x0010, 4),
        (5, 0x03, 0x0010, 4),
        (6, 0x10, 0x0000, 3),
    ]
    for frame, (tx_id, func, addr, qty) in zip(frames, expected_meta):
        assert int.from_bytes(frame[0:2], "big") == tx_id, frame.hex()
        assert frame[2:4] == b"\x00\x00" and frame[6] == 0x01, frame.hex()
        assert frame[7] == func, frame.hex()
        assert int.from_bytes(frame[8:10], "big") == addr, frame.hex()
        assert int.from_bytes(frame[10:12], "big") == qty, frame.hex()

    # Sync_OK (B2) only rises after TxID=1 (not after stale TxID=99), drops on timeout, rises after TxID=5.
    sync_rises = edges(rows, sync_pin, 1)
    sync_falls = [t for t in edges(rows, sync_pin, 0) if t > 1000]
    assert len(sync_rises) == 2 and len(sync_falls) == 1, (sync_rises, sync_falls)
    assert 95_000 <= sync_rises[0] <= 110_000, sync_rises
    assert 1_550_000 <= sync_falls[0] <= 1_585_000, sync_falls
    assert 3_630_000 <= sync_rises[1] <= 3_655_000, sync_rises

    # Link_Loss_Alarm (B1) is inverse of Sync_OK after startup.
    alarm_rises = [t for t in edges(rows, alarm_pin, 1) if t > 1000]
    alarm_falls = [t for t in edges(rows, alarm_pin, 0) if t > 1000]
    assert len(alarm_falls) == 2 and len(alarm_rises) == 1, (alarm_rises, alarm_falls)
    assert 95_000 <= alarm_falls[0] <= 110_000, alarm_falls
    assert 1_550_000 <= alarm_rises[0] <= 1_585_000, alarm_rises
    assert 3_630_000 <= alarm_falls[1] <= 3_655_000, alarm_falls

    run_rises = edges(rows, run_pin, 1)
    run_falls = [t for t in edges(rows, run_pin, 0) if t > 1000]
    assert len(run_rises) == 2 and len(run_falls) == 1, (run_rises, run_falls)
    assert not edges(rows, fault_pin, 1)
    print("CPP-018 Modbus TCP MBAP/TxID, stale frame, timeout, reconexão e sync OK")


def check_elevator_interlock(binary: Path, firmware: Path) -> None:
    def send_at(start_us: int, *values: int) -> list[Event]:
        return [(start_us + i * 1200, "U", 0, b) for i, b in enumerate(values)]

    events: list[Event] = [
        # Initial state: Floor 5, aligned, closed & locked, power & emergency OK, no obstruction.
        (0, "D", 2, 0), (0, "D", 3, 0), (0, "D", 4, 1),
        (0, "D", 5, 0), (0, "D", 6, 0), (0, "D", 7, 1),
        (0, "C", 0, 1), (0, "C", 4, 0),
        *send_at(20_000, 0xC0, 0x06),               # Invalid floor 6 -> Fault_Light
        *send_at(40_000, 0xC0, 0x00),               # Floor 0 without cabin/keys -> rejected
        (60_000, "D", 4, 0), (75_000, "D", 4, 1),   # Reset Fault_Light
        *send_at(90_000, 0xC0, 0x03),               # Valid call Floor 3 -> MovingDown
        *send_at(120_000, 0xF3),                    # Arrived Floor 3 -> DoorOpening
        (140_000, "D", 6, 1), (140_000, "D", 5, 1), (140_000, "D", 7, 0),  # DoorOpen
        # DoorClosing starts at ~1.14 s; trigger obstruction at 1.18 s -> reopen immediately.
        (1_180_000, "D", 7, 1), (1_180_000, "C", 0, 0),
        (1_200_000, "C", 0, 1), (1_200_000, "D", 7, 0),  # Reopened cleanly
        # DoorClosing again at ~2.20 s; close and lock at 2.24 s -> Idle.
        (2_240_000, "D", 7, 1), (2_240_000, "D", 5, 0), (2_240_000, "D", 6, 0),
        *send_at(2_270_000, 0xC7, 0x00),            # Cabin + key1 + key2 -> Floor 0 MovingDown
        (2_300_000, "D", 6, 1),                     # Forced door unlock -> Fault + Forced_Door_Alarm
        (2_320_000, "D", 6, 0),
        (2_340_000, "D", 4, 0), (2_360_000, "D", 4, 1),  # Reset Fault
        (2_390_000, "D", 3, 1),                     # Mains power fail -> PowerLoss + Power_Fail_Light
        (2_420_000, "D", 3, 0),                     # Power restored -> stays latched until Reset_PB
        (2_450_000, "D", 4, 0), (2_470_000, "D", 4, 1),
    ]

    m_up, m_down, brake, d_open, d_close, forced, pfail, fault = (
        "B0", "B1", "B2", "B3", "B4", "C1", "C2", "C3"
    )
    rows = trace(binary, firmware, 2_500_000, events,
                 m_up, m_down, brake, d_open, d_close, forced, pfail, fault)

    levels = dict.fromkeys((m_up, m_down, brake, d_open, d_close, forced, pfail, fault), False)
    for _, _, pin, value in rows:
        levels[pin] = value == "1"
        assert not (levels[m_up] and levels[m_down]), levels
        assert not (levels[d_open] and levels[d_close]), levels
        if levels[m_up] or levels[m_down]:
            assert not levels[brake], levels

    assert not edges(rows, m_up, 1)
    down_rises = edges(rows, m_down, 1)
    down_falls = [t for t in edges(rows, m_down, 0) if t > 1000]
    assert len(down_rises) == 2 and len(down_falls) == 2, (down_rises, down_falls)
    assert 90_000 <= down_rises[0] <= 95_000, down_rises
    assert 120_000 <= down_falls[0] <= 125_000, down_falls
    assert 2_270_000 <= down_rises[1] <= 2_276_000, down_rises
    assert 2_299_000 <= down_falls[1] <= 2_305_000, down_falls

    open_rises = edges(rows, d_open, 1)
    close_rises = edges(rows, d_close, 1)
    assert len(open_rises) == 2 and len(close_rises) == 2, (open_rises, close_rises)
    assert 1_179_000 <= open_rises[1] <= 1_185_000, open_rises  # Reopened on obstruction

    forced_rises = edges(rows, forced, 1)
    forced_falls = [t for t in edges(rows, forced, 0) if t > 1000]
    assert len(forced_rises) == 1 and len(forced_falls) == 1, (forced_rises, forced_falls)
    assert 2_299_000 <= forced_rises[0] <= 2_305_000, forced_rises
    assert 2_339_000 <= forced_falls[0] <= 2_345_000, forced_falls

    pfail_rises = edges(rows, pfail, 1)
    pfail_falls = [t for t in edges(rows, pfail, 0) if t > 1000]
    assert len(pfail_rises) == 1 and len(pfail_falls) == 1, (pfail_rises, pfail_falls)
    assert 2_389_000 <= pfail_rises[0] <= 2_395_000, pfail_rises
    assert 2_449_000 <= pfail_falls[0] <= 2_455_000, pfail_falls

    fault_rises = edges(rows, fault, 1)
    assert len(fault_rises) == 2, fault_rises  # Invalid floor 6, then forced door
    print("CPP-019 FIFO, piso 0 restrito, obstrução, abertura forçada e falha de energia OK")


def check_template_sensor_node(binary: Path, firmware: Path) -> None:
    events: list[Event] = [
        (0, "A", 0, 1200), (0, "A", 1, 2500), (0, "A", 2, 3300),
        (100_000, "A", 0, 2000),  # ~40.9 C -> Temp_Alarm rises
        (220_000, "A", 0, 1700),  # ~34.8 C -> retained by 2 C hysteresis
        (340_000, "A", 0, 1500),  # ~30.7 C -> Temp_Alarm clears
        (460_000, "A", 1, 3800), (460_000, "A", 2, 1000),  # Pres High + Volt Low
        (600_000, "A", 1, 2500), (600_000, "A", 2, 3300),  # Pres & Volt clear
        (720_000, "A", 0, 5000),  # 1023 > 1000 -> 3 samples trigger Any_Fault
        (820_000, "A", 0, 1200),  # Recovers from SensorFault
    ]
    temp_a, pres_a, volt_a, fault_p = "B0", "B1", "B2", "B3"
    rows = trace(binary, firmware, 900_000, events, temp_a, pres_a, volt_a, fault_p)

    temp_rises = edges(rows, temp_a, 1)
    temp_falls = [t for t in edges(rows, temp_a, 0) if t > 1000]
    assert len(temp_rises) == 1 and len(temp_falls) == 1, (temp_rises, temp_falls)
    assert 140_000 <= temp_rises[0] <= 200_000, temp_rises
    assert 350_000 <= temp_falls[0] <= 420_000, temp_falls  # Held through 220..340 ms

    pres_rises = edges(rows, pres_a, 1)
    pres_falls = [t for t in edges(rows, pres_a, 0) if t > 1000]
    assert len(pres_rises) == 1 and len(pres_falls) == 1, (pres_rises, pres_falls)
    assert 500_000 <= pres_rises[0] <= 560_000, pres_rises
    assert 610_000 <= pres_falls[0] <= 690_000, pres_falls

    volt_rises = edges(rows, volt_a, 1)
    volt_falls = [t for t in edges(rows, volt_a, 0) if t > 1000]
    assert len(volt_rises) == 1 and len(volt_falls) == 1, (volt_rises, volt_falls)
    assert 500_000 <= volt_rises[0] <= 560_000, volt_rises
    assert 610_000 <= volt_falls[0] <= 690_000, volt_falls

    fault_rises = edges(rows, fault_p, 1)
    fault_falls = [t for t in edges(rows, fault_p, 0) if t > 1000]
    assert len(fault_rises) == 1 and len(fault_falls) == 1, (fault_rises, fault_falls)
    assert 740_000 <= fault_rises[0] <= 800_000, fault_rises
    assert 820_000 <= fault_falls[0] <= 860_000, fault_falls
    print("CPP-020 templates, literais, histerese e falha por canal OK")


def check_tinyml_inference(binary: Path, firmware: Path) -> None:
    def to_u8_bytes(values: tuple[int, ...]) -> bytes:
        return bytes(v & 0xFF for v in values)

    def send_at(start_us: int, payload: bytes) -> list[Event]:
        return [(start_us + i * 1200, "U", 0, b) for i, b in enumerate(payload)]

    vectors = [
        # (input_i8[8], expected_class, expected_alert, expected_logits_i8[4])
        ((90, 80, 70, 60, 5, 5, 0, 0), 0, 0, (101, -10, -53, -46)),       # GV_NORMAL
        ((40, 35, 30, 25, 100, 95, 15, 10), 1, 1, (-31, 99, -15, -68)),  # GV_ANOMALY_1
        ((35, 30, 20, 15, 30, 35, 110, 105), 2, 1, (-99, -12, 127, -67)),# GV_ANOMALY_2
        ((4, -3, 2, -2, 3, -4, 2, -1), 3, 0, (-8, -12, -11, 42)),        # GV_NOISE
        ((-128,) * 8, 3, 0, (-20, -30, -30, 109)),                       # MIN extreme
        ((127,) * 8, 1, 1, (-30, 73, 54, -128)),                         # MAX extreme
    ]

    events: list[Event] = []
    expected_wire = bytearray()
    for idx, (inp, cls_id, alert, logits) in enumerate(vectors):
        events.extend(send_at(20_000 + idx * 25_000, to_u8_bytes(inp)))
        expected_wire.extend(to_u8_bytes((cls_id, alert, *logits)))

    bit0, bit1, alert_pin = "B0", "B1", "B2"
    rows = trace(binary, firmware, 200_000, events, bit0, bit1, alert_pin, "UART")

    wire = bytes(int(row[2]) for row in rows if row[0] == "UART")
    assert wire == bytes(expected_wire), (wire.hex(), expected_wire.hex())

    # Classes: 0 (00) -> 1 (01) -> 2 (10) -> 3 (11) -> 3 (11) -> 1 (01)
    b0_rises = edges(rows, bit0, 1)
    b0_falls = [t for t in edges(rows, bit0, 0) if t > 1000]
    assert len(b0_rises) == 2 and len(b0_falls) == 1, (b0_rises, b0_falls)
    assert b0_rises[0] < b0_falls[0] < b0_rises[1], (b0_rises, b0_falls)

    b1_rises = edges(rows, bit1, 1)
    b1_falls = [t for t in edges(rows, bit1, 0) if t > 1000]
    assert len(b1_rises) == 1 and len(b1_falls) == 1, (b1_rises, b1_falls)
    assert b0_falls[0] == b1_rises[0] or abs(b0_falls[0] - b1_rises[0]) <= 200, (b0_falls, b1_rises)

    # Alert: 0 -> 1 -> 1 -> 0 -> 0 -> 1
    alert_rises = edges(rows, alert_pin, 1)
    alert_falls = [t for t in edges(rows, alert_pin, 0) if t > 1000]
    assert len(alert_rises) == 2 and len(alert_falls) == 1, (alert_rises, alert_falls)
    assert alert_rises[0] < alert_falls[0] < alert_rises[1], (alert_rises, alert_falls)
    print("CPP-022 TinyML quantizado, Golden Vectors, extremos e GPIO OK")


def check_uart_diag_console(binary: Path, firmware: Path) -> None:
    def send_at(start_us: int, payload: bytes) -> list[Event]:
        return [(start_us + i * 1200, "U", 0, b) for i, b in enumerate(payload)]

    schedule: list[tuple[int, bytes, bytes]] = [
        (20_000, b"HELP\r\n", (
            b"DIAG v1.0\r\n"
            b"\tCMDS: HELP|INFO|RAW|UTF8|ESC|ENC|BIN|SET <mV>|CLR\r\n"
            b"PATH=C:\\diag\\log \"ok\" '1'\r\n"
        )),
        (140_000, b"RAW\n", b"A\\nB|C\\tD|E\\\"F\r\n"),
        (170_000, b"UTF8\r", "café 25°C 10Ω\r\n".encode("utf-8")),
        (200_000, b"ESC\r\n", b"\x1b[0m\a\b\f\v\t?\\\"\'\x1b\r\n"),
        (230_000, b"ENC\n", b"ENC:41,00B0,000003A9,005A\r\n"),
        (270_000, b"BIN\r\n", bytes((0xAA, 0x00, 0xFF, 0x80, 0x00, 0x55))),
        (290_000, b"INFO\n", b"V=3300mV ERR=0 MODE=1 OFF=12\r\n"),
        (330_000, b"SET 4950\r\n", b"OK:V=4950mV\r\n"),
        (365_000, b"INFO\r\n", b"V=4950mV ERR=0 MODE=1 OFF=12\r\n"),
        (405_000, b"NOPE\n", b"ERR:UNKNOWN\r\n"),
        (435_000, b"CLR\r\n", b"OK:CLR\r\n"),
        (460_000, b"\r\n", b"> "),
    ]

    events: list[Event] = []
    expected_wire = bytearray()
    for start_us, cmd, resp in schedule:
        events.extend(send_at(start_us, cmd))
        expected_wire.extend(resp)

    status_pin, err_pin = "B0", "B1"
    rows = trace(binary, firmware, 500_000, events, status_pin, err_pin, "UART")

    wire = bytes(int(row[2]) for row in rows if row[0] == "UART")
    assert wire == bytes(expected_wire), (wire, bytes(expected_wire))

    status_rises = edges(rows, status_pin, 1)
    assert len(status_rises) == 1 and status_rises[0] < 5_000, status_rises
    err_rises = edges(rows, err_pin, 1)
    err_falls = [t for t in edges(rows, err_pin, 0) if t > 1000]
    assert len(err_rises) == 1 and len(err_falls) == 1, (err_rises, err_falls)
    assert 405_000 < err_rises[0] < 425_000, err_rises
    assert 435_000 < err_falls[0] < 455_000, err_falls
    print("CPP-023 escapes, raw, concatenação, codificações, Unicode e terminadores UART OK")


def check_portable_controller(binary: Path, firmware: Path) -> None:
    dir_pin, fault_pin = "B0", "B2"
    rows = trace(binary, firmware, 300_000, [
        (0, "A", 0, 2500),  # ~50% -> 500 permille -> OCR1A = 128
        (0, "D", 2, 0),     # Enable OK (PD2 LOW)
        (0, "D", 3, 1),     # Forward (PD3 HIGH)
        (80_000, "R", OCR1A_LOW, 0),
        (100_000, "D", 3, 0),  # Request reverse while running at 500 permille
        (240_000, "R", OCR1A_LOW, 0),
        (260_000, "D", 2, 1),  # Drop enable -> immediate fault
        (280_000, "R", OCR1A_LOW, 0),
    ], dir_pin, fault_pin)

    # Read OCR1A_LOW snapshots across time in trace rows.
    ocr_reads = [int(row[3]) for row in rows if row[0] == "REG" and int(row[2]) == OCR1A_LOW]
    assert len(ocr_reads) == 3, ocr_reads
    assert ocr_reads[0] in (127, 128), ocr_reads
    assert ocr_reads[1] in (127, 128), ocr_reads
    assert ocr_reads[2] == 0, ocr_reads

    dir_rises = edges(rows, dir_pin, 1)
    assert len(dir_rises) == 1, dir_rises
    assert 135_000 <= dir_rises[0] <= 170_000, dir_rises

    fault_rises = edges(rows, fault_pin, 1)
    assert len(fault_rises) == 1, fault_rises
    assert 259_000 <= fault_rises[0] <= 265_000, fault_rises
    print("CPP-027 rampa, inversão segura, falha imediata e PWM Uno OK")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--simavr-prefix", type=Path, default=Path.home() / ".local")
    parser.add_argument("--arduino-libraries", type=Path)
    args = parser.parse_args()
    prefix = args.simavr_prefix.resolve()
    libraries = args.arduino_libraries.resolve() if args.arduino_libraries else None
    cases = {}
    for case in CASES:
        folder = ORACLES.parent / case
        if case == "CPP-025":
            folder /= "uno"
        source, = folder.glob("*-arduino-*.cpp")
        cases[case] = source
    with TemporaryDirectory(prefix="dendri-cpp-uno-") as directory:
        work = Path(directory)
        binary = work / "simavr-trace"
        subprocess.run([
            "cc", "-std=c17", "-Wall", "-Wextra", "-Werror",
            "-I", prefix / "include", "-L", prefix / "lib",
            f"-Wl,-rpath,{prefix / 'lib'}", ORACLES / "simavr-trace.c",
            "-lsimavr", "-o", binary,
        ], check=True)
        core18 = ORACLES.parent / "CPP-018" / "core"
        cell_modules = tuple(core18 / file for file in (
            "config.hpp", "register_map.hpp", "modbus_tcp.hpp",
            "modbus_tcp.cpp", "cell_controller.hpp", "cell_controller.cpp",
        ))
        core25 = ORACLES.parent / "CPP-025" / "core"
        motion_modules = tuple(core25 / file for file in (
            "controller.cpp", "controller.h", "protocol.cpp", "protocol.h"
        ))
        core27 = ORACLES.parent / "CPP-027" / "core"
        ctrl27_modules = tuple(core27 / file for file in (
            "platform_config.h", "timer_api.hpp", "controller_core.hpp", "controller_core.cpp"
        ))
        case_modules = {
            "CPP-018": cell_modules,
            "CPP-025": motion_modules,
            "CPP-027": ctrl27_modules,
        }
        firmware = {
            case: build_sketch(source, work, libraries,
                               modules=case_modules.get(case, ()))
            for case, source in cases.items()
        }
        blink = cases["CPP-001"]
        alternate = build_sketch(blink, work, libraries, "BLINK_ACTIVE_PROFILE=2")
        build_sketch(blink, work, libraries, "BLINK_ACTIVE_PROFILE=3")
        anode = build_sketch(cases["CPP-006"], work, libraries, "DISPLAY_COMMON_ANODE=1")
        check_blink(binary, firmware["CPP-001"], alternate)
        check_encoder(binary, firmware["CPP-002"])
        check_calibration(binary, firmware["CPP-003"])
        check_timers(binary, firmware["CPP-004"])
        check_debounce(binary, firmware["CPP-005"])
        check_display(binary, firmware["CPP-006"], active_level=0)
        check_display(binary, anode, active_level=1)
        print("CPP-006 ambos os perfis de polaridade e aviso de dígito inválido OK")
        check_traffic_light(binary, firmware["CPP-007"])
        check_spi_matrix(binary, firmware["CPP-008"])
        check_pneumatic_station(binary, firmware["CPP-015"])
        check_modbus_vfd(binary, firmware["CPP-016"])
        check_reservoir_hysteresis(binary, firmware["CPP-017"])
        check_modbus_tcp_cell(binary, firmware["CPP-018"])
        check_elevator_interlock(binary, firmware["CPP-019"])
        check_template_sensor_node(binary, firmware["CPP-020"])
        check_tinyml_inference(binary, firmware["CPP-022"])
        check_uart_diag_console(binary, firmware["CPP-023"])
        check_ultrasound(binary, firmware["CPP-024"])
        check_vision_link(binary, firmware["CPP-025"])
        check_portable_controller(binary, firmware["CPP-027"])


if __name__ == "__main__":
    main()
