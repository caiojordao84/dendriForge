/**
 * @file cpp-001-arduino-blink.cpp
 * @brief Arduino-targeted configurable LED blink controller (CPP-001).
 *
 * Mirrors the deterministic state machine and lexical coverage of
 * cpp-001-configurable-blink.cpp (comments, EOL continuations, #include,
 * #define, #if/#elif/#else/#endif, #pragma, setup(), and loop()) using
 * the standard Arduino core API.
 */

#include <Arduino.h>
#include <stdint.h>

// -----------------------------------------------------------------------------
// Build Profile Selection
// -----------------------------------------------------------------------------
#define BLINK_PROFILE_STANDARD 1
#define BLINK_PROFILE_INVERTED 2

// Default to standard profile if not overridden via build flags (-D)
#ifndef BLINK_ACTIVE_PROFILE
#define BLINK_ACTIVE_PROFILE BLINK_PROFILE_STANDARD
#endif

// -----------------------------------------------------------------------------
// Profile-Specific Configuration
// -----------------------------------------------------------------------------
#if BLINK_ACTIVE_PROFILE == BLINK_PROFILE_STANDARD
    #pragma message("CPP-001 (Arduino): Compiling with BLINK_PROFILE_STANDARD (Active-High, 500ms/500ms)")
    #ifdef LED_BUILTIN
        #define STATUS_LED_PIN LED_BUILTIN
    #else
        #define STATUS_LED_PIN 13U
    #endif
    #define LED_ACTIVE_LOW        0
    #define LED_INITIAL_ON        0
    #define BLINK_ON_DURATION_MS  500UL
    #define BLINK_OFF_DURATION_MS 500UL
#elif BLINK_ACTIVE_PROFILE == BLINK_PROFILE_INVERTED
    #pragma message("CPP-001 (Arduino): Compiling with BLINK_PROFILE_INVERTED (Active-Low, 200ms/800ms)")
    #define STATUS_LED_PIN        2U
    #define LED_ACTIVE_LOW        1
    #define LED_INITIAL_ON        0
    #define BLINK_ON_DURATION_MS  200UL
    #define BLINK_OFF_DURATION_MS 800UL
#else
    #error "Invalid BLINK_ACTIVE_PROFILE: select BLINK_PROFILE_STANDARD (1) or BLINK_PROFILE_INVERTED (2)."
#endif

/* Function-like macro with explicit EOL line continuation
   to map a logical LED state to an Arduino GPIO level (HIGH / LOW). */
#define RESOLVE_ARDUINO_LEVEL(is_on, active_low) \
    (((is_on) != ((active_low) != 0))            \
        ? HIGH                                   \
        : LOW)

// -----------------------------------------------------------------------------
// Application State
// -----------------------------------------------------------------------------
struct BlinkState {
    bool     led_on;
    uint32_t last_transition_ms;
    uint32_t active_interval_ms;
};

static BlinkState g_blink = {
    false,
    0UL,
    0UL
};

static inline uint32_t duration_for_state(bool is_on) {
    return is_on ? BLINK_ON_DURATION_MS : BLINK_OFF_DURATION_MS;
}

static void apply_led_output(bool is_on) {
    const uint8_t level = static_cast<uint8_t>(RESOLVE_ARDUINO_LEVEL(is_on, LED_ACTIVE_LOW));
    digitalWrite(static_cast<uint8_t>(STATUS_LED_PIN), level);
}

// -----------------------------------------------------------------------------
// Arduino Entry Points (Deterministic Setup / Non-Blocking Loop)
// -----------------------------------------------------------------------------
void setup() {
    pinMode(static_cast<uint8_t>(STATUS_LED_PIN), OUTPUT);

    g_blink.led_on             = (LED_INITIAL_ON != 0);
    g_blink.last_transition_ms = millis();
    g_blink.active_interval_ms = duration_for_state(g_blink.led_on);

    // Commit deterministic initial GPIO level at t = t0
    apply_led_output(g_blink.led_on);
}

void loop() {
    const uint32_t now_ms     = millis();
    const uint32_t elapsed_ms = now_ms - g_blink.last_transition_ms;

    // Restart from the actual transition so late scans never shorten the next phase.
    if (elapsed_ms >= g_blink.active_interval_ms) {
        g_blink.led_on             = !g_blink.led_on;
        g_blink.last_transition_ms = now_ms;
        g_blink.active_interval_ms = duration_for_state(g_blink.led_on);

        apply_led_output(g_blink.led_on);
    }
}
