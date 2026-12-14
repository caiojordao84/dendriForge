#include "../CPP-024/cpp-024-ultrasonic-servo-robot-car.cpp"

#include <cassert>
#include <vector>
static bool gpio[8];
static uint16_t motor_pwm[3];
static uint16_t servo_us;
static uint32_t clock_ms;
static uint32_t echo_us;
static std::vector<uint32_t> ping_ms;
void hal::gpio_write(uint8_t pin, bool high) {
    assert(pin < 8);
    gpio[pin] = high;
}
void hal::delay_us(uint32_t us) {
    assert(us == 2 || us == 10);
}
uint32_t hal::uptime_ms() {
    return clock_ms;
}
uint32_t hal::pulse_in_us(uint8_t pin, bool level, uint32_t timeout) {
    assert(pin == 3 && level && timeout == 25000 && !gpio[2]);
    if (!ping_ms.empty()) {
        assert(clock_ms - ping_ms.back() >= 65);
    }
    ping_ms.push_back(clock_ms);
    clock_ms += (echo_us != 0 ? echo_us : timeout) / 1000;
    return echo_us;
}
void hal::servo_write_us(uint8_t channel, uint16_t pulse) {
    assert(channel == 0);
    servo_us = pulse;
}
void hal::pwm_write_duty(uint8_t channel, uint16_t duty) {
    assert(channel == 1 || channel == 2);
    motor_pwm[channel] = duty;
}
static void run_at(uint32_t time, uint32_t pulse = 0) {
    assert(clock_ms <= time);
    clock_ms = time;
    echo_us = pulse;
    loop();
    assert(motor_pwm[1] == motor_pwm[2]);
}

int main() {
    setup();
    assert(servo_us == 1500 && motor_pwm[1] == 0);
    run_at(249);
    assert(ping_ms.empty());
    run_at(250);
    run_at(314);
    assert(ping_ms.size() == 1 && motor_pwm[1] == 0);
    run_at(315);
    assert(motor_pwm[1] == 0);
    run_at(380);
    assert(motor_pwm[1] == 0 && servo_us == 2166 && clock_ms == 405);
    run_at(654);
    assert(ping_ms.size() == 3);
    run_at(655);
    assert(servo_us == 833 && clock_ms == 680);
    run_at(929);
    assert(ping_ms.size() == 4);
    run_at(930);
    run_at(955);
    assert(ping_ms.size() == 5 && servo_us == 1500 && motor_pwm[1] == 0);

    run_at(1204);
    assert(ping_ms.size() == 5);
    run_at(1205, 2900);
    assert(motor_pwm[1] == 767 && gpio[4] && !gpio[5] && gpio[6] && !gpio[7]);
    run_at(1270);
    assert(motor_pwm[1] == 358);
    run_at(1335);
    assert(motor_pwm[1] == 358);
    run_at(1400);
    assert(motor_pwm[1] == 0);
    run_at(1675, 2320);
    run_at(1927);
    run_at(1952);
    assert(motor_pwm[1] == 614 && !gpio[4] && gpio[5] && gpio[6] && !gpio[7]);
    run_at(2352);
    assert(motor_pwm[1] == 0 && servo_us == 1500);
    run_at(2601, 1160);
    assert(ping_ms.size() == 11);
    run_at(2602, 1160);
    assert(ping_ms.size() == 12 && motor_pwm[1] == 0 && servo_us == 2166);
}
