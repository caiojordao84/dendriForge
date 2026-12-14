# MPY-026: Asynchronous irrigation and telemetry node for Raspberry Pi Pico.
# Runs uasyncio polling + WDT feeding tasks over external SHT3x I2C sensor adapter,
# soil capacitive ADC, and tank float switch.

try:
    import uasyncio as asyncio
except ImportError:  # Host CPython fallback
    import asyncio

from machine import ADC, I2C, Pin, WDT
from micropython import const
import time

from async_irrigation_core import (
    AsyncIrrigationNode,
    WDT_TIMEOUT_MS,
)
from sht3x_driver import (
    SHT3X_CMD_MEAS_HIGH,
    SHT3X_CONVERSION_MS,
    SHT3X_DEFAULT_ADDR,
    Sht3xDriver,
)

# Pico GPIO and I2C assignment
I2C_ID = const(0)
I2C_FREQ_HZ = const(400_000)
PIN_I2C_SDA = const(4)
PIN_I2C_SCL = const(5)
SHT3X_ADDR = const(0x44)

PIN_ADC_SOIL = const(26)
ADC_SHIFT_16_TO_12 = const(4)
PIN_TANK_FLOAT = const(14)
PIN_VALVE = const(15)
PIN_ALARM_LED = const(16)

assert SHT3X_ADDR == SHT3X_DEFAULT_ADDR

_hw = {
    "transport": None,
    "driver": None,
    "last_start_ms": None,
    "adc_soil": None,
    "tank_float": None,
    "valve": None,
    "alarm_led": None,
    "wdt": None,
    "node": None,
}


class PicoI2cSht3xTransport:
    """Adapter connecting Sht3xDriver to MicroPython machine.I2C."""

    def __init__(self, i2c_bus) -> None:
        self._i2c = i2c_bus

    def start_measurement(self, addr: int) -> bool:
        try:
            return self._i2c.writeto(addr, SHT3X_CMD_MEAS_HIGH) == len(SHT3X_CMD_MEAS_HIGH)
        except OSError:
            return False

    def read_frame(self, addr: int, length: int):
        try:
            return self._i2c.readfrom(addr, length)
        except OSError:
            return None


def _default_sleep_ms(ms: int):
    if hasattr(asyncio, "sleep_ms"):
        return asyncio.sleep_ms(ms)

    async def _cpython_sleep():
        await asyncio.sleep(ms / 1000.0)

    return _cpython_sleep()


def _read_sample(started: bool) -> tuple:
    temp_dc, hum_dp, env_ok = _hw["driver"].read() if started else (0, 0, False)
    soil_raw = _hw["adc_soil"].read_u16() >> ADC_SHIFT_16_TO_12
    tank_ok = _hw["tank_float"].value() == 0
    return (temp_dc, hum_dp, env_ok, soil_raw, tank_ok)


def _start_measurement() -> bool:
    _hw["last_start_ms"] = time.ticks_ms()
    return _hw["transport"].start_measurement(SHT3X_ADDR)


def _sample_once() -> tuple:
    started = _start_measurement()
    if started:
        time.sleep_ms(SHT3X_CONVERSION_MS)
    return _read_sample(started)


async def _sample_async(sleep_ms_fn) -> tuple:
    started = _start_measurement()
    if started:
        await sleep_ms_fn(SHT3X_CONVERSION_MS)
    return _read_sample(started)


def _apply_actuators(valve_open: bool, alarm_active: bool) -> None:
    _hw["valve"].value(1 if valve_open else 0)
    _hw["alarm_led"].value(1 if alarm_active else 0)


def _feed_wdt() -> None:
    if _hw["wdt"] is not None:
        _hw["wdt"].feed()


def get_node():
    return _hw["node"]


def setup(enable_wdt: bool = True) -> None:
    """Configure I2C SHT3x, soil ADC, float switch, actuators, and hardware WDT."""
    _hw["valve"] = Pin(PIN_VALVE, Pin.OUT, value=0)
    _hw["alarm_led"] = Pin(PIN_ALARM_LED, Pin.OUT, value=0)
    _hw["node"] = None
    i2c = I2C(I2C_ID, scl=Pin(PIN_I2C_SCL), sda=Pin(PIN_I2C_SDA), freq=I2C_FREQ_HZ)
    _hw["adc_soil"] = ADC(Pin(PIN_ADC_SOIL))
    _hw["tank_float"] = Pin(PIN_TANK_FLOAT, Pin.IN, Pin.PULL_UP)
    _hw["wdt"] = WDT(timeout=WDT_TIMEOUT_MS) if enable_wdt else None

    transport = PicoI2cSht3xTransport(i2c)
    _hw["transport"] = transport
    _hw["driver"] = Sht3xDriver(transport, SHT3X_ADDR)
    _hw["last_start_ms"] = None
    _hw["node"] = AsyncIrrigationNode(
        sample_fn=_sample_once,
        actuator_fn=_apply_actuators,
        clock_ms_fn=time.ticks_ms,
        ticks_diff_fn=time.ticks_diff,
        wdt_feed_fn=_feed_wdt,
    )


def step_once() -> tuple:
    """Execute a synchronous update and feed the watchdog after applying outputs."""
    node = _hw["node"]
    if node is None:
        return (False, False, None)
    result = node.update_once()
    node.feed_watchdog()
    return result


def loop():
    """Run one synchronous update when the sample interval has elapsed."""
    node = _hw["node"]
    if node is None:
        return None
    last_ms = _hw["last_start_ms"]
    if last_ms is not None and time.ticks_diff(time.ticks_ms(), last_ms) < node.update_interval_ms:
        return None
    return step_once()


async def run_async(cycles=None, sleep_ms_fn=None, wdt_sleep_ms_fn=None) -> None:
    """Run concurrent sensor polling and watchdog tasks via uasyncio/asyncio."""
    node = _hw["node"]
    if node is None:
        return
    sleep_fn = _default_sleep_ms if sleep_ms_fn is None else sleep_ms_fn
    await node.run_cycles(cycles, sleep_fn, wdt_sleep_ms_fn, lambda: _sample_async(sleep_fn))
