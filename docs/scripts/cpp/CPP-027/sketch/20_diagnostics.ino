/**
 * @file 20_diagnostics.ino
 * @brief Third tab exercising extern linkage (g_ctrl_tick_count) and target macros.
 */

static uint16_t s_last_permille = 0xFFFFU;
static bool     s_last_rev = false;
static bool     s_last_fault = false;

void diag_init() {
    Serial.begin(115200);
    s_last_permille = 0xFFFFU;
    s_last_rev = false;
    s_last_fault = false;
}

void diag_emit_if_changed(uint16_t permille, uint16_t pwm_raw, bool rev, bool fault) {
    if (permille == s_last_permille && rev == s_last_rev && fault == s_last_fault) {
        return;
    }
    s_last_permille = permille;
    s_last_rev = rev;
    s_last_fault = fault;

    Serial.print(CTRL_TARGET_NAME);
    Serial.print(" T=");
    Serial.print(g_ctrl_tick_count);
    Serial.print(" P=");
    Serial.print(permille);
    Serial.print(" PWM=");
    Serial.print(pwm_raw);
    Serial.print(" REV=");
    Serial.print(rev ? 1 : 0);
    Serial.print(" FLT=");
    Serial.println(fault ? 1 : 0);
}
