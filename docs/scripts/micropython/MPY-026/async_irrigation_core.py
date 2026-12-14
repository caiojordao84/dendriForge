# Pure asynchronous telemetry and irrigation node for MPY-026 (MCU-agnostic).
# Uses uasyncio (fallback asyncio) tasks, deduplicated entity/alarm callbacks,
# moisture/frost hysteresis, sensor fault debouncing, and 30-second runtime watchdog.

try:
    import uasyncio as asyncio
except ImportError:  # Host CPython fallback
    import asyncio

TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALFPERIOD = 1 << 29

DEFAULT_UPDATE_INTERVAL_MS = 1000
WDT_FEED_PERIOD_MS = 1000
WDT_TIMEOUT_MS = 8000

SOIL_DRY_THRESHOLD_PCT = 30
SOIL_WET_THRESHOLD_PCT = 55
FROST_LOCKOUT_ON_DC = 40   # 4.0 C
FROST_LOCKOUT_OFF_DC = 60  # 6.0 C
MAX_CONTINUOUS_RUN_MS = 30_000
SENSOR_FAULT_DEBOUNCE = 2

SOIL_ADC_DRY = 3200
SOIL_ADC_WET = 1200
SOIL_ADC_MIN_VALID = 100
SOIL_ADC_MAX_VALID = 4000

ALARM_SENSOR_FAULT = 0
ALARM_TANK_LOW = 1
ALARM_FROST_LOCKOUT = 2
ALARM_MAX_RUNTIME = 3


def ticks_diff_30(end: int, start: int) -> int:
    """Compute modular difference in MicroPython's 30-bit tick ring."""
    return ((end - start + TICKS_HALFPERIOD) & TICKS_MAX) - TICKS_HALFPERIOD


