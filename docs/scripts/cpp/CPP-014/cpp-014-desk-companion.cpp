/**
 * @file cpp-014-desk-companion.cpp
 * @brief Platform-agnostic desk companion with animation and states (CPP-014).
 *
 * Demonstrates lexical coverage of 1D/2D arrays, range-for loops, list
 * initialization, and array indices. A desk companion cycles through idle,
 * happy, and sleep animation frames, responds to a button press, and enters
 * sleep after an inactivity timeout.
 */

#include <cstdint>
#include <cstddef>

// -----------------------------------------------------------------------------
// Hardware & Timing Configuration
// -----------------------------------------------------------------------------
namespace cfg {
constexpr uint8_t  PIN_BUTTON       = 2U;
constexpr uint32_t FRAME_PERIOD_MS  = 500UL;
constexpr uint8_t  HAPPY_TICKS      = 2U;
constexpr uint8_t  SLEEP_TIMEOUT    = 4U;
constexpr uint8_t  ROWS             = 5U;
constexpr uint8_t  COLS             = 5U;
constexpr uint8_t  FRAMES_PER_ANIM  = 2U;
}

// -----------------------------------------------------------------------------
// Platform-Agnostic Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {
bool     gpio_read(uint8_t pin);
void     gpio_set_input_pullup(uint8_t pin);
uint32_t uptime_ms();
void     console_write_line(const char* text);
void     console_write_char(char ch);
}

// -----------------------------------------------------------------------------
// States & Frame Types (1D/2D Arrays)
// -----------------------------------------------------------------------------
enum class State : uint8_t { Idle = 0U, Happy = 1U, Sleep = 2U };
using Frame = char[cfg::ROWS][cfg::COLS];

constexpr Frame ANIM_IDLE[cfg::FRAMES_PER_ANIM] = {
    {
        {' ', ' ', ' ', ' ', ' '},
        {' ', '#', ' ', '#', ' '},
        {' ', ' ', ' ', ' ', ' '},
        {' ', '-', '-', '-', ' '},
        {' ', ' ', ' ', ' ', ' '}
    },
    {
        {' ', ' ', ' ', ' ', ' '},
        {' ', '-', ' ', '-', ' '},
        {' ', ' ', ' ', ' ', ' '},
        {' ', '-', '-', '-', ' '},
        {' ', ' ', ' ', ' ', ' '}
    }
};

constexpr Frame ANIM_HAPPY[cfg::FRAMES_PER_ANIM] = {
    {
        {' ', '^', ' ', '^', ' '},
        {' ', ' ', ' ', ' ', ' '},
        {'#', ' ', ' ', ' ', '#'},
        {' ', '#', '#', '#', ' '},
        {' ', ' ', ' ', ' ', ' '}
    },
    {
        {' ', ' ', ' ', ' ', ' '},
        {' ', '^', ' ', '^', ' '},
        {' ', ' ', ' ', ' ', ' '},
        {'#', ' ', ' ', ' ', '#'},
        {' ', '#', '#', '#', ' '}
    }
};

constexpr Frame ANIM_SLEEP[cfg::FRAMES_PER_ANIM] = {
    {
        {' ', ' ', ' ', ' ', 'z'},
        {' ', '-', ' ', '-', ' '},
        {' ', ' ', ' ', ' ', ' '},
        {' ', ' ', 'o', ' ', ' '},
        {' ', ' ', ' ', ' ', ' '}
    },
    {
        {' ', ' ', ' ', 'Z', ' '},
        {' ', '-', ' ', '-', ' '},
        {' ', ' ', ' ', ' ', ' '},
        {' ', ' ', 'O', ' ', ' '},
        {' ', ' ', ' ', ' ', ' '}
    }
};

// -----------------------------------------------------------------------------
// Runtime State
// -----------------------------------------------------------------------------
namespace app {

struct CompanionState {
    State    state;
    uint8_t  frame_index;
    uint8_t  idle_ticks;
    bool     button_prev;
    uint32_t last_frame_ms;
};

static CompanionState g_comp = {
    State::Idle, 0U, 0U, false, 0UL
};

// -----------------------------------------------------------------------------
// Rendering (range-for over 2D array)
// -----------------------------------------------------------------------------
static void draw_frame(const Frame& frame) {
    hal::console_write_line("-------");
    for (const auto& row : frame) {
        hal::console_write_char('|');
        for (char pixel : row) {
            hal::console_write_char(pixel);
        }
        hal::console_write_char('|');
        hal::console_write_line("");
    }
    hal::console_write_line("-------");
}

// -----------------------------------------------------------------------------
// State Update & Animation Step
// -----------------------------------------------------------------------------
static void update_companion(CompanionState& comp, uint32_t now_ms) {
    const bool button_now = !hal::gpio_read(cfg::PIN_BUTTON);
    const bool button_edge = button_now && !comp.button_prev;
    comp.button_prev = button_now;
    if (button_edge) {
        comp.state = State::Happy;
        comp.idle_ticks = 0U;
        comp.frame_index = 0U;
    } else {
        if (comp.idle_ticks < 255U) comp.idle_ticks += 1U;
        if (comp.state == State::Happy && comp.idle_ticks >= cfg::HAPPY_TICKS) {
            comp.state = State::Idle;
            comp.frame_index = 0U;
        } else if (comp.state == State::Idle && comp.idle_ticks >= cfg::SLEEP_TIMEOUT) {
            comp.state = State::Sleep;
            comp.frame_index = 0U;
        }
    }
    switch (comp.state) {
        case State::Idle:
            hal::console_write_line("State: IDLE");
            draw_frame(ANIM_IDLE[comp.frame_index]);
            break;
        case State::Happy:
            hal::console_write_line("State: HAPPY");
            draw_frame(ANIM_HAPPY[comp.frame_index]);
            break;
        case State::Sleep:
            hal::console_write_line("State: SLEEP");
            draw_frame(ANIM_SLEEP[comp.frame_index]);
            break;
        default:
            comp.state = State::Idle;
            comp.frame_index = 0U;
            break;
    }
    comp.frame_index = static_cast<uint8_t>((comp.frame_index + 1U) % cfg::FRAMES_PER_ANIM);
    comp.last_frame_ms = now_ms;
}

// -----------------------------------------------------------------------------
// Public API
// -----------------------------------------------------------------------------
static void companion_init() {
    g_comp = CompanionState{};
    g_comp.state = State::Idle;
    g_comp.frame_index = 0U;
    g_comp.idle_ticks = 0U;
    g_comp.button_prev = false;
    g_comp.last_frame_ms = hal::uptime_ms();
    hal::gpio_set_input_pullup(cfg::PIN_BUTTON);
}

static void companion_step(uint32_t now_ms) {
    if ((now_ms - g_comp.last_frame_ms) >= cfg::FRAME_PERIOD_MS) {
        update_companion(g_comp, now_ms);
    }
}

} // namespace app

void setup() { app::companion_init(); }
void loop() { app::companion_step(hal::uptime_ms()); }
