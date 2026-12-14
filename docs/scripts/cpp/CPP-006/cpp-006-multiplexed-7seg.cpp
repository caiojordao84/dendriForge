/**
 * @file cpp-006-multiplexed-7seg.cpp
 * @brief Platform-agnostic multiplexed 7-segment display driver (CPP-006).
 *
 * Demonstrates lexical coverage of bitmasks, bit shifts (<<, >>), bitwise
 * operators (&, |, ^, ~), compile-time constants, and pin lookup tables.
 * Drives a 4-digit multiplexed display with anti-ghosting blanking, 0..9
 * digit encoding, and a non-blocking warning indicator for invalid digits.
 */

#include <cstdint>

// -----------------------------------------------------------------------------
// Pin Lookup Tables, Bitmasks & Timing Constants
// -----------------------------------------------------------------------------
namespace cfg {

constexpr uint8_t  NUM_SEGMENTS        = 8U;    // A, B, C, D, E, F, G, DP
constexpr uint8_t  NUM_DIGITS          = 4U;
constexpr uint8_t  MAX_VALID_DIGIT     = 9U;
constexpr uint8_t  INVALID_DIGIT_CODE  = 0xFFU;

// Pin tables: [0..6] = A..G, [7] = DP
constexpr uint8_t  SEGMENT_PINS[NUM_SEGMENTS] = {2U, 3U, 4U, 5U, 6U, 7U, 8U, 9U};
constexpr uint8_t  DIGIT_PINS[NUM_DIGITS]     = {10U, 11U, 12U, 13U};
constexpr uint8_t  PIN_WARN_LED               = 14U;

// Polarity configuration (false = Common Cathode, true = Common Anode)
#ifndef DISPLAY_COMMON_ANODE
#define DISPLAY_COMMON_ANODE 0
#endif
static_assert(DISPLAY_COMMON_ANODE == 0 || DISPLAY_COMMON_ANODE == 1,
              "DISPLAY_COMMON_ANODE must be 0 or 1");
constexpr bool COMMON_ANODE = DISPLAY_COMMON_ANODE != 0;

// Segment bitmasks: bit0=A, bit1=B, bit2=C, bit3=D, bit4=E, bit5=F, bit6=G, bit7=DP
constexpr uint8_t  SEG_MASK_DP         = static_cast<uint8_t>(1U << 7U);
constexpr uint8_t  SEG_MASK_INVALID    = 0b0100'0000U; // Segment G ('-')
constexpr uint8_t  SEG_MASK_BLANK      = 0b0000'0000U;

constexpr uint8_t  DIGIT_LUT[10] = {
    0b0011'1111U, // 0: A B C D E F       (0x3F)
    0b0000'0110U, // 1: B C               (0x06)
    0b0101'1011U, // 2: A B D E G         (0x5B)
    0b0100'1111U, // 3: A B C D G         (0x4F)
    0b0110'0110U, // 4: B C F G           (0x66)
    0b0110'1101U, // 5: A C D F G         (0x6D)
    0b0111'1101U, // 6: A C D E F G       (0x7D)
    0b0000'0111U, // 7: A B C             (0x07)
    0b0111'1111U, // 8: A B C D E F G     (0x7F)
    0b0110'1111U  // 9: A B C D F G       (0x6F)
};

// Non-blocking timing intervals
constexpr uint32_t REFRESH_PERIOD_MS   = 4UL;   // 250 Hz digit scan (62.5 Hz full frame)
constexpr uint32_t WARN_HOLD_MS        = 200UL; // Non-blocking invalid-digit warning pulse
constexpr uint32_t DEMO_FRAME_MS = 1000UL;
constexpr uint8_t DEMO_FRAMES[3][NUM_DIGITS] = {
    {0U, 1U, 2U, 3U},
    {4U, 5U, 6U, 7U},
    {8U, 9U, INVALID_DIGIT_CODE, 0U}
};

} // namespace cfg

// -----------------------------------------------------------------------------
// Platform-Agnostic Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

void     gpio_set_output(uint8_t pin);
void     gpio_write(uint8_t pin, bool level);
uint32_t uptime_ms();

} // namespace hal

