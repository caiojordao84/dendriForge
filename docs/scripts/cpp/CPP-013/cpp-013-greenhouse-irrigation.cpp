/**
 * @file cpp-013-greenhouse-irrigation.cpp
 * @brief Platform-agnostic greenhouse irrigation by clock and timer (CPP-013).
 *
 * Demonstrates lexical coverage of for, while, do..while, break, continue,
 * grouped cases, calendar wrap (midnight and month-end), and strict lock
 * priorities (P1 critical fault > P2 cancel > P3a frost > P3b rain >
 * P4 maintenance). Exactly one zone is active per time slot; the pump runs
 * only when a zone is active and no critical fault exists.
 */

#include <cstdint>
#include <cstddef>

// -----------------------------------------------------------------------------
// Configuration
// -----------------------------------------------------------------------------
namespace cfg {

constexpr uint8_t  NUM_ZONES        = 4U;
constexpr uint16_t MINS_PER_DAY     = 1440U;

// Calendar profile parameters (set by month profile)
constexpr uint16_t DEFAULT_ZONE_DURATION = 15U;  // minutes per zone
constexpr uint16_t DEFAULT_TOTAL_DURATION = 60U; // Zone_Duration * NUM_ZONES

} // namespace cfg

// -----------------------------------------------------------------------------
// Platform-Agnostic Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

// Calendar input (read once per scan)
struct Calendar {
    uint8_t month;   // 1..12
    uint8_t day;     // 1..31
    uint8_t hour;    // 0..23
    uint8_t minute;  // 0..59
};
Calendar calendar_read();

// Safety / operator / environmental inputs (LOW = asserted, INPUT_PULLUP)
bool     emergency_stop_read(); // NF: LOW = OK, HIGH = fault
bool     tank_low_level_read(); // TRUE when tank empty
bool     cancel_pb_read();      // NO: LOW = pressed
bool     rain_sensor_read();    // TRUE when rain detected
bool     frost_sensor_read();   // TRUE when temp < 2 C
bool     zone_maintenance_read(uint8_t zone); // TRUE if zone under maintenance

// Outputs
void     main_pump_write(bool on);
void     zone_valve_write(uint8_t zone, bool on);
void     alarm_light_write(bool on);
void     blocked_light_write(bool on);
void     end_timestamp_write(uint8_t month, uint8_t day,
                             uint8_t hour, uint8_t minute);

uint32_t uptime_ms();

} // namespace hal

// -----------------------------------------------------------------------------
// Irrigation State
// -----------------------------------------------------------------------------
namespace app {

struct IrrigationState {
    // Calendar profile
    uint16_t start_min;
    uint8_t  zone_duration;
    uint16_t total_duration;
    uint8_t  days_in_month;

    // Window calculation
    uint16_t now_min;
    uint16_t end_min_raw;
    uint16_t end_min_wrap;
    uint16_t elapsed_min;
    uint16_t remaining_min;
    bool     in_window;

    // Cancellation and priority flags
    bool     window_cancelled;
    bool     critical_fault;
    bool     system_ready;
    bool     any_zone_active;

    // Loop indices / auxiliaries
    uint8_t  slot_index;
    uint8_t  check_pass;

