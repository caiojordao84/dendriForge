// lex-05: Integer suffix orders, leading/trailing dots, hex floats, and separators.

#include <stdint.h>

constexpr unsigned long v_lu = 42lu;
constexpr unsigned long v_LU = 077LU;
constexpr unsigned long v_uL = 0x1FuL;
constexpr unsigned long v_lU = 0b1010lU;

constexpr unsigned long long v_llu = 12345llu;
constexpr unsigned long long v_LLU = 0xDEAD'BEEFLLU;
constexpr unsigned long long v_Ull = 99Ull;
constexpr unsigned long long v_llU = 07'77llU;

constexpr float f_lead = .5f;
constexpr double d_lead = .25;
constexpr float f_trail = 1.f;
constexpr long double ld_trail = 2.L;

constexpr float f_exp_sep = 1e0'1f;
constexpr float f_dot_sep = 1'000.5'0f;
constexpr double d_neg_exp = 6.25e-2;

// C++17 hexadecimal floating-point literals with binary exponents (p/P).
constexpr float hf_pos = 0x1.fp+2f;
constexpr double hd_neg = 0X1.8P-1;
constexpr long double hld_zero = 0x1p0L;
constexpr double hd_sep = 0x1'a.b'cp+1'0;
