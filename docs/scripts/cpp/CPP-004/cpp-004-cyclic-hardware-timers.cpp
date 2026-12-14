/**
 * @file cpp-004-cyclic-hardware-timers.cpp
 * @brief Platform-agnostic hardware ISR tick and IEC 61131-3 timers (CPP-004).
 *
 * Demonstrates lexical coverage of arithmetic expressions, operator precedence,
 * time/frequency unit conversions, hardware ISR with volatile state, atomic
 * tick snapshots, and TON/TOF/TP function blocks with cancellation and latency
 * tracking against fixed input edges.
 */

#include <cstdint>

// -----------------------------------------------------------------------------
// Clock Units, Arithmetic Precedence & Timer Presets
// -----------------------------------------------------------------------------
namespace cfg {

// Hardware timer clock base and prescaler
constexpr uint32_t SYS_CLK_HZ        = 16'000'000UL;
constexpr uint32_t TIMER_PRESCALER   = 64UL;
constexpr uint32_t MS_PER_SEC        = 1000UL;
constexpr uint32_t US_PER_MS         = 1000UL;
constexpr uint32_t TICK_FREQ_HZ      = 1000UL; // 1 ms hardware tick

// Arithmetic precedence: division before subtraction; parentheses enforce order
constexpr uint32_t TIMER_CLK_HZ      = SYS_CLK_HZ / TIMER_PRESCALER;
constexpr uint32_t TIMER_RELOAD_VAL  = TIMER_CLK_HZ / TICK_FREQ_HZ - 1UL;
constexpr uint32_t TICK_PERIOD_US    = US_PER_MS * MS_PER_SEC / TICK_FREQ_HZ;
constexpr uint32_t REMAINDER_TICKS   = TIMER_CLK_HZ % TICK_FREQ_HZ;

// IEC 61131-3 timer presets (in milliseconds)
constexpr uint32_t PT_TON_MS         = 300UL;
constexpr uint32_t PT_TOF_MS         = 400UL;
constexpr uint32_t PT_TP_MS          = 250UL;

// Logical I/O pins
constexpr uint8_t  PIN_IN_CMD        = 4U;
constexpr uint8_t  PIN_OUT_TON       = 10U;
constexpr uint8_t  PIN_OUT_TOF       = 11U;
constexpr uint8_t  PIN_OUT_TP        = 12U;

} // namespace cfg

// -----------------------------------------------------------------------------
// Platform-Agnostic Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

void hw_timer_init(uint32_t reload_ticks);
bool irq_disable(); // Return whether interrupts were enabled.
void irq_restore(bool was_enabled);
bool gpio_read(uint8_t pin);
void gpio_write(uint8_t pin, bool level);

} // namespace hal

// -----------------------------------------------------------------------------
// Hardware Timer ISR & Volatile Shared State
// -----------------------------------------------------------------------------
namespace isr {

volatile uint32_t g_tick_ms      = 0UL;
volatile uint32_t g_isr_overruns = 0UL;
volatile bool     g_tick_pending = false;

// Hardware timer interrupt service routine (invoked every 1 ms)
extern "C" void hw_timer_isr() {
    g_tick_ms = g_tick_ms + 1UL;
    if (g_tick_pending) {
        g_isr_overruns = g_isr_overruns + 1UL;
    }
    g_tick_pending = true;
}

static uint32_t read_tick_atomic(bool& had_tick) {
    const bool was_enabled = hal::irq_disable();
    const uint32_t snap = g_tick_ms;
    had_tick            = g_tick_pending;
    g_tick_pending      = false;
    hal::irq_restore(was_enabled);
    return snap;
}

} // namespace isr

// -----------------------------------------------------------------------------
// IEC 61131-3 Standard Timer Function Blocks (TON, TOF, TP)
// -----------------------------------------------------------------------------
namespace plc {

struct TON {
    uint32_t pt_ms;
    uint32_t et_ms;
    uint32_t start_ms;
    bool     q;
    bool     running;

    void update(bool in, uint32_t now_ms) {
        if (!in) {
            // Immediate reset / cancellation if IN drops before PT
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
            // Active input cancels any pending off-delay
            q       = true;
            timing  = false;
            et_ms   = 0UL;
        } else {
            if (prev_in) {
                // Falling edge starts off-delay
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
                // Rising edge starts non-retriggerable pulse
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

} // namespace plc

// -----------------------------------------------------------------------------
// Application State & Cyclic Execution
// -----------------------------------------------------------------------------
namespace app {

struct TimingDiagnostics {
    uint32_t last_scan_ms;
    uint32_t scan_interval_ms;
    uint32_t ton_fire_latency_ms;
    bool     prev_ton_q;
};

static plc::TON g_ton = {cfg::PT_TON_MS, 0UL, 0UL, false, false};
static plc::TOF g_tof = {cfg::PT_TOF_MS, 0UL, 0UL, false, false, false};
static plc::TP  g_tp  = {cfg::PT_TP_MS,  0UL, 0UL, false, false, false};

static TimingDiagnostics g_diag = {0UL, 0UL, 0UL, false};

static void run_timer_cycle(bool in_cmd, uint32_t now_ms) {
    g_diag.scan_interval_ms = now_ms - g_diag.last_scan_ms;
    g_diag.last_scan_ms    = now_ms;

    g_ton.update(in_cmd, now_ms);
    g_tof.update(in_cmd, now_ms);
    g_tp.update(in_cmd, now_ms);

    // Measure firing latency when TON transitions from false -> true
    if (g_ton.q && !g_diag.prev_ton_q) {
        const uint32_t expected_fire_ms = g_ton.start_ms + g_ton.pt_ms;
        g_diag.ton_fire_latency_ms      = now_ms - expected_fire_ms;
    }
    g_diag.prev_ton_q = g_ton.q;

    hal::gpio_write(cfg::PIN_OUT_TON, g_ton.q);
    hal::gpio_write(cfg::PIN_OUT_TOF, g_tof.q);
    hal::gpio_write(cfg::PIN_OUT_TP,  g_tp.q);
}

} // namespace app

// -----------------------------------------------------------------------------
// Entry Points
// -----------------------------------------------------------------------------
void setup() {
    hal::hw_timer_init(cfg::TIMER_RELOAD_VAL);
    hal::gpio_write(cfg::PIN_OUT_TON, false);
    hal::gpio_write(cfg::PIN_OUT_TOF, false);
    hal::gpio_write(cfg::PIN_OUT_TP,  false);
}

void loop() {
    bool tick_ready = false;
    const uint32_t now_ms = isr::read_tick_atomic(tick_ready);

    if (tick_ready) {
        const bool in_cmd = hal::gpio_read(cfg::PIN_IN_CMD);
        app::run_timer_cycle(in_cmd, now_ms);
    }
}
