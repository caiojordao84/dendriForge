/**
 * @file cpp-013-arduino-greenhouse-irrigation.cpp
 * @brief Arduino-targeted greenhouse irrigation by clock and timer (CPP-013).
 *
 * Mirrors the deterministic for, while, do..while, break, continue, grouped
 * cases, calendar wrap (midnight and month-end), and strict lock priorities
 * of cpp-013-greenhouse-irrigation.cpp using the Arduino core API.
 *
 * Calendar inputs are simulated via globals (settable for testing); safety and
 * environmental inputs are read from digital pins (INPUT_PULLUP, LOW =
 * asserted). Outputs drive digital pins.
 */

#include <Arduino.h>
#include <stdint.h>
#include <stddef.h>

// -----------------------------------------------------------------------------
// Hardware Pins & Configuration
// -----------------------------------------------------------------------------
constexpr uint8_t  PIN_EMERGENCY_STOP = 2U;  // NF: LOW = OK, HIGH = fault
constexpr uint8_t  PIN_TANK_LOW       = 3U;  // HIGH = tank empty
constexpr uint8_t  PIN_CANCEL_PB      = 4U;  // NO: LOW = pressed
constexpr uint8_t  PIN_RAIN_SENSOR    = 5U;  // HIGH = rain detected
constexpr uint8_t  PIN_FROST_SENSOR   = 6U;  // HIGH = temp < 2 C
constexpr uint8_t  PIN_MAINT_Z0       = 7U;  // HIGH = zone 0 maintenance
constexpr uint8_t  PIN_MAINT_Z1       = 8U;  // HIGH = zone 1 maintenance
constexpr uint8_t  PIN_MAINT_Z2       = 9U;  // HIGH = zone 2 maintenance
constexpr uint8_t  PIN_MAINT_Z3       = 10U; // HIGH = zone 3 maintenance

constexpr uint8_t  PIN_MAIN_PUMP      = 14U; // A0 as digital output
constexpr uint8_t  PIN_ZONE_VALVE_0   = 15U; // A1
constexpr uint8_t  PIN_ZONE_VALVE_1   = 16U; // A2
constexpr uint8_t  PIN_ZONE_VALVE_2   = 17U; // A3
constexpr uint8_t  PIN_ZONE_VALVE_3   = 18U; // A4
constexpr uint8_t  PIN_ALARM_LIGHT    = 19U; // A5
constexpr uint8_t  PIN_BLOCKED_LIGHT  = 20U; // A6 (if available) or use 13

constexpr uint8_t  NUM_ZONES        = 4U;
constexpr uint16_t MINS_PER_DAY     = 1440U;

// Simulated calendar inputs (settable for testing)
static uint8_t  g_cal_month = 1U;
static uint8_t  g_cal_day   = 1U;
static uint8_t  g_cal_hour  = 0U;
static uint8_t  g_cal_min   = 0U;

// -----------------------------------------------------------------------------
// Irrigation State
// -----------------------------------------------------------------------------
struct IrrigationState {
    uint16_t start_min;
    uint8_t  zone_duration;
    uint16_t total_duration;
    uint8_t  days_in_month;

    uint16_t now_min;
    uint16_t end_min_raw;
    uint16_t end_min_wrap;
    uint16_t elapsed_min;
    uint16_t remaining_min;
    bool     in_window;

    bool     window_cancelled;
    bool     critical_fault;
    bool     system_ready;
    bool     any_zone_active;

    uint8_t  slot_index;
    uint8_t  check_pass;

