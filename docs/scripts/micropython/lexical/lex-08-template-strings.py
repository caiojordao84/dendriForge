# lex-08: PEP 750 template strings in CPython 3.14 and MicroPython 1.29.0.
count = 42

plain = t"count={count}"
raw_tr = tr"count={count}\n"
raw_rt = rt"count={count}\t"

assert plain.strings == ("count=", "")
assert plain.interpolations[0].value == 42
assert raw_tr.strings[-1] == r"\n"
assert raw_rt.strings[-1] == r"\t"
