/**
 * @file cpp-024-ultrasonic-servo-robot-car.cpp
 * @brief Platform-agnostic ultrasonic servo-scanning robot car with H-bridge (CPP-024).
 *
 * Demonstrates lexical and functional coverage of pulseIn-style echo capture,
 * timeout handling (lost readings), servo PWM pulse-width scaling, H-bridge
 * motor direction and duty scaling, and non-blocking state-machine timing for
 * obstacle avoidance, missed-echo handling, and recovery maneuvers.
 */

#include <cstdint>

// -----------------------------------------------------------------------------
// Hardware Pins, PWM Scaling & Navigation Thresholds
// -----------------------------------------------------------------------------
namespace cfg {

// Ultrasonic sensor (HC-SR04 style)
constexpr uint8_t  PIN_US_TRIG            = 2U;
constexpr uint8_t  PIN_US_ECHO            = 3U;
constexpr uint32_t US_TRIG_PULSE_US       = 10UL;
constexpr uint32_t US_ECHO_TIMEOUT_US     = 25'000UL;
constexpr uint16_t US_US_PER_CM           = 58U;       // round-trip ~58 us/cm
constexpr uint16_t DIST_INVALID_CM        = 0xFFFFU;
constexpr uint16_t MAX_DISTANCE_CM        = 400U;
constexpr uint32_t MIN_PING_MS            = 65UL;

// Servo PWM (50 Hz standard: 20,000 us period, 500..2500 us for 0..180 deg)
constexpr uint8_t  SERVO_PWM_CH           = 0U;
constexpr uint16_t SERVO_PERIOD_US        = 20'000U;
constexpr uint16_t SERVO_MIN_US           = 500U;
constexpr uint16_t SERVO_MAX_US           = 2500U;
constexpr uint8_t  SERVO_ANGLE_CENTER     = 90U;
constexpr uint8_t  SERVO_ANGLE_LEFT       = 150U;
constexpr uint8_t  SERVO_ANGLE_RIGHT      = 30U;

// H-bridge dual-motor pins & PWM duty scaling (0..100% -> 0..1023, 10-bit)
constexpr uint8_t  PIN_L_IN1              = 4U;
constexpr uint8_t  PIN_L_IN2              = 5U;
constexpr uint8_t  PIN_R_IN3              = 6U;
constexpr uint8_t  PIN_R_IN4              = 7U;
constexpr uint8_t  PWM_CH_LEFT            = 1U;
constexpr uint8_t  PWM_CH_RIGHT           = 2U;
constexpr uint16_t PWM_MAX_DUTY           = 1023U;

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

} // namespace cfg

// -----------------------------------------------------------------------------
// Platform-Agnostic Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

void     gpio_write(uint8_t pin, bool high);
void     delay_us(uint32_t us);
uint32_t uptime_ms();

// Equivalent to Arduino pulseIn(pin, high, timeout_us); returns 0 on timeout
uint32_t pulse_in_us(uint8_t pin, bool level, uint32_t timeout_us);

// Servo pulse width in microseconds (50 Hz) and H-bridge duty (0..PWM_MAX_DUTY)
void     servo_write_us(uint8_t channel, uint16_t pulse_us);
void     pwm_write_duty(uint8_t channel, uint16_t duty);

} // namespace hal

