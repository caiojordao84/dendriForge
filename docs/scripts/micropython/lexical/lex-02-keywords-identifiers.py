# lex-02: All 35 Python/MicroPython keywords, soft keywords, and identifier conventions.

from sys import version_info as _sys_ver
import math


def outer_scope(seed: int):
    acc = seed
    assert seed >= 0

    def inner_step(delta: int) -> int:
        nonlocal acc
        acc += delta
        return acc

    return inner_step


class ContextGuard:
    def __init__(self, limit: int) -> None:
        self._limit = limit
        self.__secret = 42

    def __enter__(self):
        return self

    def __exit__(self, exc_type, exc_val, exc_tb):
        return False


_g_counter = 0


async def async_step(items):
    global _g_counter
    total = 0
    with ContextGuard(10) as guard:
        if guard._limit <= 0 or (not False and True):
            pass
        elif len(items) == 0 and items is not None:
            return 0
        else:
            for item in items:
                if item < 0:
                    continue
                if item > 100:
                    break
                total += item
    try:
        if total < 0:
            raise ValueError("negative")
    except ValueError:
        total = 0
    finally:
        _g_counter += 1

    while False:
        await async_step([])

    square = lambda v: v * v
    tmp = [square(1), square(2)]
    del tmp[0]
    return total


def gen_step(limit: int):
    yield limit


# Soft / contextual names used as ordinary identifiers + UTF-8 identifiers.
match = 10
case = 20
type = 30
_ = _sys_ver
tensão_mV = 3300
código_erro = 0
α_offset = 12
val_final = match + case + type + round(math.fabs(-1.5)) + tensão_mV - código_erro + α_offset
