"""Run one staged firmware profile with simulated MCU peripherals on MicroPython."""

import sys

from mpy_shim import SimEnvironment, TICKS_MAX


def check_modbus(fixture):
    from modbus_cell.transport import BaseTransport
    from modbus_cell.sync_client import STATE_WAIT_RESPONSE

    class Transport(BaseTransport):
        def connect(self):
            return True

        def send(self, data):
            return data[:2] == b"\x00\x01"

        def is_connected(self):
            return True

    fixture.setup(transport=Transport())
    assert fixture.loop() == STATE_WAIT_RESPONSE


def check_camera(fixture, sim):
    from dual_mcu_core import encode_observation

    pixels = bytearray(b"\xdc" * 144)
    for row in range(6, 12):
        pixels[row * 12 + 5] = 20
        pixels[row * 12 + 6] = 20
    fixture.setup(lambda: (pixels, 12, 12, sim.now_ms & TICKS_MAX))
    expected = encode_observation(0, True, 0)
    sim.uart_write_results[:] = [2, None, 4]
    assert fixture.loop() == 2 and fixture.loop() == 0
    assert fixture.loop() == 4 and bytes(sim.uart_tx_bytes) == expected


def check_irrigation(fixture, sim, asyncio):
    from sht3x_driver import SHT3X_CONVERSION_MS, encode_sht3x_frame

    fixture.setup()
    sim.set_i2c_read(fixture.SHT3X_ADDR, encode_sht3x_frame(220, 500))
    sim.set_adc_u16(fixture.PIN_ADC_SOIL, 2800 << fixture.ADC_SHIFT_16_TO_12)
    sim.set_input_pin(fixture.PIN_TANK_FLOAT, 0)

    async def poll_sleep(ms):
        sim.advance_ms(ms)
        await asyncio.sleep_ms(0)

    async def watchdog_sleep(_ms):
        await asyncio.sleep_ms(0)

    asyncio.run(fixture.run_async(cycles=4, sleep_ms_fn=poll_sleep, wdt_sleep_ms_fn=watchdog_sleep))
    assert len(sim.i2c_reads) == 4 and len(sim.i2c_transfers) == 4
    for read, write in zip(sim.i2c_reads, sim.i2c_transfers):
        assert read[0] - write[0] >= SHT3X_CONVERSION_MS
    assert sim.get_pin(fixture.PIN_VALVE) and sim.wdt_feeds
    assert fixture.loop() is not None
    sim.advance_ms(2 * fixture.get_node().update_interval_ms)
    feeds = len(sim.wdt_feeds)
    fixture.get_node().feed_watchdog()
    assert not sim.get_pin(fixture.PIN_VALVE) and len(sim.wdt_feeds) == feeds

    fixture.step_once()
    assert sim.get_pin(fixture.PIN_VALVE)

    async def failing_sleep(_ms):
        raise OSError("Sensor polling interrupted")

    try:
        asyncio.run(fixture.run_async(cycles=1, sleep_ms_fn=failing_sleep, wdt_sleep_ms_fn=watchdog_sleep))
    except OSError:
        assert not sim.get_pin(fixture.PIN_VALVE)
    else:
        raise AssertionError("A poll error must close the valve and reach the caller")


def check_portability(fixture, sim, target):
    fixture.setup(target=target)
    profile = fixture.get_profile()
    assert profile.name == target and sim.timer_configs == [(0 if target == "esp32" else -1, 1, 10)]
    sim.set_adc_raw(profile.pin_adc, profile.adc_max)
    sim.set_adc_u16(profile.pin_adc, profile.adc_max << profile.adc_shift_from_u16)
    sim.set_input_pin(profile.pin_enable, 0)
    for _ in range(5):
        sim.advance_ms(10)
        result = fixture.loop()
    assert result[:3] == (True, 500, {"uno": 128, "esp32": 512, "pico": 2048}[target])
    sim.set_input_pin(profile.pin_reverse, 0)
    for _ in range(5):
        sim.advance_ms(10)
        result = fixture.loop()
    assert result[1] == 0 and result[4] and sim.get_pwm_duty(profile.pin_pwm) == 0
    fixture.deinit()
    assert fixture.loop()[0] is False and profile.pin_pwm in sim.pwm_deinit


def main():
    case = sys.argv[1]
    target = sys.argv[2]
    asyncio = None
    if case == "MPY-026":
        import asyncio

    sim = SimEnvironment(TICKS_MAX - 25)
    for name, module in sim.make_modules(lambda name: __import__("native_" + name)).items():
        if name != "micropython":
            sys.modules[name] = module

    import fixture

    if case == "MPY-018":
        check_modbus(fixture)
    elif case == "MPY-025" and target == "camera":
        check_camera(fixture, sim)
    elif case == "MPY-026":
        check_irrigation(fixture, sim, asyncio)
    elif case == "MPY-027":
        check_portability(fixture, sim, target)
    else:
        if case == "MPY-021":
            fixture.setup(port=0, host="127.0.0.1")
        else:
            fixture.setup()
        for delta in (1, 21, 100, 1000):
            sim.advance_ms(delta)
            fixture.loop()


if __name__ == "__main__":
    main()
