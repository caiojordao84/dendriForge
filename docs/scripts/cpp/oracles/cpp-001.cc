#include "../CPP-001/cpp-001-configurable-blink.cpp"

#include <cassert>
#include <vector>

struct Edge {
    uint32_t ms;
    uint8_t pin;
    hal::PinLevel level;
};
static uint32_t clock_ms;
static std::vector<Edge> edges;

void hal::gpio_set_mode(uint8_t pin, PinMode mode) {
    assert(pin == STATUS_LED_PIN && mode == PinMode::Output);
}
void hal::gpio_write(uint8_t pin, PinLevel level) {
    edges.push_back({clock_ms, pin, level});
}
uint32_t hal::uptime_ms() {
    return clock_ms;
}

static void check_profile(uint32_t start_ms) {
    clock_ms = start_ms;
    edges.clear();
    setup();
    for (uint32_t elapsed = 1; elapsed <= 2000; ++elapsed) {
        clock_ms = start_ms + elapsed;
        loop();
    }
    const bool standard = BLINK_ACTIVE_PROFILE == BLINK_PROFILE_STANDARD;
    const std::vector<uint32_t> expected =
        standard ? std::vector<uint32_t>{0, 500, 1000, 1500, 2000}
                 : std::vector<uint32_t>{0, 800, 1000, 1800, 2000};
    assert(edges.size() == expected.size());
    for (std::size_t i = 0; i < edges.size(); ++i) {
        assert(static_cast<uint32_t>(edges[i].ms - start_ms) == expected[i]);
        assert(edges[i].pin == (standard ? 13 : 2));
        assert((edges[i].level == hal::PinLevel::High) ==
               (standard ? i % 2 == 1 : i % 2 == 0));
    }
}

int main() {
    check_profile(0);
    check_profile(UINT32_MAX - 100U);

    edges.clear();
    clock_ms = 0;
    setup();
    const uint32_t first_scan = BLINK_OFF_DURATION_MS + 30U;
    clock_ms = first_scan;
    loop();
    clock_ms = first_scan + BLINK_ON_DURATION_MS - 1U;
    loop();
    assert(edges.size() == 2);
    ++clock_ms;
    loop();
    assert(edges.size() == 3 && edges.back().ms == first_scan + BLINK_ON_DURATION_MS);
}
