# lex-03: All 47 Python/MicroPython operators, delimiters, unpacking, and walrus.


class MatrixProbe:
    def __init__(self, value: int) -> None:
        self.value = value

    def __matmul__(self, other: "MatrixProbe") -> "MatrixProbe":
        return MatrixProbe(self.value * other.value)

    def __imatmul__(self, other: "MatrixProbe") -> "MatrixProbe":
        self.value *= other.value
        return self


def _identity_decorator(fn):
    return fn


@_identity_decorator
def exercise_ops(a: int, b: int, *extra: int, **kw: int) -> tuple:
    # Arithmetic & power
    x = ((a + b - 1) * 3 // 2) % 7
    p = (a / 2.0) + (2 ** 3)

    # Bitwise & shifts
    bits = ((~a) & 0xFF) | (b ^ 0x0F)
    bits = (bits << 2) >> 1

    # Comparisons & chained comparisons
    cond = (0 <= x < 10) and (a != b) and not (a == b) and (a <= b or b >= a) and (x > -1)
    same = (a is a) and (a is not None) and (1 in [1, 2]) and (9 not in {3, 4})

    # Compound assignments including //=, **=, @=
    val = 10
    val += 2; val -= 1; val *= 3; val /= 2.0; val //= 1; val %= 5; val **= 2
    ival = 0x5A
    ival &= 0x3F; ival |= 0x01; ival ^= 0x0F; ival <<= 1; ival >>= 1

    mat = MatrixProbe(2) @ MatrixProbe(3)
    mat @= MatrixProbe(4)

    # Walrus (:=), slicing, Ellipsis (...), and forwarding unpack (*, **)
    seq = [0, 1, 2, 3, 4, 5, 6]
    sl = seq[1:5:2]
    if (n := len(sl)) > 0:
        pass
    marker = ...
    packed = (*extra,)
    k_copy = {**kw}
    return (p, cond, same, val, ival, mat.value, n, marker, packed, k_copy)
