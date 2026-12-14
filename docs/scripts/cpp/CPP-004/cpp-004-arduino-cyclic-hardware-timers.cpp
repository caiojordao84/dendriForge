/**
 * @file cpp-004-arduino-cyclic-hardware-timers.cpp
 * @brief Arduino-targeted hardware ISR tick and IEC 61131-3 timers (CPP-004).
 *
 * Mirrors the deterministic TON/TOF/TP behavior, cancellation, latency tracking,
 * and lexical coverage of cpp-004-cyclic-hardware-timers.cpp (arithmetic,
 * operator precedence, unit conversions, ISR, volatile state, and atomic reads)
 * using the Arduino core API and AVR Timer1 CTC interrupt (with non-AVR fallback).
 */

#include <Arduino.h>
#include <stdint.h>

#if defined(__AVR__)
#include <avr/interrupt.h>
#include <avr/io.h>
#include <util/atomic.h>
#endif

// -----------------------------------------------------------------------------
// Clock Units, Arithmetic Precedence & Timer Presets
// -----------------------------------------------------------------------------
#ifdef F_CPU
constexpr uint32_t SYS_CLK_HZ        = static_cast<uint32_t>(F_CPU);
#else
constexpr uint32_t SYS_CLK_HZ        = 16'000'000UL;
#endif

constexpr uint32_t TIMER_PRESCALER   = 64UL;
constexpr uint32_t MS_PER_SEC        = 1000UL;
constexpr uint32_t US_PER_MS         = 1000UL;
constexpr uint32_t TICK_FREQ_HZ      = 1000UL; // 1 ms hardware tick

// Arithmetic precedence: division before subtraction
constexpr uint32_t TIMER_CLK_HZ      = SYS_CLK_HZ / TIMER_PRESCALER;
constexpr uint32_t TIMER_RELOAD_VAL  = TIMER_CLK_HZ / TICK_FREQ_HZ - 1UL;
constexpr uint32_t TICK_PERIOD_US    = US_PER_MS * MS_PER_SEC / TICK_FREQ_HZ;
constexpr uint32_t REMAINDER_TICKS   = TIMER_CLK_HZ % TICK_FREQ_HZ;

// IEC 61131-3 timer presets (in milliseconds)
constexpr uint32_t PT_TON_MS         = 300UL;
constexpr uint32_t PT_TOF_MS         = 400UL;
constexpr uint32_t PT_TP_MS          = 250UL;

// Arduino I/O pins
constexpr uint8_t  PIN_IN_CMD        = 4U;
constexpr uint8_t  PIN_OUT_TON       = 10U;
constexpr uint8_t  PIN_OUT_TOF       = 11U;
constexpr uint8_t  PIN_OUT_TP        = 12U;

// -----------------------------------------------------------------------------
// Hardware Timer ISR & Volatile Shared State
// -----------------------------------------------------------------------------
volatile uint32_t g_tick_ms      = 0UL;
volatile uint32_t g_isr_overruns = 0UL;
volatile bool     g_tick_pending = false;

#if defined(__AVR__)
// AVR Timer1 Compare Match A ISR (1 ms tick in CTC mode)
ISR(TIMER1_COMPA_vect) {
    g_tick_ms = g_tick_ms + 1UL;
    if (g_tick_pending) {
        g_isr_overruns = g_isr_overruns + 1UL;
    }
    g_tick_pending = true;
}

static void init_hardware_timer() {
    ATOMIC_BLOCK(ATOMIC_RESTORESTATE) {
        TCCR1A = 0U;
        TCCR1B = 0U;
        TCNT1  = 0U;
        OCR1A  = static_cast<uint16_t>(TIMER_RELOAD_VAL);
        TIFR1  = static_cast<uint8_t>(1U << OCF1A);
        TIMSK1 = static_cast<uint8_t>(1U << OCIE1A);
        // CTC mode (WGM12) + prescaler 64 (CS11 | CS10).
        TCCR1B = static_cast<uint8_t>((1U << WGM12) | (1U << CS11) | (1U << CS10));
    }
}

static uint32_t read_tick_atomic(bool& had_tick) {
    uint32_t snap = 0UL;
    ATOMIC_BLOCK(ATOMIC_RESTORESTATE) {
        snap = g_tick_ms;
        had_tick = g_tick_pending;
        g_tick_pending = false;
    }
    return snap;
}
#else
// Non-AVR Arduino fallback (ESP32 / RP2040 / SAMD) using millis()
static uint32_t g_last_fallback_ms = 0UL;

static void init_hardware_timer() {
    g_last_fallback_ms = millis();
}

static uint32_t read_tick_atomic(bool& had_tick) {
    const uint32_t now_ms = millis();
    if (now_ms != g_last_fallback_ms) {
        g_last_fallback_ms = now_ms;
        had_tick           = true;
    } else {
        had_tick           = false;
    }
    return now_ms;
}
#endif

