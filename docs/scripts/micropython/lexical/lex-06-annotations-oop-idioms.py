# lex-06: PEP-484 annotations, dataclass, IntEnum, Protocol, Ellipsis, and super().

from dataclasses import dataclass
from enum import IntEnum
from typing import Final, Protocol

MAX_RETRIES: Final[int] = 3


class Mode(IntEnum):
    IDLE = 0
    RUN = 1


@dataclass
class Telemetry:
    temp_c: float
    raw_adc: "int16"


class IActuator(Protocol):
    def apply(self, duty: int) -> None: ...


class BaseActuator:
    def __init__(self, pin_id: int) -> None:
        self.pin_id = pin_id


class PwmActuator(BaseActuator):
    def __init__(self, pin_id: int) -> None:
        super().__init__(pin_id)
        self.history: list[int] = [0, 0, 0, 0]

    def apply(self, duty: int) -> None:
        self.history[0] = duty
