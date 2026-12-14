#!/usr/bin/env python3
"""Deterministic MicroPython host simulation shim (micropython, machine, time)."""

import sys

if sys.implementation.name != "micropython":
    import importlib.util
    from pathlib import Path
    import types


TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALFPERIOD = 1 << 29


class SimPin:
    IN = 0
    OUT = 1
    PULL_UP = 2
    PULL_DOWN = 3
    IRQ_RISING = 1
    IRQ_FALLING = 2
    IRQ_CHANGE = 3

    def __init__(self, sim: "SimEnvironment", pin_id: int, mode: int = IN, pull=None, value=None):
        self._sim = sim
        self.pin_id = int(pin_id)
        self.mode = mode
        self.pull = pull
        sim._pin_modes[self.pin_id] = mode
        if value is not None:
            lvl = 1 if value else 0
            sim._pin_levels[self.pin_id] = lvl
            sim.pin_events.append((sim.now_ms, self.pin_id, lvl))
        elif self.pin_id not in sim._pin_levels:
            sim._pin_levels[self.pin_id] = 1 if pull == self.PULL_UP else 0

    def value(self, v=None):
        if v is None:
            return self._sim._pin_levels.get(self.pin_id, 0)
        lvl = 1 if v else 0
        self._sim._pin_levels[self.pin_id] = lvl
        self._sim.pin_events.append((self._sim.now_ms, self.pin_id, lvl))
        return None

    def on(self):
        self.value(1)

    def off(self):
        self.value(0)

    def irq(self, trigger=IRQ_RISING, handler=None, *, hard=False):
        self._sim._irqs[self.pin_id] = (self, int(trigger), handler)
        if hard and handler is not None:
            self._sim.hard_irq_pins.add(self.pin_id)
        else:
            self._sim.hard_irq_pins.discard(self.pin_id)


class SimUART:
    def __init__(self, sim: "SimEnvironment", uart_id: int, baudrate: int = 115200, **kwargs):
        self._sim = sim
        sim.uart_settings = (uart_id, baudrate, kwargs)

    def any(self) -> int:
        return len(self._sim._uart_rx)

    def readinto(self, buf, nbytes=None):
        if not self._sim._uart_rx:
            return None
        cap = len(buf) if nbytes is None else min(len(buf), int(nbytes))
        count = min(cap, len(self._sim._uart_rx))
        if count <= 0:
            return 0
        buf[:count] = self._sim._uart_rx[:count]
        self._sim._uart_rx = self._sim._uart_rx[count:]
        return count

    def write(self, data: bytes | bytearray | memoryview) -> int | None:
        raw = bytes(data)
        outcomes = self._sim.uart_write_results
        count = outcomes.pop(0) if outcomes else len(raw)
        if count:
            assert 0 < count <= len(raw)
            self._sim.uart_tx_frames.append(raw[:count])
            self._sim.uart_tx_bytes.extend(raw[:count])
        return count


class SimADC:
    ATTN_0DB = 0
    ATTN_2_5DB = 1
    ATTN_6DB = 2
    ATTN_11DB = 3
    WIDTH_9BIT = 0
    WIDTH_10BIT = 1
    WIDTH_11BIT = 2
    WIDTH_12BIT = 3

    def __init__(self, sim: "SimEnvironment", pin):
        self._sim = sim
        self.pin_id = pin.pin_id if isinstance(pin, SimPin) else int(pin)
        sim.adc_pins.add(self.pin_id)

    def atten(self, value: int) -> None:
        self._sim.adc_atten[self.pin_id] = int(value)

    def width(self, value: int) -> None:
        self._sim.adc_width[self.pin_id] = int(value)

    def read_u16(self) -> int:
        val = self._sim._adc_u16.get(self.pin_id, 0)
        return max(0, min(65535, int(val)))

    def read(self) -> int:
        val = self._sim._adc_raw12.get(self.pin_id, 0)
        return max(0, min(4095, int(val)))