def calibrate_soil_pct(raw_adc: int):
    """Map raw 12-bit soil ADC counts (3200=0% .. 1200=100%) or None if out of range."""
    if (raw_adc < SOIL_ADC_MIN_VALID) or (raw_adc > SOIL_ADC_MAX_VALID):
        return None
    if raw_adc >= SOIL_ADC_DRY:
        return 0
    if raw_adc <= SOIL_ADC_WET:
        return 100
    span_counts = SOIL_ADC_DRY - SOIL_ADC_WET
    return ((SOIL_ADC_DRY - raw_adc) * 100 + (span_counts // 2)) // span_counts


class CallbackRegistry:
    def __init__(self) -> None:
        self._callbacks = []

    def add(self, callback) -> None:
        self._callbacks.append(callback)

    def call(self, *args) -> None:
        for cb in self._callbacks:
            cb(*args)


class Entity:
    """Observable telemetry/binary entity firing callbacks only on value transitions."""

    def __init__(self, name: str, initial=None) -> None:
        self.name = name
        self.value = initial
        self.has_value = initial is not None
        self.callbacks = CallbackRegistry()

    def publish(self, new_value) -> None:
        if (not self.has_value) or (new_value != self.value):
            self.value = new_value
            self.has_value = True
            self.callbacks.call(new_value)


class AsyncIrrigationNode:
    def __init__(
        self,
        sample_fn,
        actuator_fn,
        clock_ms_fn,
        ticks_diff_fn=ticks_diff_30,
        wdt_feed_fn=None,
        update_interval_ms: int = DEFAULT_UPDATE_INTERVAL_MS,
    ) -> None:
        self._sample_fn = sample_fn
        self._actuator_fn = actuator_fn
        self._clock_ms_fn = clock_ms_fn
        self._ticks_diff = ticks_diff_fn
        self._wdt_feed_fn = wdt_feed_fn
        self.update_interval_ms = update_interval_ms

        self.auto_mode = True
        self.valve_open = False
        self.valve_on_since_ms = None
        self.consecutive_sensor_errors = 0
        self.last_update_ms = None
        self._sample_usable = False

        self.sensor_fault_active = False
        self.tank_low_active = False
        self.frost_lockout_active = False
        self.max_runtime_latched = False

        # Observable entities
        self.soil_moisture = Entity("soil_moisture")
        self.air_temp_dc = Entity("air_temp_dc")
        self.air_humidity_dp = Entity("air_humidity_dp")
        self.valve_entity = Entity("valve", False)

        self.sensor_fault_entity = Entity("sensor_fault", False)
        self.tank_low_entity = Entity("tank_low", False)
        self.frost_lockout_entity = Entity("frost_lockout", False)
        self.max_runtime_entity = Entity("max_runtime", False)

        self.alarm_callbacks = CallbackRegistry()

    def any_alarm_active(self) -> bool:
        return (
            self.sensor_fault_active
            or self.tank_low_active
            or self.frost_lockout_active
            or self.max_runtime_latched
        )

    def _set_alarm(self, code: int, entity: Entity, current_flag: bool, next_flag: bool) -> bool:
        if next_flag != current_flag:
            entity.publish(next_flag)
            self.alarm_callbacks.call(code, next_flag)
        return next_flag

    def _apply_valve(self, next_open: bool, now_ms: int) -> None:
        if next_open and (not self.valve_open):
            self.valve_on_since_ms = now_ms
        elif not next_open:
            self.valve_on_since_ms = None

        self.valve_open = bool(next_open)
        self._actuator_fn(self.valve_open, self.any_alarm_active())
        self.valve_entity.publish(self.valve_open)

    def _poll_is_fresh(self, now_ms: int) -> bool:
        return self.last_update_ms is not None and (
            self._ticks_diff(now_ms, self.last_update_ms) < 2 * self.update_interval_ms
        )

    def handle_valve_command(self, requested: bool) -> bool:
        """Accept manual switch commands unless blocked by an active alarm."""
        self.auto_mode = False
        now_ms = self._clock_ms_fn()
        if requested and (not self._sample_usable or not self._poll_is_fresh(now_ms) or self.any_alarm_active()):
            self._apply_valve(False, now_ms)
            return False
        self._apply_valve(bool(requested), now_ms)
        return True

    def clear_alarms(self) -> None:
        self.max_runtime_latched = self._set_alarm(
            ALARM_MAX_RUNTIME,
            self.max_runtime_entity,
            self.max_runtime_latched,
            False,
        )
        self._actuator_fn(self.valve_open, self.any_alarm_active())

    def update_once(self, sample=None) -> tuple:
        """Sample sensors, evaluate alarms and hysteresis, and update actuators."""
        if sample is None:
            sample = self._sample_fn()
        now_ms = self._clock_ms_fn()
        temp_dc, hum_dp, env_ok, soil_raw, tank_ok = sample
        soil_pct = calibrate_soil_pct(soil_raw)
        soil_ok = soil_pct is not None
        self._sample_usable = env_ok and soil_ok

        if env_ok:
            self.air_temp_dc.publish(temp_dc)
            self.air_humidity_dp.publish(hum_dp)
        if soil_ok:
            self.soil_moisture.publish(soil_pct)

        # Debounce consecutive sensor errors across external I2C and soil ADC
        if (not env_ok) or (not soil_ok):
            self.consecutive_sensor_errors += 1
            if self.consecutive_sensor_errors >= SENSOR_FAULT_DEBOUNCE:
                next_sensor_fault = True
            else:
                next_sensor_fault = self.sensor_fault_active
        else:
            self.consecutive_sensor_errors = 0
            next_sensor_fault = False

        self.sensor_fault_active = self._set_alarm(
            ALARM_SENSOR_FAULT,
            self.sensor_fault_entity,
            self.sensor_fault_active,
            next_sensor_fault,
        )

        # Evaluate tank float and frost thermal hysteresis
        self.tank_low_active = self._set_alarm(
            ALARM_TANK_LOW,
            self.tank_low_entity,
            self.tank_low_active,
            not tank_ok,
        )

        next_frost = self.frost_lockout_active
        if env_ok:
            if temp_dc <= FROST_LOCKOUT_ON_DC:
                next_frost = True
            elif temp_dc >= FROST_LOCKOUT_OFF_DC:
                next_frost = False
        self.frost_lockout_active = self._set_alarm(
            ALARM_FROST_LOCKOUT,
            self.frost_lockout_entity,
            self.frost_lockout_active,
            next_frost,
        )

        # Continuous valve runtime watchdog (rollover-safe via ticks_diff)
        next_max_run = self.max_runtime_latched
        if self.valve_open and (self.valve_on_since_ms is not None):
            if self._ticks_diff(now_ms, self.valve_on_since_ms) >= MAX_CONTINUOUS_RUN_MS:
                next_max_run = True
        self.max_runtime_latched = self._set_alarm(
            ALARM_MAX_RUNTIME,
            self.max_runtime_entity,
            self.max_runtime_latched,
            next_max_run,
        )

        if not self._sample_usable or self.any_alarm_active():
            next_valve = False
        elif not self.auto_mode:
            next_valve = self.valve_open
        else:
            if (not self.valve_open) and (soil_pct < SOIL_DRY_THRESHOLD_PCT):
                next_valve = True
            elif self.valve_open and (soil_pct >= SOIL_WET_THRESHOLD_PCT):
                next_valve = False
            else:
                next_valve = self.valve_open
        self._apply_valve(next_valve, now_ms)
        self.last_update_ms = now_ms
        return (self.valve_open, self.any_alarm_active(), soil_pct)

    async def poll_task(self, sleep_ms_fn, max_cycles=None, sample_async_fn=None) -> None:
        cycles = 0
        while (max_cycles is None) or (cycles < max_cycles):
            started_ms = self._clock_ms_fn()
            sample = None if sample_async_fn is None else await sample_async_fn()
            self.update_once(sample)
            cycles += 1
            elapsed = self._ticks_diff(self._clock_ms_fn(), started_ms)
            await sleep_ms_fn(max(0, self.update_interval_ms - elapsed))

    def feed_watchdog(self) -> None:
        """Feed the hardware watchdog only while the poll task is reporting progress."""
        now_ms = self._clock_ms_fn()
        if self._poll_is_fresh(now_ms):
            if self._wdt_feed_fn is not None:
                self._wdt_feed_fn()
        elif self.valve_open:
            self._apply_valve(False, now_ms)

    async def watchdog_task(self, sleep_ms_fn, max_feeds=None) -> None:
        feeds = 0
        while (max_feeds is None) or (feeds < max_feeds):
            await sleep_ms_fn(WDT_FEED_PERIOD_MS)
            self.feed_watchdog()
            feeds += 1

    async def run_cycles(self, cycles, sleep_ms_fn, wdt_sleep_ms_fn=None, sample_async_fn=None) -> None:
        wdt_sleep = sleep_ms_fn if (wdt_sleep_ms_fn is None) else wdt_sleep_ms_fn
        poll = asyncio.create_task(self.poll_task(sleep_ms_fn, cycles, sample_async_fn))
        watchdog = asyncio.create_task(self.watchdog_task(wdt_sleep, cycles))
        try:
            await asyncio.gather(poll, watchdog)
        except BaseException:
            poll.cancel()
            watchdog.cancel()
            self._apply_valve(False, self._clock_ms_fn())
            raise
