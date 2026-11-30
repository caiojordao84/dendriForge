// Modular Arduino Uno smart pump controller (C++ -> IEC ST / MicroPython / Rust)
#include <Arduino.h>
#include "thresholds.h"
#include "control/pump_logic.h"

const uint8_t pumpPin = 13;
const uint8_t faultPin = 12;

int16_t curPressure = 150;
bool pumpOn = false;
int16_t cmdDuty = 0;

void setup() {
  pinMode(pumpPin, OUTPUT);
  pinMode(faultPin, OUTPUT);
}

void loop() {
  pumpOn = nextPumpState(pumpOn, curPressure, LOW_PRESSURE, HIGH_PRESSURE);
  cmdDuty = clampDuty(curPressure / 2);
  digitalWrite(pumpPin, pumpOn);
  digitalWrite(faultPin, curPressure > HIGH_PRESSURE);
}
