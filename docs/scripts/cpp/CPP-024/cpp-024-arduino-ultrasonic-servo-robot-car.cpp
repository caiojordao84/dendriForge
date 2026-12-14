/**
 * @file cpp-024-arduino-ultrasonic-servo-robot-car.cpp
 * @brief Arduino-targeted ultrasonic servo-scanning robot car with H-bridge (CPP-024).
 *
 * Mirrors the deterministic obstacle avoidance, missed-echo handling, recovery
 * maneuvers, and lexical coverage of cpp-024-ultrasonic-servo-robot-car.cpp
 * using pulseIn and the PWM peripherals of the selected Arduino profile.
 */

#include <Arduino.h>
#if defined(ARDUINO_ARCH_ESP32)
#include <esp_arduino_version.h>
#if ESP_ARDUINO_VERSION_MAJOR < 3
#error "CPP-024 requires Arduino-ESP32 3.x on ESP32"
#endif
#else
#include <Servo.h>
#endif
#include <stdint.h>

// -----------------------------------------------------------------------------
// Hardware Pins, PWM Scaling & Navigation Thresholds
// -----------------------------------------------------------------------------
// Pin assignments for ESP32 Dev Module and the original Arduino Uno fixture.
#if defined(ARDUINO_ARCH_ESP32)
constexpr uint8_t PIN_US_TRIG   = 18U;
constexpr uint8_t PIN_US_ECHO   = 19U;
constexpr uint8_t PIN_SERVO     = 23U;
constexpr uint8_t PIN_L_IN1     = 25U;
constexpr uint8_t PIN_L_IN2     = 26U;
constexpr uint8_t PIN_R_IN3     = 27U;
constexpr uint8_t PIN_R_IN4     = 32U;
constexpr uint8_t PIN_PWM_LEFT  = 33U;
constexpr uint8_t PIN_PWM_RIGHT = 13U;
#else
constexpr uint8_t PIN_US_TRIG   = 2U;
constexpr uint8_t PIN_US_ECHO   = 3U;
constexpr uint8_t PIN_SERVO     = 9U;
constexpr uint8_t PIN_L_IN1     = 4U;
constexpr uint8_t PIN_L_IN2     = 5U;
constexpr uint8_t PIN_R_IN3     = 7U;
constexpr uint8_t PIN_R_IN4     = 8U;
constexpr uint8_t PIN_PWM_LEFT  = 6U;
constexpr uint8_t PIN_PWM_RIGHT = 11U;
#endif

constexpr uint32_t US_TRIG_PULSE_US    = 10UL;
constexpr uint32_t US_ECHO_TIMEOUT_US  = 25'000UL;
constexpr uint16_t US_US_PER_CM        = 58U;
constexpr uint16_t MAX_DISTANCE_CM    = 400U;
constexpr uint16_t DIST_INVALID_CM    = 0xFFFFU;
constexpr uint32_t MIN_PING_MS        = 65UL;

constexpr uint16_t SERVO_MIN_US        = 500U;
constexpr uint16_t SERVO_MAX_US        = 2500U;
constexpr uint8_t  SERVO_ANGLE_CENTER  = 90U;
constexpr uint8_t  SERVO_ANGLE_LEFT    = 150U;
constexpr uint8_t  SERVO_ANGLE_RIGHT   = 30U;

#if defined(ARDUINO_ARCH_SAMD) || defined(ARDUINO_ARCH_RP2040) || defined(ARDUINO_ARCH_ESP32)
constexpr uint8_t PWM_RES_BITS = 10U;
#else
constexpr uint8_t PWM_RES_BITS = 8U;
#endif
constexpr uint16_t PWM_MAX_DUTY = (1U << PWM_RES_BITS) - 1U;

#if defined(ARDUINO_ARCH_ESP32)
constexpr uint32_t SERVO_PERIOD_US = 20'000UL;
constexpr uint8_t SERVO_PWM_BITS = 16U;
constexpr uint32_t MOTOR_PWM_HZ = 1000UL;
#endif

// Speed percentages (0..100%)
constexpr uint8_t  SPEED_STOP_PCT         = 0U;
constexpr uint8_t  SPEED_CAUTIOUS_PCT     = 35U;
constexpr uint8_t  SPEED_CRUISE_PCT       = 75U;
constexpr uint8_t  SPEED_TURN_PCT         = 60U;

// Decision thresholds & non-blocking phase durations
constexpr uint16_t OBSTACLE_DIST_CM       = 25U;
constexpr uint16_t CLEAR_DIST_CM          = 30U;
constexpr uint8_t  MAX_MISSED_READS       = 3U;

constexpr uint32_t SERVO_SETTLE_MS        = 250UL;
constexpr uint32_t TURN_DURATION_MS       = 400UL;

// -----------------------------------------------------------------------------
// Robot Car State Machine & Actuation Helpers
// -----------------------------------------------------------------------------
enum class DriveMode : uint8_t {
    Stop    = 0U,
    Forward = 1U,
    TurnL   = 2U,
    TurnR   = 3U
};

