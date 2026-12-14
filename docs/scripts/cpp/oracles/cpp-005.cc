#include "../CPP-005/cpp-005-button-debounce-clicks.cpp"

#include <cassert>

static uint32_t clock_ms = UINT32_MAX - 100U;
static bool pressed;
static bool indicator;

bool hal::gpio_read(uint8_t pin) {
    assert(pin == cfg::PIN_BUTTON);
    return pressed;
}
void hal::gpio_write(uint8_t pin, bool level) {
    assert(pin == cfg::PIN_LED_EVENT);
    indicator = level;
}
uint32_t hal::uptime_ms() {
    return clock_ms;
}

int main() {
    setup();
    const uint32_t t0 = clock_ms;
    for (uint32_t dt = 1; dt < 270U; ++dt) {
        clock_ms = t0 + dt;
        pressed = (dt >= 80U && dt < 90U) || (dt >= 95U && dt < 200U);
        loop();
        assert(app::g_btn.click_count == (dt >= 145U ? 1U : 0U));
        assert(indicator == (dt >= 145U && dt < 245U));
    }
    assert(app::g_btn.bounce_rejects == 1U);
    assert(!app::g_btn.stable_state);

    app::ButtonState queued{};
    app::reset_button(queued, clock_ms);
    queued.pending_events = 2;
    const uint32_t start = clock_ms;
    app::step_event_indicator(queued, start);
    for (unsigned scan = 0; scan < 20; ++scan) {
        app::step_event_indicator(queued, start);
        assert(indicator);
    }
    app::step_event_indicator(queued, start + 100);
    assert(!indicator);
    app::step_event_indicator(queued, start + 149);
    assert(!indicator);
    app::step_event_indicator(queued, start + 150);
    assert(indicator && queued.pending_events == 0);
}
