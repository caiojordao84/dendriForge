#include <stdint.h>

// Shared pressure thresholds and pump telemetry record
const int16_t LOW_PRESSURE = 200;
const int16_t HIGH_PRESSURE = 800;

struct PumpTelemetry {
  int16_t pressure;
  bool active;
};
