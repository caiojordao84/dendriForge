/**
 * @file cpp-027-arduino-portable-controller.cpp
 * @brief Arduino target entrypoint for the portable controller across Uno, ESP32, and Pico (CPP-027).
 */

#include <Arduino.h>
#include <stdint.h>

#include "platform_config.h"
#include "timer_api.hpp"
#include "controller_core.hpp"

namespace {

ctrl::PortableController g_controller(ctrl::CTRL_TICK_MS);

void platform_pwm_init() {
#if defined(ARDUINO_ARCH_AVR)
    pinMode(CTRL_PIN_PWM, OUTPUT);
    analogWrite(CTRL_PIN_PWM, 1); // Configure Timer1 Fast/Phase-Correct mode
    OCR1A = 0U;
    digitalWrite(CTRL_PIN_PWM, LOW);
#elif defined(ARDUINO_ARCH_ESP32)
    analogReadResolution(CTRL_ADC_BITS);
#  if defined(ESP_ARDUINO_VERSION_MAJOR) && (ESP_ARDUINO_VERSION_MAJOR >= 3)
    ledcAttach(CTRL_PIN_PWM, CTRL_PWM_FREQ_HZ, CTRL_PWM_BITS);
    ledcWrite(CTRL_PIN_PWM, 0);
#  else
    ledcSetup(0, CTRL_PWM_FREQ_HZ, CTRL_PWM_BITS);
    ledcAttachPin(CTRL_PIN_PWM, 0);
    ledcWrite(0, 0);
#  endif
#elif defined(ARDUINO_ARCH_RP2040)
    analogReadResolution(CTRL_ADC_BITS);
    analogWriteFreq(CTRL_PWM_FREQ_HZ);
    analogWriteRange(CTRL_PWM_MAX);
    analogWrite(CTRL_PIN_PWM, 0);
#else
#  error "CPP-027: unsupported Arduino architecture"
#endif
}

void platform_pwm_write(uint16_t raw_duty) {
#if defined(ARDUINO_ARCH_AVR)
    if (raw_duty == 0U) {
        OCR1A = 0U;
        digitalWrite(CTRL_PIN_PWM, LOW);
    } else if (raw_duty >= CTRL_PWM_MAX) {
        OCR1A = CTRL_PWM_MAX;
        digitalWrite(CTRL_PIN_PWM, HIGH);
    } else {
        analogWrite(CTRL_PIN_PWM, static_cast<int>(raw_duty));
    }
#elif defined(ARDUINO_ARCH_ESP32)
#  if defined(ESP_ARDUINO_VERSION_MAJOR) && (ESP_ARDUINO_VERSION_MAJOR >= 3)
    ledcWrite(CTRL_PIN_PWM, raw_duty);
#  else
    ledcWrite(0, raw_duty);
#  endif
#elif defined(ARDUINO_ARCH_RP2040)
    analogWrite(CTRL_PIN_PWM, static_cast<int>(raw_duty));
#endif
}

void apply_outputs(const ctrl::ControllerOutputs& out) {
    digitalWrite(CTRL_PIN_DIR, out.direction_rev ? HIGH : LOW);
    platform_pwm_write(out.pwm_raw);
    digitalWrite(CTRL_PIN_FAULT, out.fault_active ? HIGH : LOW);
}

} // namespace

void setup() {
    pinMode(CTRL_PIN_ENABLE, INPUT_PULLUP);
    pinMode(CTRL_PIN_REV, INPUT_PULLUP);
    pinMode(CTRL_PIN_DIR, OUTPUT);
    pinMode(CTRL_PIN_FAULT, OUTPUT);
    platform_pwm_init();

    g_controller.reset(static_cast<uint32_t>(millis()));
    apply_outputs(g_controller.outputs());
}

void loop() {
    ctrl::ControllerInputs in{};
    in.adc_raw = static_cast<uint16_t>(analogRead(CTRL_PIN_ADC));
    in.enable_ok = (digitalRead(CTRL_PIN_ENABLE) == LOW);
    in.reverse_req = (digitalRead(CTRL_PIN_REV) == LOW);

    if (g_controller.step(static_cast<uint32_t>(millis()), in)) {
        apply_outputs(g_controller.outputs());
    }
}
