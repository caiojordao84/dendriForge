#include "../CPP-014/cpp-014-desk-companion.cpp"

#include <cassert>
#include <cstdint>
#include <cstdio>
#include <string>
#include <vector>

// -----------------------------------------------------------------------------
// HAL mock
// -----------------------------------------------------------------------------
static uint32_t clock_ms = 0UL;
static bool g_button = true;   // HIGH = not pressed (INPUT_PULLUP)

// Captured console output
static std::vector<std::string> console_lines;
static std::string current_line;

bool hal::gpio_read(uint8_t pin) {
    assert(pin == cfg::PIN_BUTTON);
    return g_button;
}
void hal::gpio_set_input_pullup(uint8_t pin) {
    assert(pin == cfg::PIN_BUTTON);
}
uint32_t hal::uptime_ms() {
    return clock_ms;
}

void hal::console_write_line(const char* text) {
    console_lines.push_back(text);
    current_line.clear();
}
void hal::console_write_char(char ch) {
    current_line.push_back(ch);
}

// -----------------------------------------------------------------------------
// Helpers
// -----------------------------------------------------------------------------

static void tick(uint32_t advance_ms = cfg::FRAME_PERIOD_MS) {
    clock_ms += advance_ms;
    app::companion_step(clock_ms);
}

static void press_button() {
    g_button = false;  // active LOW
}

static void release_button() {
    g_button = true;   // released (INPUT_PULLUP pulls HIGH)
}

static bool console_contains(const char* substr) {
    for (const auto& line : console_lines) {
        if (line.find(substr) != std::string::npos) return true;
    }
    return false;
}

static void clear_console() {
    console_lines.clear();
}

// -----------------------------------------------------------------------------
// Tests
// -----------------------------------------------------------------------------

int main() {
    // ============ Setup ============
    setup();
    assert(app::g_comp.state == State::Idle);
    assert(app::g_comp.frame_index == 0U);
    assert(app::g_comp.idle_ticks == 0U);

    // Initial state: IDLE, frame 0
    clear_console();
    tick();
    assert(console_contains("State: IDLE"));

    // ============ Button press -> HAPPY ============
    clear_console();
    press_button();
    tick();  // button edge detected -> Happy
    assert(app::g_comp.state == State::Happy);
    assert(app::g_comp.idle_ticks == 0U);
    assert(console_contains("State: HAPPY"));

    // ============ HAPPY timeout -> IDLE ============
    clear_console();
    release_button();
    tick();  // tick 1: still Happy
    assert(app::g_comp.state == State::Happy);
    tick();  // tick 2: HAPPY_TICKS reached -> back to Idle
    assert(app::g_comp.state == State::Idle);
    assert(console_contains("State: IDLE"));

    // ============ Idle inactivity -> SLEEP ============
    clear_console();
    // We are in Idle now; count SLEEP_TIMEOUT ticks without button.
    for (uint8_t i = 0; i < cfg::SLEEP_TIMEOUT; ++i) {
        release_button();
        tick();
    }
    assert(app::g_comp.state == State::Sleep);
    assert(console_contains("State: SLEEP"));

    // ============ Button press from SLEEP -> HAPPY ============
    clear_console();
    press_button();
    tick();
    assert(app::g_comp.state == State::Happy);
    assert(app::g_comp.idle_ticks == 0U);
    assert(console_contains("State: HAPPY"));

    // ============ Animation frames cycle (range-for over 2D array) ============
    // Each draw_frame emits "-------" then 5 rows of "|....|" then "-------".
    // Verify that the console received the frame border lines.
    clear_console();
    release_button();
    // Go back to Idle first
    for (uint8_t i = 0; i < cfg::HAPPY_TICKS; ++i) {
        tick();
    }
    assert(app::g_comp.state == State::Idle);

    clear_console();
    tick();  // Idle frame 0
    int border_count = 0;
    for (const auto& line : console_lines) {
        if (line == "-------") {
            ++border_count;
        }
    }
    assert(border_count == 2);  // one top border + one bottom border

    // ============ Button edge detection: held button counts once ============
    clear_console();
    press_button();
    tick();  // first edge -> Happy
    assert(app::g_comp.state == State::Happy);
    tick();  // still pressed, no new edge -> still Happy (tick count advances)
    assert(app::g_comp.state == State::Happy);
    release_button();
    tick();  // released
    press_button();  // press again
    tick();  // second edge -> Happy again
    assert(app::g_comp.state == State::Happy);

    return 0;
}
