// lex-02: Remaining C++17 keywords (N4659 lex.key) & contextual final/override.

#include <typeinfo>

static int helper_swap(int a, int b) {
    return a ^ b;
}

struct LexBase {
    mutable int hits = 0;
    virtual ~LexBase() = default;
    virtual int compute(int x) const noexcept {
        ++hits;
        return x;
    }
    friend int friend_peek(const LexBase& b);
};

int friend_peek(const LexBase& b) {
    return b.hits;
}

struct LexDerived final : public LexBase {
    int compute(int x) const noexcept override {
        ++hits;
        return x + 1;
    }
};

// Contextual identifiers: final and override used as ordinary names outside class/virt context.
int final = 7;
int override(int v) {
    return v + final;
}

typedef signed short int lex_s16;

thread_local int tls_counter = 0;

int test_remaining_keywords(LexBase* base_ptr, const int* ro_ptr, int flag) {
    asm("");

    const lex_s16 s_val = static_cast<lex_s16>(override(1));
    decltype(s_val) copy_val = s_val;
    int* rw_ptr = const_cast<int*>(ro_ptr);

    LexDerived* drv = dynamic_cast<LexDerived*>(base_ptr);
    const std::type_info& ti = typeid(*base_ptr);
    (void)ti;

    int* heap_item = new int(copy_val);
    int out = *heap_item + (drv ? 1 : 0) + (*rw_ptr);
    delete heap_item;

    try {
        if (flag < 0) {
            throw 42;
        }
    } catch (int code) {
        out += code;
    }

    if (flag > 10) {
        goto done;
    }
    out += tls_counter;

done:
    return out;
}

#if 0
// Reserved unused C++17 keywords exercised syntactically inside an inactive branch
// (also verified as rejected identifiers in negative/neg-07-reserved-unused-keywords.cpp).
export register int unused_reserved = 0;
#endif
