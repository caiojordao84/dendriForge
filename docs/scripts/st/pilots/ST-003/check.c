/* Independent reference for the RuSTy program and the regenerated ST. */
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>

extern int32_t Raw, DriveCode;
extern bool Compact, Enable, UnderRange, OverRange;
extern float PressureBar;
extern double FrequencyHz;
extern void OB_MAIN(void *);
extern char OB_MAIN_instance[];

int main(void) {
    long scans = 0, mismatches = 0;
    for (int i = -1; i <= 20002; i++) {
        const int32_t raw = i == -1 ? INT32_MIN : i == 20002 ? INT32_MAX : i;
        const double n = raw < 4000 ? 0 : raw > 20000 ? 16000 : raw - 4000;
        /* Alternate profiles without restarting the PLC to expose stale values. */
        for (int mode = 0; mode < 4; mode++) {
            const bool compact = mode & 1;
            const bool enable = mode < 2;
            Raw = raw;
            Compact = compact;
            Enable = enable;
            OB_MAIN(OB_MAIN_instance);

            /* Use an independent rounding operation instead of an integer bias. */
            const int32_t code = enable ? (int32_t)round(n * (compact ? 4095 : 27648) / 16000) : 0;
            const double hz = enable ? n / 320 : 0;
            if (DriveCode != code || UnderRange != (raw < 4000) || OverRange != (raw > 20000)
                || !(fabs(PressureBar - n / 1600) < 1E-6) || !(fabs(FrequencyHz - hz) < 1E-10)) {
                if (mismatches++ < 3) {
                    printf("Raw=%d compact=%d enable=%d got %d,%g,%g,%d,%d "
                           "expected %d,%g,%g,%d,%d\n",
                           raw, compact, enable, DriveCode, PressureBar, FrequencyHz,
                           UnderRange, OverRange, code, n / 1600, hz, raw < 4000, raw > 20000);
                }
            }
            scans++;
        }
    }
    printf("%ld scans, %ld mismatches\n", scans, mismatches);
    return mismatches != 0;
}
