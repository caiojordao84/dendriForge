/**
 * @file cpp-014-arduino-desk-companion.cpp
 * @brief Arduino-targeted desk companion with animation and states (CPP-014).
 *
 * Mirrors the deterministic 1D/2D arrays, range-for loops, list
 * initialization, and array indices behavior of
 * cpp-014-desk-companion.cpp using the Arduino core API.
 */

#include <Arduino.h>
#include <stdint.h>
#include <stddef.h>

// -----------------------------------------------------------------------------
// Hardware & Timing Configuration
// -----------------------------------------------------------------------------
constexpr uint8_t  PIN_BUTTON       = 2U;    // Interaction button (NO, INPUT_PULLUP)
constexpr uint32_t FRAME_PERIOD_MS  = 500UL; // Animation frame interval
constexpr uint8_t  HAPPY_TICKS      = 2U;    // Frames in HAPPY before returning to IDLE
constexpr uint8_t  SLEEP_TIMEOUT    = 4U;    // Ticks without interaction to enter SLEEP

constexpr size_t   ROWS             = 5U;
constexpr size_t   COLS             = 5U;
constexpr size_t   FRAMES_PER_ANIM  = 2U;

// -----------------------------------------------------------------------------
// States & Frame Types (1D/2D Arrays)
// -----------------------------------------------------------------------------
enum class State : uint8_t {
    Idle  = 0U,
    Happy = 1U,
    Sleep = 2U
};

using Frame = char[ROWS][COLS];

// 1D arrays of 2D frames using list initialization
constexpr Frame ANIM_IDLE[FRAMES_PER_ANIM] = {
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

constexpr Frame ANIM_HAPPY[FRAMES_PER_ANIM] = {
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

constexpr Frame ANIM_SLEEP[FRAMES_PER_ANIM] = {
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
struct CompanionState {
    State    state;
    size_t   frame_index;
    uint8_t  idle_ticks;
    bool     button_prev;
    uint32_t last_frame_ms;
};

static CompanionState g_comp = {
    State::Idle,
    0U,
    0U,
    false,
    0UL
};

// -----------------------------------------------------------------------------
// Rendering (range-for over 2D array)
// -----------------------------------------------------------------------------
static void draw_frame(const Frame& frame) {
    Serial.println(F("-------"));
    for (const auto& row : frame) {
        Serial.print('|');
        for (char pixel : row) {
            Serial.print(pixel);
        }
        Serial.println('|');
    }
    Serial.println(F("-------"));
}

// -----------------------------------------------------------------------------
// State Update & Animation Step
// -----------------------------------------------------------------------------
static void update_companion(CompanionState& comp, uint32_t now_ms) {
    const bool button_now  = (digitalRead(PIN_BUTTON) == LOW);
    const bool button_edge = button_now && !comp.button_prev;
    comp.button_prev = button_now;

    // 1. State transitions
    if (button_edge) {
        comp.state       = State::Happy;
        comp.idle_ticks  = 0U;
        comp.frame_index = 0U;
    } else {
        if (comp.idle_ticks < 255U) {
            comp.idle_ticks += 1U;
        }

        if (comp.state == State::Happy && comp.idle_ticks >= HAPPY_TICKS) {
            comp.state       = State::Idle;
            comp.frame_index = 0U;
        } else if (comp.state == State::Idle && comp.idle_ticks >= SLEEP_TIMEOUT) {
            comp.state       = State::Sleep;
            comp.frame_index = 0U;
        }
    }

    // 2. Frame selection by index and rendering
    switch (comp.state) {
        case State::Idle:
            Serial.println(F("State: IDLE"));
            draw_frame(ANIM_IDLE[comp.frame_index]);
            break;

        case State::Happy:
            Serial.println(F("State: HAPPY"));
            draw_frame(ANIM_HAPPY[comp.frame_index]);
            break;

        case State::Sleep:
            Serial.println(F("State: SLEEP"));
            draw_frame(ANIM_SLEEP[comp.frame_index]);
            break;

        default:
            comp.state = State::Idle;
            comp.frame_index = 0U;
            break;
    }

    comp.frame_index = (comp.frame_index + 1U) % FRAMES_PER_ANIM;
    comp.last_frame_ms = now_ms;
}

// -----------------------------------------------------------------------------
// Entry Points
// -----------------------------------------------------------------------------
void setup() {
    Serial.begin(115200);
    pinMode(PIN_BUTTON, INPUT_PULLUP);
    g_comp.last_frame_ms = millis();
}

void loop() {
    const uint32_t now_ms = millis();
    if (now_ms - g_comp.last_frame_ms >= FRAME_PERIOD_MS) {
        update_companion(g_comp, now_ms);
    }
}
