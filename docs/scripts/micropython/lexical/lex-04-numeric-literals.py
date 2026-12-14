# lex-04: Numeric literals (4 bases, '_', big ints > 2**128, floats, complex, // vs %).

# Integer bases and separators
dec_zero = 0
dec_sep = 1_000_000
bin_lo = 0b1010_0101
bin_hi = 0B1111_0000
oct_lo = 0o755
oct_hi = 0O12_34
hex_lo = 0xdead_beef
hex_hi = 0XCA_FE_BA_BE
hex_prefix_sep = 0x_1

# Arbitrary-precision integer beyond i128 (MicroPython mpz / Python int)
big_int = 0x1_0000_0000_0000_0000_0000_0000_0000_0001
assert big_int > (1 << 128)

# Signed floor-division & modulo contract probe (COMP-001)
floor_q = -3 // 2
floor_r = -3 % 2
assert (floor_q, floor_r) == (-2, 1)

# Floating-point literals: decimal, leading dot, trailing dot, exponents, '_'
f_std = 3.141_592
f_lead = .5
f_trail = 1.
f_exp_lo = 1e3
f_exp_pos = 2.5e+4
f_exp_neg = 6.25e-2
f_exp_hi = 1_000.25_5E-0_2

# Complex / imaginary literals
c_lo = 1j
c_hi = 2.5J
c_lead = .5j
c_exp = 1e2j
c_sum = 3 + 4j
