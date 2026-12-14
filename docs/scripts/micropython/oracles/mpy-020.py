#!/usr/bin/env python3
"""Deterministic oracle for the MPY-020 hydraulic sensor node."""

from pathlib import Path
import sys

from mpy_shim import SimEnvironment, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-020"
BOARD_SRC = CASE_DIR / "mpy-020-hydraulic-sensor-node.py"
sys.path.insert(0, str(CASE_DIR))
import sensor_node_core as core


def check_filter() -> None:
    window = core.SlidingWindowFilter(4)
    samples = (7, -8, 10, 4, 17, -2, 0, 3, 10)
    expected = []
    for i in range(len(samples)):
        last_four = samples[max(0, i - 3):i + 1]
        expected.append(sum(last_four) // len(last_four))
    assert [window.push(value) for value in samples] == expected

    storage = window._samples
    window.reset()
    assert window._samples is storage
    assert window.push(30) == 30
    assert window.push(31) == 30

    # A different numeric type and window size use the same filter.
    floats = core.SlidingWindowFilter(2)
    assert [floats.push(sample) for sample in (1.5, 2.5, 5.5)] == [1.0, 2.0, 4.0]
    assert isinstance(floats.push(0.0), float)


def check_channel_validation_and_scaling() -> None:
    pressure = core.PressureChannel()
    fault = pressure.sample(-1)
    assert fault.alarm == core.SENSOR_FAULT and fault.scaled is None and fault.filtered is None

    assert pressure.sample(500).alarm == core.LOW_ALARM
    assert pressure.sample(1400).filtered == 950
    assert pressure.sample(1700).filtered == 1200
    fault = pressure.sample(2501)
    assert fault.alarm == core.SENSOR_FAULT and fault.scaled is None and fault.filtered == 1200
    assert pressure.sample(2100).filtered == 1425
    assert pressure.sample(0).filtered == 1300
    pressure.reset()
    assert pressure.sample(2000).alarm == core.HIGH_ALARM

    for channel, raw_max in ((core.TemperatureChannel(), 1200), (core.PressureChannel(), 2500),
                             (core.CurrentChannel(), 2500)):
        assert channel.sample(0).alarm == core.LOW_ALARM
        channel.reset()
        assert channel.sample(raw_max).alarm == core.HIGH_ALARM
        assert channel.sample(raw_max + 1).alarm == core.SENSOR_FAULT

    # Scale each sample in integer arithmetic before inserting it in the ring.
    scaled = core.BaseSensorChannel(core.ChannelConfig("bench", "counts", 3, 2, 1, 10), raw_max=20)
    assert scaled.sample(5).scaled == 7
    reading = scaled.sample(2)
    assert reading.scaled == 3 and reading.filtered == 5 and reading.alarm == core.NORMAL

    temperature = core.TemperatureChannel()
    for _ in range(4):
        assert temperature.sample(450).alarm == core.NORMAL
    spike = temperature.sample(1200)
    assert spike.filtered == 637 and spike.alarm == core.NORMAL
    sustained = temperature.sample(1200)
    assert sustained.filtered == 825 and sustained.alarm == core.HIGH_ALARM


def check_heterogeneous_node() -> None:
    channels = (core.TemperatureChannel(), core.PressureChannel(), core.CurrentChannel())
    node = core.SensorNode(channels)
    ranges = ((150, 750), (500, 2000), (100, 1500))
    trajectories = (0, 0, 2, 4, 5, 5, 5, 5, 3, 2, 0, 0, 0, 0)
    trace = []
    for i in range(len(trajectories)):
        level = trajectories[i]
        readings = node.sample(tuple(low + level * (high - low) // 4 for low, high in ranges))
        window = trajectories[max(0, i - 3):i + 1]
        total = sum(window)
        if total == 0:
            alarm = core.LOW_ALARM
        elif total >= 4 * len(window):
            alarm = core.HIGH_ALARM
        else:
            alarm = core.NORMAL
        for j in range(len(readings)):
            low, high = ranges[j]
            assert readings[j].filtered == low + total * (high - low) // (4 * len(window))
            assert readings[j].alarm == alarm
        if not trace or trace[-1] != alarm:
            trace.append(alarm)
    assert trace == [core.LOW_ALARM, core.NORMAL, core.HIGH_ALARM, core.NORMAL, core.LOW_ALARM]
    assert [reading.unit for reading in readings] == ["d°C", "dbar", "cA"]

    node.reset()
    try:
        node.sample((0, 0))
    except ValueError:
        pass
    else:
        raise AssertionError("A partial set of samples must be rejected")
    readings = node.sample([300, 1000, 800])
    assert [reading.channel for reading in readings] == ["temperature", "pressure", "current"]
    assert [reading.filtered for reading in readings] == [300, 1000, 800]

    # The node accepts another structurally compatible implementation.
    class ProbeChannel:
        def __init__(self):
            self.received = []

        def sample(self, raw):
            self.received.append(raw)
            return core.ChannelReading("probe", raw, raw, raw, "counts", core.NORMAL)

        def reset(self):
            self.received.clear()

    probe: core.SensorChannelProtocol = ProbeChannel()
    mixed = core.SensorNode((core.CurrentChannel(), probe))
    assert [r.filtered for r in mixed.sample((200, 8))] == [200, 8]
    mixed.reset()
    assert not probe.received


def check_pico_profile() -> None:
    sim = SimEnvironment(start_ms=TICKS_MAX - 5)
    mod = sim.load_module(BOARD_SRC, "mpy_020")
    assert mod.loop() is None
    mod.setup()

    adc_pins = (mod.PIN_ADC_TEMPERATURE, mod.PIN_ADC_PRESSURE, mod.PIN_ADC_CURRENT)
    indicators = (mod.PIN_TEMPERATURE_ALARM, mod.PIN_PRESSURE_ALARM, mod.PIN_CURRENT_ALARM,
                  mod.PIN_SENSOR_FAULT)
    assert sim.adc_pins == set(adc_pins)
    assert tuple(sim.get_pin(pin) for pin in indicators) == (0, 0, 0, 0)

    reads = []

    def track_read(read_u16):
        def read():
            reads.append(sim.now_ms)
            return read_u16()
        return read

    for adc in mod._adcs:
        adc.read_u16 = track_read(adc.read_u16)

    def set_samples(raw):
        for i in range(len(adc_pins)):
            sim.set_adc_u16(adc_pins[i], raw[i] << mod.ADC_SHIFT_16_TO_12)

    set_samples((150, 2000, 750))
    assert [r.alarm for r in mod.loop()] == [core.LOW_ALARM, core.HIGH_ALARM, core.NORMAL]
    assert tuple(sim.get_pin(pin) for pin in indicators) == (1, 1, 0, 0)
    assert len(reads) == 3

    set_samples((1201, 1800, 1500))
    sim.advance_ms(mod.SAMPLE_PERIOD_MS - 1)
    assert mod.loop() is None and len(reads) == 3 and sim.now_ms > TICKS_MAX
    sim.advance_ms(1)
    readings = mod.loop()
    assert [r.filtered for r in readings] == [150, 1900, 1125]
    assert [r.alarm for r in readings] == [core.SENSOR_FAULT, core.NORMAL, core.NORMAL]
    assert readings[0].raw == 1201 and readings[0].scaled is None
    assert tuple(sim.get_pin(pin) for pin in indicators) == (0, 0, 0, 1)
    assert len(reads) == 6

    set_samples((300, 2200, 2500))
    sim.advance_ms(mod.SAMPLE_PERIOD_MS * 3)
    assert [r.filtered for r in mod.loop()] == [225, 2000, 1583]
    assert tuple(sim.get_pin(pin) for pin in indicators) == (0, 1, 1, 0)
    assert len(reads) == 9 and mod.loop() is None
    assert sim.sleep_calls == 0


if __name__ == "__main__":
    check_filter()
    check_channel_validation_and_scaling()
    check_heterogeneous_node()
    check_pico_profile()