    bool     main_pump;
    bool     zone_valve[NUM_ZONES];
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
        case 2U:
            irr.start_min     = 12U * 60U + 0U;
            irr.zone_duration = 10U;
            break;
        case 3U:
        case 4U:
        case 5U:
            irr.start_min     = 6U * 60U + 30U;
            irr.zone_duration = 20U;
            break;
        case 6U:
        case 7U:
        case 8U:
            irr.start_min     = 23U * 60U + 40U;
            irr.zone_duration = 15U;
            break;
        case 9U:
        case 10U:
        case 11U:
            irr.start_min     = 7U * 60U + 0U;
            irr.zone_duration = 15U;
            break;
        default:
            irr.start_min     = 7U * 60U + 0U;
            irr.zone_duration = 10U;
            break;
    }
}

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
// Input reading (LOW = asserted due to INPUT_PULLUP)
// -----------------------------------------------------------------------------
static bool read_emergency_stop() { return digitalRead(PIN_EMERGENCY_STOP) == LOW; } // LOW = OK
static bool read_tank_low_level() { return digitalRead(PIN_TANK_LOW) == HIGH; }
static bool read_cancel_pb()      { return digitalRead(PIN_CANCEL_PB) == LOW; }
static bool read_rain_sensor()    { return digitalRead(PIN_RAIN_SENSOR) == HIGH; }
static bool read_frost_sensor()   { return digitalRead(PIN_FROST_SENSOR) == HIGH; }
static bool read_zone_maintenance(uint8_t zone) {
    switch (zone) {
        case 0U: return digitalRead(PIN_MAINT_Z0) == HIGH;
        case 1U: return digitalRead(PIN_MAINT_Z1) == HIGH;
        case 2U: return digitalRead(PIN_MAINT_Z2) == HIGH;
        case 3U: return digitalRead(PIN_MAINT_Z3) == HIGH;
        default: return false;
    }
}

static uint8_t calendar_month() { return g_cal_month; }
static uint8_t calendar_day()   { return g_cal_day; }
static uint8_t calendar_hour()  { return g_cal_hour; }
static uint8_t calendar_minute(){ return g_cal_min; }

// -----------------------------------------------------------------------------
// Window calculation with midnight wrap
// -----------------------------------------------------------------------------
static void compute_window(IrrigationState& irr) {
    irr.total_duration  = static_cast<uint16_t>(irr.zone_duration) *
                          static_cast<uint16_t>(NUM_ZONES);
    irr.now_min         = static_cast<uint16_t>(
                              calendar_hour() * 60U + calendar_minute());
    irr.end_min_raw     = irr.start_min + irr.total_duration;
    irr.end_min_wrap    = static_cast<uint16_t>(irr.end_min_raw % MINS_PER_DAY);

    if (irr.end_min_raw <= MINS_PER_DAY) {
        irr.in_window = (irr.now_min >= irr.start_min) &&
                        (irr.now_min < irr.end_min_raw);
    } else {
        irr.in_window = (irr.now_min >= irr.start_min) ||
                        (irr.now_min < irr.end_min_wrap);
    }

    if (irr.in_window) {
        if (irr.now_min >= irr.start_min) {
            irr.elapsed_min = irr.now_min - irr.start_min;
        } else {
            irr.elapsed_min = static_cast<uint16_t>(
                MINS_PER_DAY - irr.start_min + irr.now_min);
        }
    } else {
        irr.elapsed_min = 0U;
    }
}