enum class NavState : uint8_t {
    Cruise      = 0U,
    ScanLeft    = 1U,
    ScanRight   = 2U,
    Decide      = 3U,
    Turning     = 4U
};

struct RobotState {
    NavState  nav_state;
    DriveMode drive_mode;
    uint32_t  state_enter_ms;
    uint32_t  last_ping_ms;
    uint16_t  dist_center_cm;
    uint16_t  dist_left_cm;
    uint16_t  dist_right_cm;
    uint8_t   missed_reads;
    uint16_t  left_duty;
    uint16_t  right_duty;
};

#if defined(ARDUINO_ARCH_ESP32)
static bool g_actuators_ready = false;
#else
static Servo g_scanner_servo;
#endif
static RobotState g_bot = {
    NavState::Cruise,
    DriveMode::Stop,
    0UL,
    0UL,
    DIST_INVALID_CM,
    DIST_INVALID_CM,
    DIST_INVALID_CM,
    0U,
    0U,
    0U
};

static uint16_t scale_pct_to_duty(uint8_t pct) {
    const uint8_t clamped = (pct > 100U) ? 100U : pct;
    return static_cast<uint16_t>(
        (static_cast<uint32_t>(clamped) * PWM_MAX_DUTY + 50UL) / 100UL
    );
}

static uint16_t angle_to_servo_us(uint8_t angle_deg) {
    const uint8_t clamped  = (angle_deg > 180U) ? 180U : angle_deg;
    const uint32_t span_us = static_cast<uint32_t>(SERVO_MAX_US - SERVO_MIN_US);
    return static_cast<uint16_t>(
        SERVO_MIN_US + ((static_cast<uint32_t>(clamped) * span_us) / 180UL)
    );
}

static void set_servo_angle(uint8_t angle_deg) {
    const uint16_t pulse_us = angle_to_servo_us(angle_deg);
#if defined(ARDUINO_ARCH_ESP32)
    const uint32_t duty = (static_cast<uint32_t>(pulse_us) * (1UL << SERVO_PWM_BITS)
                          + SERVO_PERIOD_US / 2UL) / SERVO_PERIOD_US;
    ledcWrite(PIN_SERVO, duty);
#else
    g_scanner_servo.writeMicroseconds(pulse_us);
#endif
}

static void drive_motors(DriveMode mode, uint8_t speed_pct) {
    const uint16_t duty = (mode == DriveMode::Stop) ? 0U : scale_pct_to_duty(speed_pct);
    g_bot.drive_mode = mode;
    g_bot.left_duty  = duty;
    g_bot.right_duty = duty;

    switch (mode) {
        case DriveMode::Forward:
            digitalWrite(PIN_L_IN1, HIGH);
            digitalWrite(PIN_L_IN2, LOW);
            digitalWrite(PIN_R_IN3, HIGH);
            digitalWrite(PIN_R_IN4, LOW);
            break;
        case DriveMode::TurnL:
            digitalWrite(PIN_L_IN1, LOW);
            digitalWrite(PIN_L_IN2, HIGH);
            digitalWrite(PIN_R_IN3, HIGH);
            digitalWrite(PIN_R_IN4, LOW);
            break;
        case DriveMode::TurnR:
            digitalWrite(PIN_L_IN1, HIGH);
            digitalWrite(PIN_L_IN2, LOW);
            digitalWrite(PIN_R_IN3, LOW);
            digitalWrite(PIN_R_IN4, HIGH);
            break;
        case DriveMode::Stop:
        default:
            digitalWrite(PIN_L_IN1, LOW);
            digitalWrite(PIN_L_IN2, LOW);
            digitalWrite(PIN_R_IN3, LOW);
            digitalWrite(PIN_R_IN4, LOW);
            break;
    }

#if defined(ARDUINO_ARCH_ESP32)
    ledcWrite(PIN_PWM_LEFT, g_bot.left_duty);
    ledcWrite(PIN_PWM_RIGHT, g_bot.right_duty);
#else
    analogWrite(PIN_PWM_LEFT,  static_cast<int>(g_bot.left_duty));
    analogWrite(PIN_PWM_RIGHT, static_cast<int>(g_bot.right_duty));
#endif
}

static uint16_t measure_distance_cm(uint32_t now_ms) {
    g_bot.last_ping_ms = now_ms;
    digitalWrite(PIN_US_TRIG, LOW);
    delayMicroseconds(2U);
    digitalWrite(PIN_US_TRIG, HIGH);
    delayMicroseconds(US_TRIG_PULSE_US);
    digitalWrite(PIN_US_TRIG, LOW);

    const uint32_t echo_us = pulseIn(PIN_US_ECHO, HIGH, US_ECHO_TIMEOUT_US);
    if (echo_us == 0UL || echo_us > static_cast<uint32_t>(MAX_DISTANCE_CM) * US_US_PER_CM) {
        return DIST_INVALID_CM; // Timeout / lost reading
    }

    return static_cast<uint16_t>(echo_us / US_US_PER_CM);
}

