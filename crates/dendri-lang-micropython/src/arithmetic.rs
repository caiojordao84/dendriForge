//! Runtime support for truncating ASL arithmetic in executable MicroPython exports.

pub(crate) const TRUNC_DIV: &str = "_dendri_trunc_div";
pub(crate) const TRUNC_MOD: &str = "_dendri_trunc_mod";

pub(crate) const DIV_DEFINITION: &str = "def _dendri_trunc_div(a, b):
    if isinstance(a, float) or isinstance(b, float):
        return a / b
    quotient = abs(a) // abs(b)
    if (a < 0) != (b < 0):
        return -quotient
    return quotient
";

pub(crate) const MOD_DEFINITION: &str = "def _dendri_trunc_mod(a, b):
    remainder = a % b
    if remainder != 0 and (a < 0) != (b < 0):
        return remainder - b
    return remainder
";

pub(crate) const TIME_DIFF: &str = "_dendri_time_diff";
pub(crate) const TIME_DIFF_DEFINITION: &str = "def _dendri_time_diff(a, b):
    return (a - b) & 4294967295
";