    // Outputs
    bool     main_pump;
    bool     zone_valve[cfg::NUM_ZONES];
    bool     alarm_light;
    bool     blocked_light;
    uint8_t  end_month;
    uint8_t  end_day;
    uint8_t  end_hour;
    uint8_t  end_minute;
};

static IrrigationState g_irr = {};

// -----------------------------------------------------------------------------
// Calendar profile selection by month (switch / case)
// -----------------------------------------------------------------------------

static void select_calendar_profile(uint8_t month, IrrigationState& irr) {
    switch (month) {
        case 12U:
        case 1U:
        case 2U:  // Winter: midday irrigation
            irr.start_min     = 12U * 60U + 0U; // 12:00
            irr.zone_duration = 10U;
            break;
        case 3U:
        case 4U:
        case 5U:  // Spring: morning irrigation
            irr.start_min     = 6U * 60U + 30U; // 06:30
            irr.zone_duration = 20U;
            break;
        case 6U:
        case 7U:
        case 8U:  // Summer: night irrigation with midnight wrap
            irr.start_min     = 23U * 60U + 40U; // 23:40
            irr.zone_duration = 15U;
            break;
        case 9U:
        case 10U:
        case 11U: // Autumn: reduced morning irrigation
            irr.start_min     = 7U * 60U + 0U;  // 07:00
            irr.zone_duration = 15U;
            break;
        default:  // Fallback
            irr.start_min     = 7U * 60U + 0U;
            irr.zone_duration = 10U;
            break;
    }
}

// Days in current month for calendar wrap
static uint8_t days_in_month(uint8_t month) {
    switch (month) {
        case 2U:  return 28U;
        case 4U:
        case 6U:
        case 9U:
        case 11U: return 30U;
        default:  return 31U;
    }
}

// -----------------------------------------------------------------------------
// Window calculation with midnight wrap
// -----------------------------------------------------------------------------

static void compute_window(IrrigationState& irr) {
    irr.total_duration  = static_cast<uint16_t>(irr.zone_duration) *
                          static_cast<uint16_t>(cfg::NUM_ZONES);
    irr.now_min         = static_cast<uint16_t>(
                              hal::calendar_read().hour * 60U +
                              hal::calendar_read().minute);
    irr.end_min_raw     = irr.start_min + irr.total_duration;
    irr.end_min_wrap    = static_cast<uint16_t>(irr.end_min_raw %
                                                cfg::MINS_PER_DAY);

    if (irr.end_min_raw <= cfg::MINS_PER_DAY) {
        // Normal same-day window
        irr.in_window = (irr.now_min >= irr.start_min) &&
                        (irr.now_min < irr.end_min_raw);
    } else {
        // Midnight-wrapping window
        irr.in_window = (irr.now_min >= irr.start_min) ||
                        (irr.now_min < irr.end_min_wrap);
    }

    // Elapsed minutes inside the active window
    if (irr.in_window) {
        if (irr.now_min >= irr.start_min) {
            irr.elapsed_min = irr.now_min - irr.start_min;
        } else {
            irr.elapsed_min = static_cast<uint16_t>(
                cfg::MINS_PER_DAY - irr.start_min + irr.now_min);
        }
    } else {
        irr.elapsed_min = 0U;
    }
}

// -----------------------------------------------------------------------------
// End timestamp with full calendar wrap (minute -> hour -> day -> month)
// -----------------------------------------------------------------------------

static void compute_end_timestamp(IrrigationState& irr) {
    irr.end_hour   = static_cast<uint8_t>(irr.end_min_wrap / 60U);
    irr.end_minute = static_cast<uint8_t>(irr.end_min_wrap % 60U);
    irr.end_day    = hal::calendar_read().day;
    irr.end_month  = hal::calendar_read().month;

    if (irr.end_min_raw >= cfg::MINS_PER_DAY) {
        // Only advance the day if we are still on the same day as the start.
        // If now_min < start_min, we have already passed midnight and the
        // current day is already the end day.
        if (irr.now_min >= irr.start_min) {
            irr.end_day = static_cast<uint8_t>(
                static_cast<uint16_t>(irr.end_day) + 1U);
        }
        if (irr.end_day > irr.days_in_month) {
            irr.end_day   = 1U;
            irr.end_month = static_cast<uint8_t>(
                static_cast<uint16_t>(irr.end_month) + 1U);
            if (irr.end_month > 12U) {
                irr.end_month = 1U;
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Window cancellation latch (resets automatically outside the window)
// -----------------------------------------------------------------------------

static void update_cancellation(IrrigationState& irr) {
    if (!irr.in_window) {
        irr.window_cancelled = false;
    } else if (hal::cancel_pb_read()) {
        irr.window_cancelled = true;
    }
}

// -----------------------------------------------------------------------------
// Pre-run safety check (REPEAT..UNTIL -> do..while with inverted condition)
// -----------------------------------------------------------------------------

static void safety_check(IrrigationState& irr) {
    irr.check_pass   = 0U;
    irr.system_ready = false;

    do {
        irr.critical_fault = !hal::emergency_stop_read() ||
                             hal::tank_low_level_read();
        if (!irr.critical_fault) {
            irr.system_ready = true;
        }
        ++irr.check_pass;
    } while (!irr.critical_fault && irr.check_pass < 1U);
}

// -----------------------------------------------------------------------------
// Determine active zone time slot using WHILE
// -----------------------------------------------------------------------------

static void compute_slot(IrrigationState& irr) {
    irr.slot_index  = 0U;
    irr.remaining_min = irr.elapsed_min;

    while ((irr.remaining_min >= irr.zone_duration) &&
           (irr.slot_index < cfg::NUM_ZONES)) {
        irr.remaining_min = static_cast<uint16_t>(
            irr.remaining_min - irr.zone_duration);
        ++irr.slot_index;
    }
}

// -----------------------------------------------------------------------------
// Zone scheduling with strict lock priorities (FOR + break + continue)
// -----------------------------------------------------------------------------

static void schedule_zones(IrrigationState& irr) {
    // Reset all valves before evaluating priorities
    for (uint8_t i = 0U; i < cfg::NUM_ZONES; ++i) {
        irr.zone_valve[i] = false;
    }

    irr.any_zone_active = false;
    irr.alarm_light     = irr.critical_fault;
    irr.blocked_light   = false;

    if (!irr.in_window) {
        return;
    }

    for (uint8_t i = 0U; i < cfg::NUM_ZONES; ++i) {
        // Priority 1: Critical safety -> immediate abort (break)
        if (irr.critical_fault) {
            break;
        }

        // Priority 2: Operator cancel -> immediate abort (break)
        if (irr.window_cancelled) {
            irr.blocked_light = true;
            break;
        }

        // Priority 3a: Frost blocks all zones -> immediate abort (break)
        if (hal::frost_sensor_read()) {
            irr.blocked_light = true;
            break;
        }

        // Priority 3b: Rain blocks only outdoor zones (2 and 3) -> skip zone (continue)
        if (hal::rain_sensor_read() && (i >= 2U)) {
            irr.blocked_light = true;
            continue;
        }

        // Priority 4: Individual zone maintenance -> skip zone (continue)
        if (hal::zone_maintenance_read(i)) {
            continue;
        }

        // Activate only the zone matching the current time slot
        if (irr.system_ready && (i == irr.slot_index)) {
            irr.zone_valve[i]   = true;
            irr.any_zone_active = true;
        }
    }
}

// -----------------------------------------------------------------------------
// Main pump output
// -----------------------------------------------------------------------------

static void compute_outputs(IrrigationState& irr) {
    irr.main_pump = irr.any_zone_active && !irr.critical_fault;

    hal::main_pump_write(irr.main_pump);
    for (uint8_t i = 0U; i < cfg::NUM_ZONES; ++i) {
        hal::zone_valve_write(i, irr.zone_valve[i]);
    }
    hal::alarm_light_write(irr.alarm_light);
    hal::blocked_light_write(irr.blocked_light);
    hal::end_timestamp_write(irr.end_month, irr.end_day,
                             irr.end_hour, irr.end_minute);
}

// -----------------------------------------------------------------------------
// Public API
// -----------------------------------------------------------------------------

static void irrigation_init() {
    g_irr = IrrigationState{};
    g_irr.start_min     = 7U * 60U + 0U;
    g_irr.zone_duration = 10U;
    g_irr.total_duration = 60U;
    g_irr.days_in_month = 31U;
    g_irr.end_month     = 1U;
    g_irr.end_day       = 1U;
    g_irr.end_hour      = 0U;
    g_irr.end_minute    = 0U;

    hal::main_pump_write(false);
    for (uint8_t i = 0U; i < cfg::NUM_ZONES; ++i) {
        hal::zone_valve_write(i, false);
    }
    hal::alarm_light_write(false);
    hal::blocked_light_write(false);
    hal::end_timestamp_write(1U, 1U, 0U, 0U);
}

static void irrigation_step() {
    const hal::Calendar cal = hal::calendar_read();

    // 1. Calendar profile by month
    select_calendar_profile(cal.month, g_irr);
    g_irr.days_in_month = days_in_month(cal.month);

    // 2. Window calculation with midnight wrap
    compute_window(g_irr);

    // 3. End timestamp with calendar wrap
    compute_end_timestamp(g_irr);

    // 4. Cancellation latch
    update_cancellation(g_irr);

    // 5. Safety check (do..while)
    safety_check(g_irr);

    // 6. Active zone slot (while)
    compute_slot(g_irr);

    // 7. Zone scheduling (for + break + continue)
    schedule_zones(g_irr);

    // 8. Outputs
    compute_outputs(g_irr);
}

} // namespace app

// -----------------------------------------------------------------------------
// Entry Points
// -----------------------------------------------------------------------------

void setup() {
    app::irrigation_init();
}

void loop() {
    app::irrigation_step();
}