// -----------------------------------------------------------------------------
// Multiplexed 7-Segment Display Driver
// -----------------------------------------------------------------------------
namespace app {

struct DisplayState {
    uint8_t  digits[cfg::NUM_DIGITS];
    uint8_t  dp_mask;            // Bit i enables decimal point on digit i
    uint8_t  active_digit;       // Currently scanned digit index [0..3]
    uint8_t  last_segment_mask;  // Last physical segment mask written
    uint8_t  last_digit_mask;    // Last physical digit-select mask written
    uint32_t last_refresh_ms;
    bool     warn_active;
    uint32_t warn_start_ms;
    uint32_t invalid_digit_count;
};

static DisplayState g_disp = {
    {0U, 1U, 2U, 3U},
    0U,
    0U,
    0U,
    0U,
    0UL,
    false,
    0UL,
    0UL
};

static uint8_t g_demo_frame = 0U;
static uint32_t g_demo_changed_ms = 0UL;

static inline uint8_t encode_digit(uint8_t value, bool with_dp) {
    uint8_t mask = (value <= cfg::MAX_VALID_DIGIT)
        ? cfg::DIGIT_LUT[value]
        : cfg::SEG_MASK_INVALID;

    if (with_dp) {
        mask = static_cast<uint8_t>(mask | cfg::SEG_MASK_DP);
    }
    return mask;
}

static void write_digit_select_mask(uint8_t logical_enable_mask) {
    // Common cathode: digit select is active-low (~mask); common anode: active-high
    const uint8_t phys_mask = cfg::COMMON_ANODE
        ? logical_enable_mask
        : static_cast<uint8_t>(~logical_enable_mask);

    g_disp.last_digit_mask = static_cast<uint8_t>(phys_mask & 0x0FU);

    for (uint8_t d = 0U; d < cfg::NUM_DIGITS; ++d) {
        const bool level = ((phys_mask >> d) & 0x01U) != 0U;
        hal::gpio_write(cfg::DIGIT_PINS[d], level);
    }
}

static void write_segment_mask(uint8_t logical_seg_mask) {
    // Common anode: segments are active-low (XOR with 0xFF); common cathode: active-high
    const uint8_t phys_mask = cfg::COMMON_ANODE
        ? static_cast<uint8_t>(logical_seg_mask ^ 0xFFU)
        : logical_seg_mask;

    g_disp.last_segment_mask = phys_mask;

    for (uint8_t s = 0U; s < cfg::NUM_SEGMENTS; ++s) {
        const bool level = ((phys_mask >> s) & 0x01U) != 0U;
        hal::gpio_write(cfg::SEGMENT_PINS[s], level);
    }
}

static void set_digit(uint8_t pos, uint8_t value, bool dp_on, uint32_t now_ms) {
    if (pos >= cfg::NUM_DIGITS) {
        g_disp.warn_active   = true;
        g_disp.warn_start_ms = now_ms;
        g_disp.invalid_digit_count++;
        return;
    }

    const uint8_t dp_bit = static_cast<uint8_t>(1U << pos);
    if (dp_on) {
        g_disp.dp_mask = static_cast<uint8_t>(g_disp.dp_mask | dp_bit);
    } else {
        g_disp.dp_mask = static_cast<uint8_t>(g_disp.dp_mask & static_cast<uint8_t>(~dp_bit));
    }

    if (value > cfg::MAX_VALID_DIGIT) {
        g_disp.digits[pos]   = cfg::INVALID_DIGIT_CODE;
        g_disp.warn_active   = true;
        g_disp.warn_start_ms = now_ms;
        g_disp.invalid_digit_count++;
    } else {
        g_disp.digits[pos] = value;
    }
}

static void show_demo_frame(uint32_t now_ms) {
    for (uint8_t digit = 0U; digit < cfg::NUM_DIGITS; ++digit) {
        const bool point = g_demo_frame == 2U && digit == 1U;
        set_digit(digit, cfg::DEMO_FRAMES[g_demo_frame][digit], point, now_ms);
    }
}

static void advance_demo(uint32_t now_ms) {
    if ((now_ms - g_demo_changed_ms) >= cfg::DEMO_FRAME_MS) {
        g_demo_changed_ms = now_ms;
        g_demo_frame = static_cast<uint8_t>((g_demo_frame + 1U) % 3U);
        show_demo_frame(now_ms);
    }
}

static void scan_next_digit() {
    // 1. Blank all digits before changing segments to prevent ghosting
    write_digit_select_mask(0x00U);

    // 2. Encode and output segments for the active digit
    const uint8_t idx     = g_disp.active_digit;
    const bool    has_dp  = ((g_disp.dp_mask >> idx) & 0x01U) != 0U;
    const uint8_t segs    = encode_digit(g_disp.digits[idx], has_dp);
    write_segment_mask(segs);

    // 3. Enable only the active digit via single-bit shift mask
    const uint8_t digit_enable = static_cast<uint8_t>(1U << idx);
    write_digit_select_mask(digit_enable);

    // 4. Advance multiplex cursor cyclically (0 -> 1 -> 2 -> 3 -> 0)
    g_disp.active_digit = static_cast<uint8_t>((idx + 1U) % cfg::NUM_DIGITS);
}

static void update_warning_indicator(uint32_t now_ms) {
    if (g_disp.warn_active) {
        if ((now_ms - g_disp.warn_start_ms) >= cfg::WARN_HOLD_MS) {
            g_disp.warn_active = false;
            hal::gpio_write(cfg::PIN_WARN_LED, false);
        } else {
            hal::gpio_write(cfg::PIN_WARN_LED, true);
        }
    } else {
        hal::gpio_write(cfg::PIN_WARN_LED, false);
    }
}

} // namespace app

// -----------------------------------------------------------------------------
// Entry Points
// -----------------------------------------------------------------------------
void setup() {
    for (uint8_t s = 0U; s < cfg::NUM_SEGMENTS; ++s) {
        hal::gpio_set_output(cfg::SEGMENT_PINS[s]);
    }
    for (uint8_t d = 0U; d < cfg::NUM_DIGITS; ++d) {
        hal::gpio_set_output(cfg::DIGIT_PINS[d]);
    }
    hal::gpio_set_output(cfg::PIN_WARN_LED);
    hal::gpio_write(cfg::PIN_WARN_LED, false);

    app::write_digit_select_mask(0x00U);
    app::write_segment_mask(cfg::SEG_MASK_BLANK);

    const uint32_t now_ms = hal::uptime_ms();
    app::g_disp.last_refresh_ms = now_ms;
    app::g_disp.active_digit = 0U;
    app::g_disp.warn_active = false;
    app::g_disp.invalid_digit_count = 0UL;
    app::g_demo_frame = 0U;
    app::g_demo_changed_ms = now_ms;
    app::show_demo_frame(now_ms);
}

void loop() {
    const uint32_t now_ms = hal::uptime_ms();
    app::advance_demo(now_ms);

    if ((now_ms - app::g_disp.last_refresh_ms) >= cfg::REFRESH_PERIOD_MS) {
        app::g_disp.last_refresh_ms = now_ms;
        app::scan_next_digit();
    }

    app::update_warning_indicator(now_ms);
}
