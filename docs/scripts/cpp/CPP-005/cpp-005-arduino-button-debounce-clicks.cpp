/**
 * @file cpp-005-arduino-button-debounce-clicks.cpp
 * @brief Arduino-targeted button debounce and click counter (CPP-005).
 *
 * Mirrors the deterministic bounce rejection, wrap-safe unsigned timing,
 * single-event click counting, and lexical coverage of
 * cpp-005-button-debounce-clicks.cpp (prefix/postfix ++ and --, lvalue
 * references, and unsigned 32-bit time arithmetic) using the Arduino core API.
 */

#include <Arduino.h>
#include <stdint.h>

// -----------------------------------------------------------------------------
// Hardware Pins & Configuration Constants
// -----------------------------------------------------------------------------
constexpr uint8_t  PIN_BUTTON         = 5U;
#ifdef LED_BUILTIN
constexpr uint8_t  PIN_LED_EVENT      = LED_BUILTIN;
#else
constexpr uint8_t  PIN_LED_EVENT      = 13U;
#endif

constexpr uint32_t DEBOUNCE_MS        = 50UL;
constexpr uint8_t  MAX_PENDING_EVENTS = 16U;
constexpr uint32_t LED_ON_MS           = 100UL;
constexpr uint32_t LED_GAP_MS          = 50UL;

// -----------------------------------------------------------------------------
// Debounce & Click Counter State
// -----------------------------------------------------------------------------
struct ButtonState {
    bool     raw_prev;
    bool     stable_state;
    uint32_t last_change_ms;
    uint32_t click_count;
    uint32_t bounce_rejects;
    uint8_t  pending_events;
    uint8_t  led_phases; // 2 = on, 1 = gap, 0 = idle.
    uint32_t led_phase_started_ms;
};

static ButtonState g_btn = {
    false,
    false,
    0UL,
    0UL,
    0UL,
    0U,
    0U,
    0UL
};

static uint32_t g_next_event_id = 1UL;
static uint32_t g_last_event_id = 0UL;

static void reset_button(ButtonState& btn, uint32_t now_ms) {
    btn.raw_prev        = false;
    btn.stable_state    = false;
    btn.last_change_ms  = now_ms;
    btn.click_count     = 0UL;
    btn.bounce_rejects  = 0UL;
    btn.pending_events  = 0U;
    btn.led_phases      = 0U;
    btn.led_phase_started_ms = now_ms;
}

static bool update_debounce(ButtonState& btn,
                            bool         raw_pressed,
                            uint32_t     now_ms,
                            uint32_t&    out_event_id) {
    if (raw_pressed != btn.raw_prev) {
        // Raw signal flipped back to stable state before settling: contact bounce
        if (raw_pressed == btn.stable_state) {
            btn.bounce_rejects++;
        }
        btn.raw_prev       = raw_pressed;
        btn.last_change_ms = now_ms;
        return false;
    }

    // Wrap-safe unsigned subtraction (valid across millis() 32-bit rollover)
    const uint32_t elapsed_ms = now_ms - btn.last_change_ms;

    if ((raw_pressed != btn.stable_state) && (elapsed_ms >= DEBOUNCE_MS)) {
        btn.stable_state = raw_pressed;

        // Emit exactly one click event on a confirmed stable press (rising edge)
        if (btn.stable_state) {
            ++btn.click_count;
            if (btn.pending_events < MAX_PENDING_EVENTS) {
                ++btn.pending_events;
            }
            out_event_id = g_next_event_id++;
            return true;
        }
    }

    return false;
}

static void step_event_indicator(ButtonState& btn, uint32_t now_ms) {
    if (btn.led_phases > 0U) {
        const uint32_t duration_ms = btn.led_phases == 2U ? LED_ON_MS : LED_GAP_MS;
        if ((now_ms - btn.led_phase_started_ms) >= duration_ms) {
            btn.led_phases--;
            btn.led_phase_started_ms = now_ms;
        }
    }

    if (btn.led_phases == 0U && btn.pending_events > 0U) {
        --btn.pending_events;
        btn.led_phases = 2U;
        btn.led_phase_started_ms = now_ms;
    }

    digitalWrite(PIN_LED_EVENT, btn.led_phases == 2U ? HIGH : LOW);
}

// -----------------------------------------------------------------------------
// Arduino Entry Points
// -----------------------------------------------------------------------------
void setup() {
    pinMode(PIN_BUTTON, INPUT_PULLUP);
    pinMode(PIN_LED_EVENT, OUTPUT);
    digitalWrite(PIN_LED_EVENT, LOW);

    const uint32_t now_ms = millis();
    reset_button(g_btn, now_ms);
    g_next_event_id = 1UL;
    g_last_event_id = 0UL;
}

void loop() {
    const uint32_t now_ms = millis();
    // Active-low button with INPUT_PULLUP: LOW indicates pressed
    const bool raw_pressed = (digitalRead(PIN_BUTTON) == LOW);

    uint32_t event_id = 0UL;
    if (update_debounce(g_btn, raw_pressed, now_ms, event_id)) {
        g_last_event_id = event_id;
    }

    step_event_indicator(g_btn, now_ms);
}