class SimPWM:
    def __init__(self, sim: "SimEnvironment", pin, freq=None, duty_u16=None):
        self._sim = sim
        self.pin_id = pin.pin_id if isinstance(pin, SimPin) else int(pin)
        sim.pwm_deinit.discard(self.pin_id)
        if freq is not None:
            self.freq(freq)
        if duty_u16 is not None:
            self.duty_u16(duty_u16)

    def freq(self, value=None):
        if value is None:
            return self._sim._pwm_freq.get(self.pin_id, 0)
        self._sim._pwm_freq[self.pin_id] = int(value)
        return None

    def duty_u16(self, value=None):
        if value is None:
            return self._sim._pwm_duty.get(self.pin_id, 0)
        duty = int(value)
        assert 0 <= duty <= 65535, duty
        self._sim._pwm_duty[self.pin_id] = duty
        self._sim.pwm_events.append((self._sim.now_ms, self.pin_id, duty))
        return None

    def deinit(self) -> None:
        self._sim.pwm_deinit.add(self.pin_id)


class SimSPI:
    MSB = 0
    LSB = 1

    def __init__(
        self,
        sim: "SimEnvironment",
        spi_id: int,
        baudrate: int = 1_000_000,
        polarity: int = 0,
        phase: int = 0,
        bits: int = 8,
        firstbit: int = MSB,
        **kwargs,
    ):
        self._sim = sim
        sim.spi_config = (
            int(spi_id),
            int(baudrate),
            int(polarity),
            int(phase),
            int(bits),
            int(firstbit),
            kwargs,
        )

    def write(self, buf: bytes | bytearray | memoryview) -> None:
        self._sim.spi_transfers.append(
            (self._sim.now_ms, bytes(buf), dict(self._sim._pin_levels))
        )


class SimI2C:
    def __init__(self, sim: "SimEnvironment", i2c_id: int, *, scl=None, sda=None, freq: int = 400_000, **kwargs):
        self._sim = sim
        scl_id = scl.pin_id if isinstance(scl, SimPin) else (int(scl) if scl is not None else None)
        sda_id = sda.pin_id if isinstance(sda, SimPin) else (int(sda) if sda is not None else None)
        sim.i2c_config = (int(i2c_id), int(freq), scl_id, sda_id, kwargs)

    def writeto(self, addr: int, buf: bytes | bytearray | memoryview, stop: bool = True) -> int:
        raw = bytes(buf)
        self._sim.i2c_transfers.append((self._sim.now_ms, int(addr), raw, bool(stop)))
        return len(raw)

    def writeto_mem(self, addr: int, memaddr: int, buf: bytes | bytearray | memoryview, *, addrsize: int = 8) -> None:
        raw = bytes((int(memaddr) & 0xFF,)) + bytes(buf)
        self._sim.i2c_transfers.append((self._sim.now_ms, int(addr), raw, True))

    def readfrom(self, addr: int, nbytes: int, stop: bool = True) -> bytes:
        address = int(addr)
        queue = self._sim._i2c_rx_queues.get(address)
        if queue:
            raw = queue.pop(0)
        elif address in self._sim._i2c_rx_default:
            raw = self._sim._i2c_rx_default[address]
        else:
            raw = None
        if raw is None:
            raise OSError("I2C NACK")
        out = bytes(raw[: int(nbytes)])
        self._sim.i2c_reads.append((self._sim.now_ms, address, out, bool(stop)))
        return out

    def scan(self) -> list[int]:
        return list(self._sim.i2c_devices)


class SimWDT:
    def __init__(self, sim: "SimEnvironment", wdt_id: int = 0, timeout: int = 5000) -> None:
        self._sim = sim
        sim.wdt_id = int(wdt_id)
        sim.wdt_timeout_ms = int(timeout)

    def feed(self) -> None:
        self._sim.wdt_feeds.append(self._sim.now_ms)