// -----------------------------------------------------------------------------
// IEC 61131-3 Standard Timer Function Blocks (TON, TOF, TP)
// -----------------------------------------------------------------------------
struct TON {
    uint32_t pt_ms;
    uint32_t et_ms;
    uint32_t start_ms;
    bool     q;
    bool     running;

    void update(bool in, uint32_t now_ms) {
        if (!in) {
            q       = false;
            running = false;
            et_ms   = 0UL;
            return;
        }

        if (!running) {
            running  = true;
            start_ms = now_ms;
            et_ms    = 0UL;
            q        = (pt_ms == 0UL);
        } else if (!q) {
            const uint32_t elapsed = now_ms - start_ms;
            if (elapsed >= pt_ms) {
                et_ms = pt_ms;
                q     = true;
            } else {
                et_ms = elapsed;
                q     = false;
            }
        }
    }
};

struct TOF {
    uint32_t pt_ms;
    uint32_t et_ms;
    uint32_t start_ms;
    bool     q;
    bool     prev_in;
    bool     timing;

    void update(bool in, uint32_t now_ms) {
        if (in) {
            q      = true;
            timing = false;
            et_ms  = 0UL;
        } else {
            if (prev_in) {
                timing   = true;
                start_ms = now_ms;
                et_ms    = 0UL;
                q        = (pt_ms > 0UL);
            } else if (timing) {
                const uint32_t elapsed = now_ms - start_ms;
                if (elapsed >= pt_ms) {
                    et_ms  = pt_ms;
                    q      = false;
                    timing = false;
                } else {
                    et_ms = elapsed;
                    q     = true;
                }
            } else {
                q = false;
            }
        }
        prev_in = in;
    }
};

struct TP {
    uint32_t pt_ms;
    uint32_t et_ms;
    uint32_t start_ms;
    bool     q;
    bool     prev_in;
    bool     running;

    void update(bool in, uint32_t now_ms) {
        if (!running) {
            if (in && !prev_in && (pt_ms > 0UL)) {
                running  = true;
                start_ms = now_ms;
                et_ms    = 0UL;
                q        = true;
            } else if (!in) {
                et_ms = 0UL;
                q     = false;
            }
        } else {
            const uint32_t elapsed = now_ms - start_ms;
            if (elapsed >= pt_ms) {
                et_ms   = in ? pt_ms : 0UL;
                q       = false;
                running = false;
            } else {
                et_ms = elapsed;
                q     = true;
            }
        }
        prev_in = in;
    }
};

// -----------------------------------------------------------------------------
// Application State & Cyclic Execution
// -----------------------------------------------------------------------------
struct TimingDiagnostics {
    uint32_t last_scan_ms;
    uint32_t scan_interval_ms;
    uint32_t ton_fire_latency_ms;
    bool     prev_ton_q;
};

static TON g_ton = {PT_TON_MS, 0UL, 0UL, false, false};
static TOF g_tof = {PT_TOF_MS, 0UL, 0UL, false, false, false};
static TP  g_tp  = {PT_TP_MS,  0UL, 0UL, false, false, false};

static TimingDiagnostics g_diag = {0UL, 0UL, 0UL, false};

static void run_timer_cycle(bool in_cmd, uint32_t now_ms) {
    g_diag.scan_interval_ms = now_ms - g_diag.last_scan_ms;
    g_diag.last_scan_ms    = now_ms;

    g_ton.update(in_cmd, now_ms);
    g_tof.update(in_cmd, now_ms);
    g_tp.update(in_cmd, now_ms);

    if (g_ton.q && !g_diag.prev_ton_q) {
        const uint32_t expected_fire_ms = g_ton.start_ms + g_ton.pt_ms;
        g_diag.ton_fire_latency_ms      = now_ms - expected_fire_ms;
    }
    g_diag.prev_ton_q = g_ton.q;

    digitalWrite(PIN_OUT_TON, g_ton.q ? HIGH : LOW);
    digitalWrite(PIN_OUT_TOF, g_tof.q ? HIGH : LOW);
    digitalWrite(PIN_OUT_TP,  g_tp.q  ? HIGH : LOW);
}

// -----------------------------------------------------------------------------
// Arduino Entry Points
// -----------------------------------------------------------------------------
void setup() {
    pinMode(PIN_IN_CMD,  INPUT_PULLUP);
    pinMode(PIN_OUT_TON, OUTPUT);
    pinMode(PIN_OUT_TOF, OUTPUT);
    pinMode(PIN_OUT_TP,  OUTPUT);

    digitalWrite(PIN_OUT_TON, LOW);
    digitalWrite(PIN_OUT_TOF, LOW);
    digitalWrite(PIN_OUT_TP,  LOW);

    init_hardware_timer();
}

void loop() {
    bool tick_ready = false;
    const uint32_t now_ms = read_tick_atomic(tick_ready);

    if (tick_ready) {
        // Active-low button with INPUT_PULLUP: LOW means command active
        const bool in_cmd = (digitalRead(PIN_IN_CMD) == LOW);
        run_timer_cycle(in_cmd, now_ms);
    }
}