static void enter_state(NavState next, uint32_t now_ms) {
    g_bot.nav_state      = next;
    g_bot.state_enter_ms = now_ms;
}

static void center_and_wait() {
    drive_motors(DriveMode::Stop, SPEED_STOP_PCT);
    set_servo_angle(SERVO_ANGLE_CENTER);
    g_bot.missed_reads = 0U;
    enter_state(NavState::Cruise, millis());
}

static void start_scan() {
    drive_motors(DriveMode::Stop, SPEED_STOP_PCT);
    set_servo_angle(SERVO_ANGLE_LEFT);
    enter_state(NavState::ScanLeft, millis());
}

static void step_navigation(uint32_t now_ms) {
    const uint32_t elapsed_ms = now_ms - g_bot.state_enter_ms;
    const bool settled = elapsed_ms >= SERVO_SETTLE_MS;
    const bool can_ping = (now_ms - g_bot.last_ping_ms) >= MIN_PING_MS;

    switch (g_bot.nav_state) {
        case NavState::Cruise: {
            if (!settled || !can_ping) {
                break;
            }
            const uint16_t dist = measure_distance_cm(now_ms);
            g_bot.dist_center_cm = dist;
            if (dist == DIST_INVALID_CM) {
                ++g_bot.missed_reads;
                if (g_bot.missed_reads >= MAX_MISSED_READS) {
                    start_scan();
                } else if (g_bot.drive_mode == DriveMode::Forward) {
                    drive_motors(DriveMode::Forward, SPEED_CAUTIOUS_PCT);
                }
            } else if (dist < OBSTACLE_DIST_CM) {
                start_scan();
            } else {
                g_bot.missed_reads = 0U;
                drive_motors(DriveMode::Forward, SPEED_CRUISE_PCT);
            }
            break;
        }

        case NavState::ScanLeft:
            if (settled && can_ping) {
                g_bot.dist_left_cm = measure_distance_cm(now_ms);
                set_servo_angle(SERVO_ANGLE_RIGHT);
                enter_state(NavState::ScanRight, millis());
            }
            break;

        case NavState::ScanRight:
            if (settled && can_ping) {
                g_bot.dist_right_cm = measure_distance_cm(now_ms);
                enter_state(NavState::Decide, millis());
            }
            break;

        case NavState::Decide: {
            const uint16_t left = g_bot.dist_left_cm == DIST_INVALID_CM ? 0U : g_bot.dist_left_cm;
            const uint16_t right = g_bot.dist_right_cm == DIST_INVALID_CM ? 0U : g_bot.dist_right_cm;
            if (left < CLEAR_DIST_CM && right < CLEAR_DIST_CM) {
                center_and_wait();
            } else {
                const DriveMode turn = left >= right ? DriveMode::TurnL : DriveMode::TurnR;
                set_servo_angle(SERVO_ANGLE_CENTER);
                drive_motors(turn, SPEED_TURN_PCT);
                enter_state(NavState::Turning, millis());
            }
            break;
        }

        case NavState::Turning:
            if (elapsed_ms >= TURN_DURATION_MS) {
                center_and_wait();
            }
            break;
    }
}

// -----------------------------------------------------------------------------
// Arduino Entry Points
// -----------------------------------------------------------------------------
void setup() {
    pinMode(PIN_US_TRIG,   OUTPUT);
    pinMode(PIN_US_ECHO,   INPUT);
    pinMode(PIN_L_IN1,     OUTPUT);
    pinMode(PIN_L_IN2,     OUTPUT);
    pinMode(PIN_R_IN3,     OUTPUT);
    pinMode(PIN_R_IN4,     OUTPUT);
    pinMode(PIN_PWM_LEFT,  OUTPUT);
    pinMode(PIN_PWM_RIGHT, OUTPUT);
    digitalWrite(PIN_PWM_LEFT, LOW);
    digitalWrite(PIN_PWM_RIGHT, LOW);

#if defined(ARDUINO_ARCH_ESP32)
    g_actuators_ready = ledcAttach(PIN_PWM_LEFT, MOTOR_PWM_HZ, PWM_RES_BITS) &&
                        ledcAttach(PIN_PWM_RIGHT, MOTOR_PWM_HZ, PWM_RES_BITS) &&
                        ledcAttach(PIN_SERVO, 1000000UL / SERVO_PERIOD_US, SERVO_PWM_BITS);
    if (!g_actuators_ready) {
        return;
    }
#else
#if defined(ARDUINO_ARCH_SAMD) || defined(ARDUINO_ARCH_RP2040)
    analogWriteResolution(PWM_RES_BITS);
#endif
    g_scanner_servo.attach(PIN_SERVO, SERVO_MIN_US, SERVO_MAX_US);
#endif

    g_bot.last_ping_ms = millis() - MIN_PING_MS;
    center_and_wait();
}

void loop() {
#if defined(ARDUINO_ARCH_ESP32)
    if (!g_actuators_ready) {
        return;
    }
#endif
    step_navigation(millis());
}
