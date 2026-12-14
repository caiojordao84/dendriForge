#include "../CPP-013/cpp-013-greenhouse-irrigation.cpp"

#include <cassert>
#include <cstdint>
#include <cstdio>

// -----------------------------------------------------------------------------
// HAL mock for host testing
// -----------------------------------------------------------------------------
static uint8_t  g_cal_month = 1U;
static uint8_t  g_cal_day   = 1U;
static uint8_t  g_cal_hour  = 0U;
static uint8_t  g_cal_min   = 0U;

static bool g_emergency_stop = true;  // NF: LOW=OK, HIGH=fault
static bool g_tank_low       = false;
static bool g_cancel_pb      = false; // NO: LOW=pressed
static bool g_rain_sensor    = false;
static bool g_frost_sensor   = false;
static bool g_maint[4]       = {false, false, false, false};

// Output captures
static bool g_main_pump   = false;
static bool g_zone[4]     = {false, false, false, false};
static bool g_alarm       = false;
static bool g_blocked     = false;
static uint8_t g_end_month = 1U, g_end_day = 1U, g_end_hour = 0U, g_end_min = 0U;

hal::Calendar hal::calendar_read() {
    return {g_cal_month, g_cal_day, g_cal_hour, g_cal_min};
}
bool hal::emergency_stop_read() { return g_emergency_stop; }  // returns true=OK
bool hal::tank_low_level_read() { return g_tank_low; }
bool hal::cancel_pb_read()      { return g_cancel_pb; }
bool hal::rain_sensor_read()    { return g_rain_sensor; }
bool hal::frost_sensor_read()   { return g_frost_sensor; }
bool hal::zone_maintenance_read(uint8_t z) { return g_maint[z]; }

void hal::main_pump_write(bool on)   { g_main_pump = on; }
void hal::zone_valve_write(uint8_t z, bool on) { if (z < 4U) g_zone[z] = on; }
void hal::alarm_light_write(bool on)   { g_alarm = on; }
void hal::blocked_light_write(bool on) { g_blocked = on; }
void hal::end_timestamp_write(uint8_t mo, uint8_t dy, uint8_t hh, uint8_t mm) {
    g_end_month = mo; g_end_day = dy; g_end_hour = hh; g_end_min = mm;
}
uint32_t hal::uptime_ms() { return 0UL; }

// -----------------------------------------------------------------------------
// Helpers
// -----------------------------------------------------------------------------

static void set_calendar(uint8_t mo, uint8_t dy, uint8_t hh, uint8_t mm) {
    g_cal_month = mo; g_cal_day = dy; g_cal_hour = hh; g_cal_min = mm;
}

static void set_inputs(bool emerg_ok, bool tank_low, bool cancel,
                       bool rain, bool frost,
                       bool m0, bool m1, bool m2, bool m3) {
    g_emergency_stop = emerg_ok;
    g_tank_low       = tank_low;
    g_cancel_pb      = cancel;
    g_rain_sensor    = rain;
    g_frost_sensor   = frost;
    g_maint[0] = m0; g_maint[1] = m1; g_maint[2] = m2; g_maint[3] = m3;
}

static void step() {
    app::irrigation_step();
}

static void expect_outputs(const char* test, bool pump, bool z0, bool z1,
                           bool z2, bool z3, bool alarm, bool blocked) {
    bool ok = (g_main_pump == pump) &&
              (g_zone[0] == z0) && (g_zone[1] == z1) &&
              (g_zone[2] == z2) && (g_zone[3] == z3) &&
              (g_alarm == alarm) && (g_blocked == blocked);
    if (!ok) {
        std::printf("FAIL [%s]: pump=%d z0=%d z1=%d z2=%d z3=%d alarm=%d blocked=%d\n",
                    test, g_main_pump, g_zone[0], g_zone[1], g_zone[2], g_zone[3],
                    g_alarm, g_blocked);
    }
    assert(ok);
}