// -----------------------------------------------------------------------------
// End timestamp with calendar wrap
// -----------------------------------------------------------------------------
static void compute_end_timestamp(IrrigationState& irr) {
    irr.end_hour   = static_cast<uint8_t>(irr.end_min_wrap / 60U);
    irr.end_minute = static_cast<uint8_t>(irr.end_min_wrap % 60U);
    irr.end_day    = g_cal_day;
    irr.end_month  = g_cal_month;

    if (irr.end_min_raw >= MINS_PER_DAY) {
        // Only advance the day if we are still on the same day as the start.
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
// Cancellation latch
// -----------------------------------------------------------------------------
static void update_cancellation(IrrigationState& irr) {
    if (!irr.in_window) {
        irr.window_cancelled = false;
    } else if (read_cancel_pb()) {
        irr.window_cancelled = true;
    }
}

// -----------------------------------------------------------------------------
// Safety check (REPEAT..UNTIL -> do..while)
// -----------------------------------------------------------------------------
static void safety_check(IrrigationState& irr) {
    irr.check_pass   = 0U;
    irr.system_ready = false;

    do {
        irr.critical_fault = !read_emergency_stop() || read_tank_low_level();
        if (!irr.critical_fault) {
            irr.system_ready = true;
        }
        ++irr.check_pass;
    } while (!irr.critical_fault && irr.check_pass < 1U);
}

// -----------------------------------------------------------------------------
// Active zone slot (while)
// -----------------------------------------------------------------------------
static void compute_slot(IrrigationState& irr) {
    irr.slot_index   = 0U;
    irr.remaining_min = irr.elapsed_min;

    while ((irr.remaining_min >= irr.zone_duration) &&
           (irr.slot_index < NUM_ZONES)) {
        irr.remaining_min = static_cast<uint16_t>(
            irr.remaining_min - irr.zone_duration);
        ++irr.slot_index;
    }
}

// -----------------------------------------------------------------------------
// Zone scheduling (for + break + continue)
// -----------------------------------------------------------------------------
static void schedule_zones(IrrigationState& irr) {
    for (uint8_t i = 0U; i < NUM_ZONES; ++i) {
        irr.zone_valve[i] = false;
    }

    irr.any_zone_active = false;
    irr.alarm_light     = irr.critical_fault;
    irr.blocked_light   = false;

    if (!irr.in_window) {
        return;
    }

    for (uint8_t i = 0U; i < NUM_ZONES; ++i) {
        if (irr.critical_fault) {
            break; // P1
        }
        if (irr.window_cancelled) {
            irr.blocked_light = true;
            break; // P2
        }
        if (read_frost_sensor()) {
            irr.blocked_light = true;
            break; // P3a
        }
        if (read_rain_sensor() && (i >= 2U)) {
            irr.blocked_light = true;
            continue; // P3b
        }
        if (read_zone_maintenance(i)) {
            continue; // P4
        }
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

    digitalWrite(PIN_MAIN_PUMP, irr.main_pump ? HIGH : LOW);
    digitalWrite(PIN_ZONE_VALVE_0, irr.zone_valve[0] ? HIGH : LOW);
    digitalWrite(PIN_ZONE_VALVE_1, irr.zone_valve[1] ? HIGH : LOW);
    digitalWrite(PIN_ZONE_VALVE_2, irr.zone_valve[2] ? HIGH : LOW);
    digitalWrite(PIN_ZONE_VALVE_3, irr.zone_valve[3] ? HIGH : LOW);
    digitalWrite(PIN_ALARM_LIGHT, irr.alarm_light ? HIGH : LOW);
    digitalWrite(PIN_BLOCKED_LIGHT, irr.blocked_light ? HIGH : LOW);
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

    pinMode(PIN_EMERGENCY_STOP, INPUT_PULLUP);
    pinMode(PIN_TANK_LOW,       INPUT_PULLUP);
    pinMode(PIN_CANCEL_PB,      INPUT_PULLUP);
    pinMode(PIN_RAIN_SENSOR,    INPUT_PULLUP);
    pinMode(PIN_FROST_SENSOR,   INPUT_PULLUP);
    pinMode(PIN_MAINT_Z0,       INPUT_PULLUP);
    pinMode(PIN_MAINT_Z1,       INPUT_PULLUP);
    pinMode(PIN_MAINT_Z2,       INPUT_PULLUP);
    pinMode(PIN_MAINT_Z3,       INPUT_PULLUP);

    pinMode(PIN_MAIN_PUMP,      OUTPUT);
    pinMode(PIN_ZONE_VALVE_0,   OUTPUT);
    pinMode(PIN_ZONE_VALVE_1,   OUTPUT);
    pinMode(PIN_ZONE_VALVE_2,   OUTPUT);
    pinMode(PIN_ZONE_VALVE_3,   OUTPUT);
    pinMode(PIN_ALARM_LIGHT,    OUTPUT);
    pinMode(PIN_BLOCKED_LIGHT,  OUTPUT);

    digitalWrite(PIN_MAIN_PUMP,     LOW);
    digitalWrite(PIN_ZONE_VALVE_0,  LOW);
    digitalWrite(PIN_ZONE_VALVE_1,  LOW);
    digitalWrite(PIN_ZONE_VALVE_2,  LOW);
    digitalWrite(PIN_ZONE_VALVE_3,  LOW);
    digitalWrite(PIN_ALARM_LIGHT,   LOW);
    digitalWrite(PIN_BLOCKED_LIGHT, LOW);
}

static void irrigation_step() {
    select_calendar_profile(g_cal_month, g_irr);
    g_irr.days_in_month = days_in_month(g_cal_month);

    compute_window(g_irr);
    compute_end_timestamp(g_irr);
    update_cancellation(g_irr);
    safety_check(g_irr);
    compute_slot(g_irr);
    schedule_zones(g_irr);
    compute_outputs(g_irr);
}

// -----------------------------------------------------------------------------
// Entry Points
// -----------------------------------------------------------------------------
void setup() {
    irrigation_init();
}

void loop() {
    irrigation_step();
}
