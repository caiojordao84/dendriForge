#include <stdint.h>

int16_t clampDuty(int16_t raw);
bool nextPumpState(bool running, int16_t pressure, int16_t lo, int16_t hi);
