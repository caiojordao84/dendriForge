#include <Arduino.h>
#include "control/pump_logic.h"

int16_t clampDuty(int16_t raw) {
  return constrain(raw, 0, 255);
}

bool nextPumpState(bool running, int16_t pressure, int16_t lo, int16_t hi) {
  if (!running) {
    return (pressure <= lo ? true : false);
  }
  return (pressure >= hi ? false : true);
}
