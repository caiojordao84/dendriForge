/**
 * @file 10_platform_hal.ino
 * @brief Second tab providing target-specific ADC, GPIO, and PWM/timer initialization.
 */

void platform_hal_init() {
    pinMode(CTRL_PIN_ENABLE, INPUT_PULLUP);
    pinMode(CTRL_PIN_REV, INPUT_PULLUP);
    pinMode(CTRL_PIN_DIR, OUTPUT);
    pinMode(CTRL_PIN_FAULT, OUTPUT);

#if defined(ARDUINO_ARCH_AVR)
    pinMode(CTRL_PIN_PWM, OUTPUT);
    analogWrite(CTRL_PIN_PWM, 1);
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
#  error "CPP-027: unsupported Arduino target tab"
#endif
}

uint16_t platform_read_adc() {
    return static_cast<uint16_t>(analogRead(CTRL_PIN_ADC));
}

bool platform_read_enable() {
    return digitalRead(CTRL_PIN_ENABLE) == LOW;
}

bool platform_read_reverse() {
    return digitalRead(CTRL_PIN_REV) == LOW;
}

void platform_apply_outputs(uint16_t pwm_raw, bool direction_rev, bool fault_active) {
    digitalWrite(CTRL_PIN_DIR, direction_rev ? HIGH : LOW);
    digitalWrite(CTRL_PIN_FAULT, fault_active ? HIGH : LOW);

#if defined(ARDUINO_ARCH_AVR)
    if (pwm_raw == 0U) {
        OCR1A = 0U;
        digitalWrite(CTRL_PIN_PWM, LOW);
    } else if (pwm_raw >= CTRL_PWM_MAX) {
        OCR1A = CTRL_PWM_MAX;
        digitalWrite(CTRL_PIN_PWM, HIGH);
    } else {
        analogWrite(CTRL_PIN_PWM, static_cast<int>(pwm_raw));
    }
#elif defined(ARDUINO_ARCH_ESP32)
#  if defined(ESP_ARDUINO_VERSION_MAJOR) && (ESP_ARDUINO_VERSION_MAJOR >= 3)
    ledcWrite(CTRL_PIN_PWM, pwm_raw);
#  else
    ledcWrite(0, pwm_raw);
#  endif
#elif defined(ARDUINO_ARCH_RP2040)
    analogWrite(CTRL_PIN_PWM, static_cast<int>(pwm_raw));
#endif
}
