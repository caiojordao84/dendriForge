#pragma once

#include "protocol.h"

namespace cpp025 {

constexpr uint32_t CAMERA_TIMEOUT_MS = 300UL;
constexpr uint32_t RANGE_TIMEOUT_MS = 150UL;
constexpr uint32_t ECHO_TIMEOUT_US = 25'000UL;
constexpr uint32_t PING_PERIOD_US = 65'000UL;

struct MotorCommand {
    uint8_t left;
    uint8_t right;
};

uint16_t echo_distance_mm(uint32_t pulse_us);

class MotionController {
public:
    void receive(uint8_t byte, uint32_t now_ms);
    void range_sample(uint16_t distance_mm, uint32_t now_ms);
    MotorCommand command(uint32_t now_ms);
    uint16_t filtered_distance_mm() const;

private:
    void expire(uint32_t now_ms);

    ObservationDecoder decoder_;
    bool linked_ = false;
    uint8_t last_sequence_ = 0U;
    uint8_t valid_frames_ = 0U;
    int8_t offset_ = 0;
    uint32_t last_camera_ms_ = 0UL;

    uint16_t raw_distance_mm_ = 0U;
    uint32_t ema_q8_ = 0UL;
    uint32_t last_range_ms_ = 0UL;
};

} // namespace cpp025
