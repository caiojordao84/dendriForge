#include "../CPP-006/cpp-006-multiplexed-7seg.cpp"

#include <cassert>
#include <utility>
#include <vector>
static std::vector<std::pair<uint8_t, bool>> writes;
static uint32_t clock_ms;
void hal::gpio_set_output(uint8_t pin) {
    assert(pin >= 2 && pin <= 14);
}
void hal::gpio_write(uint8_t pin, bool level) {
    writes.emplace_back(pin, level);
}
uint32_t hal::uptime_ms() {
    return clock_ms;
}
int main() {
    constexpr uint8_t all_masks[]{0x3f, 0x06, 0x5b, 0x4f, 0x66,
                                  0x6d, 0x7d, 0x07, 0x7f, 0x6f};
    for (uint8_t digit = 0; digit < 10; ++digit) {
        assert(app::encode_digit(digit, false) == all_masks[digit]);
        assert(app::encode_digit(digit, true) == (all_masks[digit] | 0x80U));
    }
    setup();
    for (uint8_t digit = 0; digit < 4; ++digit) {
        writes.clear();
        clock_ms = (digit + 1U) * 4U;
        loop();
        assert(writes.size() == 17);
        for (uint8_t i = 0; i < 4; ++i) {
            assert(writes[i].first == i + 10 && writes[i].second == !cfg::COMMON_ANODE);
        }
        for (uint8_t i = 0; i < 8; ++i) {
            assert(writes[4 + i].first == i + 2 &&
                   writes[4 + i].second == (bool(all_masks[digit] & (1U << i)) != cfg::COMMON_ANODE));
        }
        for (uint8_t i = 0; i < 4; ++i) {
            assert(writes[12 + i].first == i + 10 &&
                   writes[12 + i].second == ((i == digit) == cfg::COMMON_ANODE));
        }
    }
    app::set_digit(0, 10, true, clock_ms);
    writes.clear();
    clock_ms = 20;
    loop();
    assert(app::g_disp.last_segment_mask == (cfg::COMMON_ANODE ? 0x3f : 0xc0) &&
           writes.back().first == 14 &&
           writes.back().second);
    const uint8_t first_digit = app::g_disp.digits[0];
    app::set_digit(4, 9, false, clock_ms);
    assert(app::g_disp.invalid_digit_count == 2);
    assert(app::g_disp.digits[0] == first_digit);
    clock_ms = 219;
    loop();
    assert(writes.back().second);
    clock_ms = 220;
    loop();
    assert(!writes.back().second);

    clock_ms = 1000;
    loop();
    assert(app::g_disp.digits[0] == 4 && app::g_disp.digits[3] == 7);
    clock_ms = 2000;
    loop();
    assert(app::g_disp.digits[0] == 8 && app::g_disp.digits[1] == 9);
    assert(app::g_disp.dp_mask == 2 && app::g_disp.digits[2] == cfg::INVALID_DIGIT_CODE);
    assert(writes.back().second);
    clock_ms = 2200;
    loop();
    assert(!writes.back().second);
}
