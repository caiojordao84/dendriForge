# lex-05: Strings, bytes, prefixes (upper/lower), escapes, concatenation, and f-strings.

# Quote variants & basic escapes
s_single = 'ok\'\t\\'
s_double = "bell\a\b\f\n\r\t\v\"\x1b\033\0"
s_triple_sq = '''line1
line2'''
s_triple_dq = """café \u00b0C \U000003a9"""

# Raw & Unicode prefixes (lower and upper) + trailing escaped backslash
s_raw_lo = r"C:\diag\log\n\\"
s_raw_hi = R'raw\t'
s_raw_triple = r'''raw\n''' + R"""RAW"""
s_uni_lo = u"micro\u00b5"
s_uni_hi = U"UNIT"

# Bytes literals (all 6 prefix spellings, embedded NUL, non-UTF-8 wire bytes)
b_lo = b"wire\x00\xaa\xff\x80"
b_hi = B'\x01\x02\x55'
b_raw_1 = br"a\nb\0"
b_raw_2 = rb'c\td'
b_raw_3 = BR"RAW_B"
b_raw_4 = RB'RAW_B2'

# Implicit adjacent concatenation (strings and bytes separately)
s_cat = (
    "DIAG "
    'v1.0\r\n'
    r"PATH=C:\diag"
)
b_cat = b"\xaa\x00" B"\xff\x55"

# F-strings (all prefix spellings, expressions, doubled braces, static formats, =)
val = 42
temp = 24.567
f_lo = f"V={val:>04d} T={temp:.2f} {{braces}}"
f_hi = F"HEX={val:04x}"
f_raw_1 = fr"path=\{val}"
f_raw_2 = rf'key={val}'
f_raw_3 = FR"DBG {val=}"
f_raw_4 = RF'RAW_F {temp:.1f}'
f_cat = f"A={val} " "tail"
