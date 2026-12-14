/**
 * @file cpp-001-configurable-blink.cpp
 * @brief Platform-agnostic configurable LED blink controller (CPP-001).
 *
 * Demonstrates lexical coverage of single-line/block comments, EOL continuations,
 * preprocessor directives (#include, #define, #if/#elif/#else/#endif, #pragma),
 * and deterministic setup()/loop() execution across two build configurations.
 */

#include <cstdint>

// -----------------------------------------------------------------------------
// Build Profile Selection
// -----------------------------------------------------------------------------
#define BLINK_PROFILE_STANDARD 1
#define BLINK_PROFILE_INVERTED 2

// Default to standard profile if not overridden by compiler flags (-D)
#ifndef BLINK_ACTIVE_PROFILE
#define BLINK_ACTIVE_PROFILE BLINK_PROFILE_STANDARD
#endif

// -----------------------------------------------------------------------------
// Profile-Specific Configuration
// -----------------------------------------------------------------------------
#if BLINK_ACTIVE_PROFILE == BLINK_PROFILE_STANDARD
#pragma message("CPP-001: Compiling with BLINK_PROFILE_STANDARD (Active-High, 500ms/500ms)")
#define STATUS_LED_PIN        13U
#define LED_ACTIVE_LOW        0
#define LED_INITIAL_ON        0
#define BLINK_ON_DURATION_MS  500U
#define BLINK_OFF_DURATION_MS 500U
#elif BLINK_ACTIVE_PROFILE == BLINK_PROFILE_INVERTED
#pragma message("CPP-001: Compiling with BLINK_PROFILE_INVERTED (Active-Low, 200ms/800ms)")
#define STATUS_LED_PIN        2U
#define LED_ACTIVE_LOW        1
#define LED_INITIAL_ON        0
#define BLINK_ON_DURATION_MS  200U
#define BLINK_OFF_DURATION_MS 800U
#else
#error "Invalid BLINK_ACTIVE_PROFILE: select BLINK_PROFILE_STANDARD (1) or BLINK_PROFILE_INVERTED (2)."
#endif

/* Function-like macro with explicit EOL line continuation
 *  to map a logical LED state to a physical GPIO level. */
#define RESOLVE_GPIO_LEVEL(is_on, active_low) \
(((is_on) != ((active_low) != 0))         \
? hal::PinLevel::High                 \
: hal::PinLevel::Low)

// -----------------------------------------------------------------------------
// Platform-Agnostic Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

    enum class PinMode : uint8_t {
        Input  = 0U,
        Output = 1U
    };

    enum class PinLevel : uint8_t {
        Low  = 0U,
        High = 1U
    };

    // Target-specific hooks (implemented by MCU SDK, RTOS, or simulator runtime)
    void     gpio_set_mode(uint8_t pin, PinMode mode);
    void     gpio_write(uint8_t pin, PinLevel level);
    uint32_t uptime_ms();

} // namespace hal

// -----------------------------------------------------------------------------
// Application State
// -----------------------------------------------------------------------------
namespace app {

    struct BlinkState {
        bool     led_on;
        uint32_t last_transition_ms;
        uint32_t active_interval_ms;
    };

    static BlinkState g_blink = {
        false,
        0U,
        0U
    };

    static inline uint32_t duration_for_state(bool is_on) {
        return is_on ? BLINK_ON_DURATION_MS : BLINK_OFF_DURATION_MS;
    }

    static void apply_led_output(bool is_on) {
        const hal::PinLevel level = RESOLVE_GPIO_LEVEL(is_on, LED_ACTIVE_LOW);
        hal::gpio_write(static_cast<uint8_t>(STATUS_LED_PIN), level);
    }

} // namespace app

// -----------------------------------------------------------------------------
// Entry Points (Deterministic Setup / Non-Blocking Loop)
// -----------------------------------------------------------------------------
void setup() {
    hal::gpio_set_mode(static_cast<uint8_t>(STATUS_LED_PIN), hal::PinMode::Output);

    app::g_blink.led_on             = (LED_INITIAL_ON != 0);
    app::g_blink.last_transition_ms = hal::uptime_ms();
    app::g_blink.active_interval_ms = app::duration_for_state(app::g_blink.led_on);

    // Commit deterministic initial GPIO level at t = t0
    app::apply_led_output(app::g_blink.led_on);
}

void loop() {
    const uint32_t now_ms     = hal::uptime_ms();
    const uint32_t elapsed_ms = now_ms - app::g_blink.last_transition_ms;

    // Restart from the actual transition so late scans never shorten the next phase.
    if (elapsed_ms >= app::g_blink.active_interval_ms) {
        app::g_blink.led_on             = !app::g_blink.led_on;
        app::g_blink.last_transition_ms = now_ms;
        app::g_blink.active_interval_ms = app::duration_for_state(app::g_blink.led_on);

        app::apply_led_output(app::g_blink.led_on);
    }
}
