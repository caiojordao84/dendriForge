# lex-07: CPython 3.14 string syntax and MicroPython/ASL boundaries.

x = 42
w = 6

# MicroPython rejects named Unicode escapes before reaching the following cases.
s_named_unicode = "\N{DEGREE SIGN}C"

# ASL does not lower these conversion flags or dynamic widths.
# MicroPython accepts !r, !s and the nested width, and rejects !a.
f_conv_r = f"{x!r}"
f_conv_s = f"{x!s}"
f_conv_a = f"{x!a}"
f_dyn_w = f"{x:{w}d}"
