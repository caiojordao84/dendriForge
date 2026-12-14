# Portable hydraulic sensor node for MPY-020.
# Each channel validates and scales its input before using the shared filter.

try:
    from typing import TYPE_CHECKING
except ImportError:
    TYPE_CHECKING = False  # type: ignore[misc]

if TYPE_CHECKING:
    from dataclasses import dataclass
    from typing import Generic, Protocol, Self, TypeVar
else:
    try:
        from typing import Generic, Protocol, Self, TypeVar
    except ImportError:  # MicroPython firmware without typing.
        class Protocol:
            pass

        class _ErasedGeneric:
            def __getitem__(self, _item):
                return object

        Generic = _ErasedGeneric()
        Self = object

        def TypeVar(_name, **_kwargs):
            return object

    try:
        from dataclasses import dataclass
    except ImportError:  # The data records have explicit constructors.
        def dataclass(cls):
            return cls


WINDOW_SIZE = 4
NORMAL = "NORMAL"
LOW_ALARM = "LOW_ALARM"
HIGH_ALARM = "HIGH_ALARM"
SENSOR_FAULT = "SENSOR_FAULT"


class FilterSample(Protocol):
    def __add__(self, __other: Self) -> Self: ...

    def __floordiv__(self, __count: int) -> Self | int: ...


T = TypeVar("T", bound=FilterSample)


class SlidingWindowFilter(Generic[T]):
    """Keep a fixed ring and floor the mean of the samples it contains."""

    def __init__(self, window_size: int) -> None:
        if window_size <= 0:
            raise ValueError("Window size must be positive")
        self._window_size = window_size
        self._samples: list[T | None] = [None] * window_size
        self.reset()

    def reset(self) -> None:
        self._head = 0
        self._count = 0

    def push(self, sample: T) -> T | int:
        self._samples[self._head] = sample
        self._head = (self._head + 1) % self._window_size
        if self._count < self._window_size:
            self._count += 1

        # Sum from the oldest sample so wrapped and unwrapped windows use the same order.
        oldest = (self._head - self._count) % self._window_size
        total = self._samples[oldest]
        assert total is not None
        for offset in range(1, self._count):
            value = self._samples[(oldest + offset) % self._window_size]
            assert value is not None
            total += value
        return total // self._count


@dataclass
class ChannelConfig:
    name: str
    unit: str
    scale_num: int
    scale_den: int
    low_limit: int
    high_limit: int
    window_size: int

    def __init__(
        self, name: str, unit: str, scale_num: int, scale_den: int,
        low_limit: int, high_limit: int, window_size: int = WINDOW_SIZE,
    ) -> None:
        if scale_num <= 0 or scale_den <= 0:
            raise ValueError("Scale numerator and denominator must be positive")
        if low_limit >= high_limit:
            raise ValueError("Low alarm limit must be below the high limit")
        if window_size <= 0:
            raise ValueError("Window size must be positive")
        self.name = name
        self.unit = unit
        self.scale_num = scale_num
        self.scale_den = scale_den
        self.low_limit = low_limit
        self.high_limit = high_limit
        self.window_size = window_size


@dataclass
class ChannelReading:
    channel: str
    raw: int
    scaled: int | None
    filtered: int | None
    unit: str
    alarm: str

    def __init__(
        self, channel: str, raw: int, scaled: int | None,
        filtered: int | None, unit: str, alarm: str,
    ) -> None:
        self.channel = channel
        self.raw = raw
        self.scaled = scaled
        self.filtered = filtered
        self.unit = unit
        self.alarm = alarm


class SensorChannelProtocol(Protocol):
    def sample(self, raw: int) -> ChannelReading: ...

    def reset(self) -> None: ...


class BaseSensorChannel:
    def __init__(self, config: ChannelConfig, raw_max: int) -> None:
        if raw_max < 0:
            raise ValueError("Maximum raw reading must be non-negative")
        self.config = config
        self.raw_max = raw_max
        self._filter: SlidingWindowFilter[int] = SlidingWindowFilter(config.window_size)
        self._filtered: int | None = None

    def to_scaled(self, raw: int) -> int:
        return (raw * self.config.scale_num) // self.config.scale_den

    def sample(self, raw: int) -> ChannelReading:
        config = self.config
        if not 0 <= raw <= self.raw_max:
            return ChannelReading(config.name, raw, None, self._filtered, config.unit, SENSOR_FAULT)

        scaled = self.to_scaled(raw)
        filtered = self._filter.push(scaled)
        self._filtered = filtered
        if filtered <= config.low_limit:
            alarm = LOW_ALARM
        elif filtered >= config.high_limit:
            alarm = HIGH_ALARM
        else:
            alarm = NORMAL
        return ChannelReading(config.name, raw, scaled, filtered, config.unit, alarm)

    def reset(self) -> None:
        self._filter.reset()
        self._filtered = None


class TemperatureChannel(BaseSensorChannel):
    def __init__(self) -> None:
        super().__init__(ChannelConfig("temperature", "d°C", 1, 1, 150, 750), raw_max=1200)

    def sample(self, raw: int) -> ChannelReading:
        return super().sample(raw)


class PressureChannel(BaseSensorChannel):
    def __init__(self) -> None:
        super().__init__(ChannelConfig("pressure", "dbar", 1, 1, 500, 2000), raw_max=2500)

    def sample(self, raw: int) -> ChannelReading:
        return super().sample(raw)


class CurrentChannel(BaseSensorChannel):
    def __init__(self) -> None:
        super().__init__(ChannelConfig("current", "cA", 1, 1, 100, 1500), raw_max=2500)

    def sample(self, raw: int) -> ChannelReading:
        return super().sample(raw)


class SensorNode:
    """Sample heterogeneous channels in a stable order."""

    def __init__(self, channels: tuple[SensorChannelProtocol, ...] | list[SensorChannelProtocol]) -> None:
        self._channels = tuple(channels)

    def sample(self, raw_values: tuple[int, ...] | list[int]) -> list[ChannelReading]:
        if len(raw_values) != len(self._channels):
            raise ValueError("Provide one raw sample per channel")
        return [self._channels[i].sample(raw_values[i]) for i in range(len(self._channels))]

    def reset(self) -> None:
        for channel in self._channels:
            channel.reset()