static void expect_end_ts(const char* test, uint8_t mo, uint8_t dy,
                          uint8_t hh, uint8_t mm) {
    bool ok = (g_end_month == mo) && (g_end_day == dy) &&
              (g_end_hour == hh) && (g_end_min == mm);
    if (!ok) {
        fprintf(stderr, "FAIL [%s]: end=%u/%u %02u:%02u (expected %u/%u %02u:%02u)\n",
                test, g_end_month, g_end_day, g_end_hour, g_end_min,
                mo, dy, hh, mm);
    }
    assert(ok);
}

static void expect_in_window(const char* test, bool in_window) {
    bool ok = (app::g_irr.in_window == in_window);
    if (!ok) {
        std::printf("FAIL [%s]: in_window=%d (expected %d)\n",
                    test, app::g_irr.in_window, in_window);
    }
    assert(ok);
}

// -----------------------------------------------------------------------------
// Tests
// -----------------------------------------------------------------------------

int main() {
    // ============ Setup ============
    setup();
    assert(app::g_irr.main_pump == false);
    assert(g_alarm == false && g_blocked == false);

    // ============ Scenario 1: Fora da janela ============
    // 15/01 às 11:59. Sem bloqueios. → In_Window=false, tudo false.
    set_calendar(1U, 15U, 11U, 59U);
    set_inputs(true, false, false, false, false, false,false,false,false);
    step();
    expect_in_window("S1", false);
    expect_outputs("S1", false, false,false,false,false, false,false);

    // ============ Scenario 2: Perfil de Inverno e avanço de zonas ============
    // 15/01 às 12:00, 12:10, 12:20, 12:30, 12:40 (Zone_Duration=10min)
    // 12:00: Zona 0. 12:10: Zona 1. 12:20: Zona 2. 12:30: Zona 3. 12:40: fim.

    // 12:00
    set_calendar(1U, 15U, 12U, 0U);
    set_inputs(true, false, false, false, false, false,false,false,false);
    step();
    expect_in_window("S2a", true);
    expect_outputs("S2a", true, true,false,false,false, false,false);

    // 12:10
    set_calendar(1U, 15U, 12U, 10U);
    step();
    expect_outputs("S2b", true, false,true,false,false, false,false);

    // 12:20
    set_calendar(1U, 15U, 12U, 20U);
    step();
    expect_outputs("S2c", true, false,false,true,false, false,false);

    // 12:30
    set_calendar(1U, 15U, 12U, 30U);
    step();
    expect_outputs("S2d", true, false,false,false,true, false,false);

    // 12:40 → fim da janela (tudo false)
    set_calendar(1U, 15U, 12U, 40U);
    step();
    expect_in_window("S2e", false);
    expect_outputs("S2e", false, false,false,false,false, false,false);
    expect_end_ts("S2e", 1U, 15U, 12U, 40U);

    // ============ Scenario 3: Verão com wrap de meia-noite ============
    // 15/07 às 23:40, 23:55; depois 16/07 às 00:10, 00:25, 00:40 (Zone_Duration=15min)
    // 23:40: Zona 0. 23:55: Zona 1. 00:10: Zona 2. 00:25: Zona 3. 00:40: fim.

    set_calendar(7U, 15U, 23U, 40U);
    step();
    expect_outputs("S3a", true, true,false,false,false, false,false);

    set_calendar(7U, 15U, 23U, 55U);
    step();
    expect_outputs("S3b", true, false,true,false,false, false,false);

    set_calendar(7U, 16U, 0U, 10U);
    step();
    expect_outputs("S3c", true, false,false,true,false, false,false);

    set_calendar(7U, 16U, 0U, 25U);
    step();
    expect_outputs("S3d", true, false,false,false,true, false,false);

    set_calendar(7U, 16U, 0U, 40U);
    step();
    expect_in_window("S3e", false);
    expect_outputs("S3e", false, false,false,false,false, false,false);
    expect_end_ts("S3e", 7U, 16U, 0U, 40U);

    // ============ Scenario 4: Wrap de fim de mês ============
    // 30/06 às 23:40 → End=01/07 00:40
    // 31/08 às 23:40 → End=01/09 00:40

    set_calendar(6U, 30U, 23U, 40U);
    step();
    expect_end_ts("S4a", 7U, 1U, 0U, 40U);

    set_calendar(8U, 31U, 23U, 40U);
    step();
    expect_end_ts("S4b", 9U, 1U, 0U, 40U);

    // ============ Scenario 5: Manutenção por zona (P4) ============
    // Zone_Maintenance[1]=true. 12:00→Z0+Pump=true. 12:10→Z1 ignorada, Pump=false. 12:20→Z2+Pump=true.
    set_calendar(1U, 15U, 12U, 0U);
    set_inputs(true, false, false, false, false, false,true,false,false);
    step();
    expect_outputs("S5a", true, true,false,false,false, false,false);

    set_calendar(1U, 15U, 12U, 10U);
    step();
    expect_outputs("S5b", false, false,false,false,false, false,false);

    set_calendar(1U, 15U, 12U, 20U);
    step();
    expect_outputs("S5c", true, false,false,true,false, false,false);

    // ============ Scenario 6: Chuva seletiva (P3b) ============
    // Rain=true. 12:00→Z0 ativa. 12:20→Z2 bloqueada, Pump=false, Blocked=true.
    set_calendar(1U, 15U, 12U, 0U);
    set_inputs(true, false, false, true, false, false,false,false,false);
    step();
    expect_outputs("S6a", true, true,false,false,false, false,true);

    set_calendar(1U, 15U, 12U, 20U);
    step();
    expect_outputs("S6b", false, false,false,false,false, false,true);

    // ============ Scenario 7: Geada global (P3a) ============
    // 12:00, Frost=true. → Main_Pump=false, todas valves=false, Blocked=true, Alarm=false.
    set_calendar(1U, 15U, 12U, 0U);
    set_inputs(true, false, false, false, true, false,false,false,false);
    step();
    expect_outputs("S7", false, false,false,false,false, false,true);

    // ============ Scenario 8: Cancelamento (P2) ============
    // 12:05 Cancel=true → desliga tudo, Blocked=true.
    // 12:15 continua cancelado.
    // 12:40 Window_Cancelled limpa.
    // 16/01 12:00 arranca normalmente na Zona 0.
    set_calendar(1U, 15U, 12U, 5U);
    set_inputs(true, false, true, false, false, false,false,false,false);
    step();
    expect_outputs("S8a", false, false,false,false,false, false,true);

    set_calendar(1U, 15U, 12U, 15U);
    step();
    expect_outputs("S8b", false, false,false,false,false, false,true);

    set_calendar(1U, 15U, 12U, 40U);
    step();
    expect_in_window("S8c", false);
    expect_outputs("S8c", false, false,false,false,false, false,false);

    set_calendar(1U, 16U, 12U, 0U);
    set_inputs(true, false, false, false, false, false,false,false,false);
    step();
    expect_outputs("S8d", true, true,false,false,false, false,false);

    // ============ Scenario 9: Segurança crítica (P1) ============
    // 12:05 Emergency_Stop=false. → Pump=false, todas valves=false, Alarm=true, Blocked=false.
    set_calendar(1U, 15U, 12U, 5U);
    set_inputs(false, false, false, false, false, false,false,false,false);
    step();
    expect_outputs("S9", false, false,false,false,false, true,false);

    // ============ Scenario 10: Hierarquia combinada ============
    // 12:05 com Tank_Low=true, Cancel=true, Frost=true, Rain=true.
    // → P1 prevalece: Alarm=true, Blocked=false.
    // Repor Tank_Low=false → P2 prevalece: Alarm=false, Blocked=true.
    set_calendar(1U, 15U, 12U, 5U);
    set_inputs(true, true, true, true, true, false,false,false,false);
    step();
    expect_outputs("S10a", false, false,false,false,false, true,false);

    set_inputs(true, false, true, true, true, false,false,false,false);
    step();
    expect_outputs("S10b", false, false,false,false,false, false,true);

    return 0;
}
