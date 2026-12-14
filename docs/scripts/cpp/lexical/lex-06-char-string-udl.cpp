// lex-06: Wide strings, multi-char literals, raw numeric UDL, and template char UDL.

#include <stddef.h>

constexpr wchar_t k_wide_str[] = L"WIDE_DIAG";

#if defined(__GNUC__)
#  pragma GCC diagnostic push
#  pragma GCC diagnostic ignored "-Wmultichar"
#endif
constexpr int k_multi_char = 'AB';
#if defined(__GNUC__)
#  pragma GCC diagnostic pop
#endif

// Raw numeric literal operator (const char*): receives the source pp-number text.
constexpr unsigned long long operator"" _raw_u(const char* digits) {
    unsigned long long acc = 0ULL;
    for (size_t i = 0U; digits[i] != '\0'; ++i) {
        if (digits[i] >= '0' && digits[i] <= '9') {
            acc = acc * 10ULL + static_cast<unsigned long long>(digits[i] - '0');
        }
    }
    return acc;
}

// Literal operator template (template <char...>): receives each digit at compile time.
template <char... Cs>
constexpr size_t operator"" _cnt() {
    return sizeof...(Cs);
}

static_assert(1234_raw_u == 1234ULL, "raw numeric UDL failed");
static_assert(1024_cnt == 4U, "template literal operator failed");
static_assert(k_wide_str[0] == L'W', "wide string prefix failed");
