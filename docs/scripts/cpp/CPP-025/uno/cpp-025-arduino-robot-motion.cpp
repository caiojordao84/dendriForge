#include <Arduino.h>
#include <avr/interrupt.h>
#include <util/atomic.h>

#include "controller.h"

namespace {

constexpr uint8_t PIN_ENABLE = 3;
constexpr uint8_t PIN_RIGHT_PWM = 5;
constexpr uint8_t PIN_LEFT_PWM = 6;
constexpr uint8_t PIN_RIGHT_DIR = 7;
constexpr uint8_t PIN_LEFT_DIR = 8;
constexpr uint8_t PIN_ECHO = 12;
constexpr uint8_t PIN_TRIGGER = 13;

enum class EchoState : uint8_t { Idle, WaitRise, WaitFall, Ready };
volatile EchoState echo_state = EchoState::Idle;
volatile uint32_t rise_us = 0;
volatile uint32_t fall_us = 0;
uint32_t last_ping_us = 0;
cpp025::MotionController controller;
cpp025::MotorCommand applied{};

void collect_echo(uint32_t now_us, uint32_t now_ms) {
    uint32_t width_us = 0;
    bool complete = false;
    ATOMIC_BLOCK(ATOMIC_RESTORESTATE) {
        if (echo_state == EchoState::Ready) {
            if (fall_us - last_ping_us <= cpp025::ECHO_TIMEOUT_US) {
                width_us = fall_us - rise_us;
            }
            complete = true;
            echo_state = EchoState::Idle;
        } else if (echo_state != EchoState::Idle &&
                   now_us - last_ping_us >= cpp025::ECHO_TIMEOUT_US) {
            complete = true;
            echo_state = EchoState::Idle;
        }
    }
    if (complete) {
        controller.range_sample(cpp025::echo_distance_mm(width_us), now_ms);
    }
}

void ping_if_due(uint32_t now_us, uint32_t now_ms) {
    if (now_us - last_ping_us < cpp025::PING_PERIOD_US) {
        return;
    }
    last_ping_us = now_us;
    if (digitalRead(PIN_ECHO) == HIGH) {
        controller.range_sample(0U, now_ms);
        return;
    }
    echo_state = EchoState::WaitRise;
    digitalWrite(PIN_TRIGGER, HIGH);
    delayMicroseconds(10);
    digitalWrite(PIN_TRIGGER, LOW);
}

void apply_motors(cpp025::MotorCommand command) {
    if (command.left == applied.left && command.right == applied.right) {
        return;
    }
    const bool running = command.left != 0U || command.right != 0U;
    if (!running) {
        digitalWrite(PIN_ENABLE, LOW);
    }
    analogWrite(PIN_LEFT_PWM, command.left);
    analogWrite(PIN_RIGHT_PWM, command.right);
    if (running) {
        digitalWrite(PIN_ENABLE, HIGH);
    }
    applied = command;
}

} // namespace

// Uno D12 = PB4/PCINT4. Both edge timestamps are captured outside loop().
ISR(PCINT0_vect) {
    const bool high = (PINB & _BV(PB4)) != 0;
    if (echo_state == EchoState::WaitRise && high) {
        rise_us = micros();
        echo_state = EchoState::WaitFall;
    } else if (echo_state == EchoState::WaitFall && !high) {
        fall_us = micros();
        echo_state = EchoState::Ready;
    }
}

void setup() {
    digitalWrite(PIN_ENABLE, LOW);
    pinMode(PIN_ENABLE, OUTPUT);
    pinMode(PIN_LEFT_PWM, OUTPUT);
    pinMode(PIN_RIGHT_PWM, OUTPUT);
    pinMode(PIN_LEFT_DIR, OUTPUT);
    pinMode(PIN_RIGHT_DIR, OUTPUT);
    digitalWrite(PIN_LEFT_DIR, HIGH);
    digitalWrite(PIN_RIGHT_DIR, HIGH);
    analogWrite(PIN_LEFT_PWM, 0);
    analogWrite(PIN_RIGHT_PWM, 0);
    pinMode(PIN_TRIGGER, OUTPUT);
    digitalWrite(PIN_TRIGGER, LOW);
    pinMode(PIN_ECHO, INPUT);
    PCIFR = _BV(PCIF0);
    PCMSK0 |= _BV(PCINT4);
    PCICR |= _BV(PCIE0);
    Serial.begin(cpp025::LINK_BAUD);
    last_ping_us = micros() - cpp025::PING_PERIOD_US;
}

void loop() {
    const uint32_t now_us = micros();
    const uint32_t now_ms = millis();
    collect_echo(now_us, now_ms);
    ping_if_due(now_us, now_ms);
    for (uint8_t read = 0; read < 16U && Serial.available() > 0; ++read) {
        const int byte = Serial.read();
        if (byte >= 0) {
            controller.receive(static_cast<uint8_t>(byte), now_ms);
        }
    }
    apply_motors(controller.command(now_ms));
}