class SimTimer:
    ONE_SHOT = 0
    PERIODIC = 1

    def __init__(self, sim: "SimEnvironment", timer_id: int = -1, **kwargs) -> None:
        self._sim = sim
        self.timer_id = int(timer_id)
        self.mode = self.PERIODIC
        self.period_ms = 0
        self.callback = None
        self.active = False
        self.next_fire_ms = 0
        sim._timers.append(self)
        if kwargs:
            self.init(**kwargs)

    def init(self, *, mode: int = PERIODIC, period: int = -1, freq: int = -1, callback=None) -> None:
        if period > 0:
            period_ms = int(period)
        elif freq > 0:
            period_ms = max(1, 1000 // int(freq))
        else:
            period_ms = 1
        self.mode = int(mode)
        self.period_ms = period_ms
        self.callback = callback
        self.active = True
        self.next_fire_ms = self._sim.now_ms + period_ms
        self._sim.timer_configs.append((self.timer_id, self.mode, period_ms))

    def deinit(self) -> None:
        self.active = False


class SimRTC:
    def __init__(self, sim: "SimEnvironment"):
        self._sim = sim

    def datetime(self, dt=None):
        if dt is None:
            return self._sim._rtc_datetime
        self._sim._rtc_datetime = tuple(int(x) for x in dt)
        return None


class SimEnvironment:
    def __init__(self, start_ms: int = 0) -> None:
        self.now_ms = int(start_ms)
        self.now_us = int(start_ms) * 1000
        self.sleep_calls = 0
        self._pin_modes: dict[int, int] = {}
        self._pin_levels: dict[int, int] = {}
        self._irqs: dict[int, tuple[SimPin, int, object]] = {}
        self.hard_irq_pins: set[int] = set()
        self.pin_events: list[tuple[int, int, int]] = []
        self.uart_settings = None
        self.uart_write_results: list[int | None] = []
        self.uart_tx_frames: list[bytes] = []
        self.uart_tx_bytes = bytearray()
        self._uart_rx = bytearray()
        self.adc_pins: set[int] = set()
        self.adc_atten: dict[int, int] = {}
        self.adc_width: dict[int, int] = {}
        self._adc_u16: dict[int, int] = {}
        self._adc_raw12: dict[int, int] = {}
        self._pwm_freq: dict[int, int] = {}
        self._pwm_duty: dict[int, int] = {}
        self.pwm_events: list[tuple[int, int, int]] = []
        self.pwm_deinit: set[int] = set()
        self.spi_config = None
        self.spi_transfers: list[tuple[int, bytes, dict[int, int]]] = []
        self.i2c_config = None
        self.i2c_transfers: list[tuple[int, int, bytes, bool]] = []
        self.i2c_devices: list[int] = []
        self._rtc_datetime: tuple[int, ...] = (2026, 1, 1, 3, 0, 0, 0, 0)
        self.deepsleep_calls = 0
        self.deepsleep_args: list = []
        self.sleep_ms_calls = 0
        self.sleep_us_log: list[int] = []
        self._pulse_default: dict[int, int] = {}
        self._pulse_queues: dict[int, list[int]] = {}
        self.time_pulse_events: list[tuple[int, int, int, int, int]] = []
        self.i2c_reads: list[tuple[int, int, bytes, bool]] = []
        self._i2c_rx_default: dict[int, object] = {}
        self._i2c_rx_queues: dict[int, list[object]] = {}
        self.wdt_id = None
        self.wdt_timeout_ms = None
        self.wdt_feeds: list[int] = []
        self._timers: list[SimTimer] = []
        self.timer_configs: list[tuple[int, int, int]] = []
        self.timer_fires = 0

    def advance_ms(self, delta_ms: int) -> None:
        target_ms = self.now_ms + int(delta_ms)
        while True:
            due = [t for t in self._timers if t.active and t.next_fire_ms <= target_ms]
            if not due:
                break
            due.sort(key=lambda t: t.next_fire_ms)
            nxt = due[0]
            self.now_ms = nxt.next_fire_ms
            self.now_us = self.now_ms * 1000
            self.timer_fires += 1
            if nxt.mode == SimTimer.PERIODIC:
                nxt.next_fire_ms += nxt.period_ms
            else:
                nxt.active = False
            if nxt.callback is not None:
                nxt.callback(nxt)
        self.now_ms = target_ms
        self.now_us = target_ms * 1000

    def set_input_pin(self, pin_id: int, level: int) -> None:
        pid = int(pin_id)
        prev = self._pin_levels.get(pid, 1 if self._pin_modes.get(pid) == SimPin.IN else 0)
        nxt = 1 if level else 0
        self._pin_levels[pid] = nxt
        if nxt != prev and pid in self._irqs:
            pin_obj, trigger, handler = self._irqs[pid]
            if handler is not None and (
                (nxt == 1 and (trigger & SimPin.IRQ_RISING))
                or (nxt == 0 and (trigger & SimPin.IRQ_FALLING))
            ):
                handler(pin_obj)

    def get_pin(self, pin_id: int) -> int:
        return self._pin_levels[int(pin_id)]

    def get_pin_mode(self, pin_id: int) -> int:
        return self._pin_modes[int(pin_id)]

    def set_pulse_us(self, pin_id: int, value_us: int) -> None:
        self._pulse_default[int(pin_id)] = int(value_us)

    def queue_pulse_us(self, pin_id: int, values_us) -> None:
        self._pulse_queues.setdefault(int(pin_id), []).extend(int(v) for v in values_us)

    def set_i2c_read(self, addr: int, frame) -> None:
        self._i2c_rx_default[int(addr)] = None if frame is None else bytes(frame)

    def queue_i2c_reads(self, addr: int, frames) -> None:
        q = self._i2c_rx_queues.setdefault(int(addr), [])
        for frame in frames:
            q.append(None if frame is None else bytes(frame))

    def feed_uart_rx(self, data: bytes | bytearray | memoryview) -> None:
        self._uart_rx.extend(bytes(data))

    def set_adc_u16(self, pin_id: int, value: int) -> None:
        self._adc_u16[int(pin_id)] = int(value)

    def set_adc_raw(self, pin_id: int, value: int) -> None:
        self._adc_raw12[int(pin_id)] = int(value)

    def get_pwm_duty(self, pin_id: int) -> int:
        return self._pwm_duty[int(pin_id)]

    def get_pwm_freq(self, pin_id: int) -> int:
        return self._pwm_freq[int(pin_id)]

    def set_rtc_datetime(
        self,
        year: int,
        month: int,
        day: int,
        hour: int,
        minute: int,
        second: int = 0,
        weekday: int = 0,
        subseconds: int = 0,
    ) -> None:
        self._rtc_datetime = (
            int(year),
            int(month),
            int(day),
            int(weekday),
            int(hour),
            int(minute),
            int(second),
            int(subseconds),
        )

    def make_modules(self, module_factory=None):
        sim = self
        if module_factory is None:
            module_factory = types.ModuleType

        mod_mpy = module_factory("micropython")
        mod_mpy.const = lambda x: x

        mod_machine = module_factory("machine")

        class BoundPin(SimPin):
            def __init__(self, pin_id, mode=SimPin.IN, pull=None, value=None):
                super().__init__(sim, pin_id, mode=mode, pull=pull, value=value)

        class BoundUART(SimUART):
            def __init__(self, uart_id, baudrate=115200, **kwargs):
                super().__init__(sim, uart_id, baudrate=baudrate, **kwargs)

        class BoundADC(SimADC):
            def __init__(self, pin):
                super().__init__(sim, pin)

        class BoundPWM(SimPWM):
            def __init__(self, pin, freq=None, duty_u16=None):
                super().__init__(sim, pin, freq=freq, duty_u16=duty_u16)

        class BoundSPI(SimSPI):
            def __init__(
                self,
                spi_id,
                baudrate=1_000_000,
                polarity=0,
                phase=0,
                bits=8,
                firstbit=SimSPI.MSB,
                **kwargs,
            ):
                super().__init__(
                    sim,
                    spi_id,
                    baudrate=baudrate,
                    polarity=polarity,
                    phase=phase,
                    bits=bits,
                    firstbit=firstbit,
                    **kwargs,
                )

        class BoundI2C(SimI2C):
            def __init__(self, i2c_id, *, scl=None, sda=None, freq=400_000, **kwargs):
                super().__init__(sim, i2c_id, scl=scl, sda=sda, freq=freq, **kwargs)

        class BoundRTC(SimRTC):
            def __init__(self):
                super().__init__(sim)

        class BoundWDT(SimWDT):
            def __init__(self, id=0, timeout=5000):
                super().__init__(sim, wdt_id=id, timeout=timeout)

        class BoundTimer(SimTimer):
            def __init__(self, timer_id=-1, **kwargs):
                super().__init__(sim, timer_id=timer_id, **kwargs)

        mod_machine.Pin = BoundPin
        mod_machine.UART = BoundUART
        mod_machine.ADC = BoundADC
        mod_machine.PWM = BoundPWM
        mod_machine.SPI = BoundSPI
        mod_machine.I2C = BoundI2C
        mod_machine.RTC = BoundRTC
        mod_machine.WDT = BoundWDT
        mod_machine.Timer = BoundTimer
        mod_machine.disable_irq = lambda: 0
        mod_machine.enable_irq = lambda _state: None

        def _sim_deepsleep(*args) -> None:
            sim.deepsleep_calls += 1
            sim.deepsleep_args.append(args)

        mod_machine.deepsleep = _sim_deepsleep

        def _sim_time_pulse_us(pin, pulse_level: int, timeout_us: int = 1_000_000) -> int:
            pid = pin.pin_id if isinstance(pin, SimPin) else int(pin)
            queue = sim._pulse_queues.get(pid)
            res = queue.pop(0) if queue else sim._pulse_default.get(pid, -2)
            sim.time_pulse_events.append((sim.now_ms, pid, int(pulse_level), int(timeout_us), int(res)))
            return int(res)

        mod_machine.time_pulse_us = _sim_time_pulse_us

        mod_time = module_factory("time")
        mod_time.ticks_ms = lambda: sim.now_ms & TICKS_MAX
        mod_time.ticks_us = lambda: sim.now_us & TICKS_MAX
        mod_time.ticks_diff = (
            lambda end, start: ((int(end) - int(start) + TICKS_HALFPERIOD) & TICKS_MAX)
            - TICKS_HALFPERIOD
        )
        mod_time.ticks_add = lambda base, delta: (int(base) + int(delta)) & TICKS_MAX

        def _blocked_sleep(_val):
            sim.sleep_calls += 1
            sim.sleep_ms_calls += 1

        def _blocked_sleep_us(val):
            sim.sleep_calls += 1
            sim.sleep_us_log.append(int(val))

        mod_time.sleep = _blocked_sleep
        mod_time.sleep_ms = _blocked_sleep
        mod_time.sleep_us = _blocked_sleep_us

        return {
            "micropython": mod_mpy,
            "machine": mod_machine,
            "time": mod_time,
        }

    def load_module(self, path: Path, module_name: str):
        fakes = self.make_modules()
        saved = {name: sys.modules.get(name) for name in fakes}
        sys.path.insert(0, str(path.parent))
        try:
            sys.modules.update(fakes)
            spec = importlib.util.spec_from_file_location(module_name, str(path))
            assert spec is not None and spec.loader is not None, path
            mod = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(mod)
            return mod
        finally:
            sys.path.pop(0)
            for name, prev in saved.items():
                if prev is None:
                    sys.modules.pop(name, None)
                else:
                    sys.modules[name] = prev