// -----------------------------------------------------------------------------
// Robot Car State Machine & Actuation Helpers
// -----------------------------------------------------------------------------
namespace app {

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

static RobotState g_bot = {
    NavState::Cruise,
    DriveMode::Stop,
    0UL,
    0UL,
    cfg::DIST_INVALID_CM,
    cfg::DIST_INVALID_CM,
    cfg::DIST_INVALID_CM,
    0U,
    0U,
    0U
};

static uint16_t scale_pct_to_duty(uint8_t pct) {
    const uint8_t clamped = (pct > 100U) ? 100U : pct;
    return static_cast<uint16_t>(
        (static_cast<uint32_t>(clamped) * cfg::PWM_MAX_DUTY + 50UL) / 100UL
    );
}

static uint16_t angle_to_servo_us(uint8_t angle_deg) {
    const uint8_t clamped = (angle_deg > 180U) ? 180U : angle_deg;
    const uint32_t span_us = static_cast<uint32_t>(cfg::SERVO_MAX_US - cfg::SERVO_MIN_US);
    return static_cast<uint16_t>(
        cfg::SERVO_MIN_US + ((static_cast<uint32_t>(clamped) * span_us) / 180UL)
    );
}

static void set_servo_angle(uint8_t angle_deg) {
    hal::servo_write_us(cfg::SERVO_PWM_CH, angle_to_servo_us(angle_deg));
}

static void drive_motors(DriveMode mode, uint8_t speed_pct) {
    const uint16_t duty = (mode == DriveMode::Stop) ? 0U : scale_pct_to_duty(speed_pct);
    g_bot.drive_mode = mode;
    g_bot.left_duty  = duty;
    g_bot.right_duty = duty;

    switch (mode) {
        case DriveMode::Forward:
            hal::gpio_write(cfg::PIN_L_IN1, true);
            hal::gpio_write(cfg::PIN_L_IN2, false);
            hal::gpio_write(cfg::PIN_R_IN3, true);
            hal::gpio_write(cfg::PIN_R_IN4, false);
            break;
        case DriveMode::TurnL:
            hal::gpio_write(cfg::PIN_L_IN1, false);
            hal::gpio_write(cfg::PIN_L_IN2, true);
            hal::gpio_write(cfg::PIN_R_IN3, true);
            hal::gpio_write(cfg::PIN_R_IN4, false);
            break;
        case DriveMode::TurnR:
            hal::gpio_write(cfg::PIN_L_IN1, true);
            hal::gpio_write(cfg::PIN_L_IN2, false);
            hal::gpio_write(cfg::PIN_R_IN3, false);
            hal::gpio_write(cfg::PIN_R_IN4, true);
            break;
        case DriveMode::Stop:
        default:
            hal::gpio_write(cfg::PIN_L_IN1, false);
            hal::gpio_write(cfg::PIN_L_IN2, false);
            hal::gpio_write(cfg::PIN_R_IN3, false);
            hal::gpio_write(cfg::PIN_R_IN4, false);
            break;
    }

    hal::pwm_write_duty(cfg::PWM_CH_LEFT,  g_bot.left_duty);
    hal::pwm_write_duty(cfg::PWM_CH_RIGHT, g_bot.right_duty);
}

static uint16_t measure_distance_cm(uint32_t now_ms) {
    g_bot.last_ping_ms = now_ms;
    hal::gpio_write(cfg::PIN_US_TRIG, false);
    hal::delay_us(2UL);
    hal::gpio_write(cfg::PIN_US_TRIG, true);
    hal::delay_us(cfg::US_TRIG_PULSE_US);
    hal::gpio_write(cfg::PIN_US_TRIG, false);

    const uint32_t echo_us = hal::pulse_in_us(cfg::PIN_US_ECHO, true, cfg::US_ECHO_TIMEOUT_US);
    if (echo_us == 0UL || echo_us > static_cast<uint32_t>(cfg::MAX_DISTANCE_CM) * cfg::US_US_PER_CM) {
        return cfg::DIST_INVALID_CM; // Timeout / lost reading
    }

    return static_cast<uint16_t>(echo_us / cfg::US_US_PER_CM);
}

static void enter_state(NavState next, uint32_t now_ms) {
    g_bot.nav_state      = next;
    g_bot.state_enter_ms = now_ms;
}

static void center_and_wait() {
    drive_motors(DriveMode::Stop, cfg::SPEED_STOP_PCT);
    set_servo_angle(cfg::SERVO_ANGLE_CENTER);
    g_bot.missed_reads = 0U;
    enter_state(NavState::Cruise, hal::uptime_ms());
}

static void start_scan() {
    drive_motors(DriveMode::Stop, cfg::SPEED_STOP_PCT);
    set_servo_angle(cfg::SERVO_ANGLE_LEFT);
    enter_state(NavState::ScanLeft, hal::uptime_ms());
}

static void step_navigation(uint32_t now_ms) {
    const uint32_t elapsed_ms = now_ms - g_bot.state_enter_ms;
    const bool settled = elapsed_ms >= cfg::SERVO_SETTLE_MS;
    const bool can_ping = (now_ms - g_bot.last_ping_ms) >= cfg::MIN_PING_MS;

    switch (g_bot.nav_state) {
        case NavState::Cruise: {
            if (!settled || !can_ping) {
                break;
            }
            const uint16_t dist = measure_distance_cm(now_ms);
            g_bot.dist_center_cm = dist;
            if (dist == cfg::DIST_INVALID_CM) {
                ++g_bot.missed_reads;
                if (g_bot.missed_reads >= cfg::MAX_MISSED_READS) {
                    start_scan();
                } else if (g_bot.drive_mode == DriveMode::Forward) {
                    drive_motors(DriveMode::Forward, cfg::SPEED_CAUTIOUS_PCT);
                }
            } else if (dist < cfg::OBSTACLE_DIST_CM) {
                start_scan();
            } else {
                g_bot.missed_reads = 0U;
                drive_motors(DriveMode::Forward, cfg::SPEED_CRUISE_PCT);
            }
            break;
        }

        case NavState::ScanLeft:
            if (settled && can_ping) {
                g_bot.dist_left_cm = measure_distance_cm(now_ms);
                set_servo_angle(cfg::SERVO_ANGLE_RIGHT);
                enter_state(NavState::ScanRight, hal::uptime_ms());
            }
            break;

        case NavState::ScanRight:
            if (settled && can_ping) {
                g_bot.dist_right_cm = measure_distance_cm(now_ms);
                enter_state(NavState::Decide, hal::uptime_ms());
            }
            break;

        case NavState::Decide: {
            const uint16_t left = g_bot.dist_left_cm == cfg::DIST_INVALID_CM ? 0U : g_bot.dist_left_cm;
            const uint16_t right = g_bot.dist_right_cm == cfg::DIST_INVALID_CM ? 0U : g_bot.dist_right_cm;
            if (left < cfg::CLEAR_DIST_CM && right < cfg::CLEAR_DIST_CM) {
                center_and_wait();
            } else {
                const DriveMode turn = left >= right ? DriveMode::TurnL : DriveMode::TurnR;
                set_servo_angle(cfg::SERVO_ANGLE_CENTER);
                drive_motors(turn, cfg::SPEED_TURN_PCT);
                enter_state(NavState::Turning, hal::uptime_ms());
            }
            break;
        }

        case NavState::Turning:
            if (elapsed_ms >= cfg::TURN_DURATION_MS) {
                center_and_wait();
            }
            break;
    }
}

} // namespace app

// -----------------------------------------------------------------------------
// Entry Points
// -----------------------------------------------------------------------------
void setup() {
    app::g_bot.last_ping_ms = hal::uptime_ms() - cfg::MIN_PING_MS;
    app::center_and_wait();
}

void loop() {
    app::step_navigation(hal::uptime_ms());
}
