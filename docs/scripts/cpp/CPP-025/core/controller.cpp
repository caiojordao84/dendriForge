#include "controller.h"

namespace cpp025 {

uint16_t echo_distance_mm(uint32_t pulse_us) {
    if (pulse_us < 116UL || pulse_us > 23'200UL) {
        return 0U;
    }
    return static_cast<uint16_t>((pulse_us * 10UL + 29UL) / 58UL);
}

void MotionController::expire(uint32_t now_ms) {
    if (linked_ && now_ms - last_camera_ms_ >= CAMERA_TIMEOUT_MS) {
        linked_ = false;
        valid_frames_ = 0U;
        decoder_ = ObservationDecoder{};
    }
    if (raw_distance_mm_ != 0U && now_ms - last_range_ms_ >= RANGE_TIMEOUT_MS) {
        raw_distance_mm_ = 0U;
        ema_q8_ = 0UL;
    }
}

void MotionController::receive(uint8_t byte, uint32_t now_ms) {
    expire(now_ms);
    Observation sample{};
    if (!decoder_.push(byte, sample)) {
        return;
    }
    const uint8_t forward = (sample.sequence + 128U - last_sequence_) & SEQUENCE_MASK;
    if (linked_ && (forward == 0U || forward >= 64U)) {
        return;
    }
    linked_ = true;
    last_sequence_ = sample.sequence;
    last_camera_ms_ = now_ms;
    offset_ = sample.offset;
    if (!sample.valid) {
        valid_frames_ = 0U;
    } else if (valid_frames_ < 2U) {
        ++valid_frames_;
    }
}

void MotionController::range_sample(uint16_t distance_mm, uint32_t now_ms) {
    expire(now_ms);
    if (distance_mm < 20U || distance_mm > 4000U) {
        raw_distance_mm_ = 0U;
        ema_q8_ = 0UL;
        return;
    }
    const uint32_t sample_q8 = static_cast<uint32_t>(distance_mm) << 8U;
    ema_q8_ = raw_distance_mm_ == 0U ? sample_q8 : (3UL * ema_q8_ + sample_q8) / 4UL;
    raw_distance_mm_ = distance_mm;
    last_range_ms_ = now_ms;
}

MotorCommand MotionController::command(uint32_t now_ms) {
    expire(now_ms);
    if (valid_frames_ < 2U || raw_distance_mm_ <= 250U) {
        return {0U, 0U};
    }
    const int speed = (raw_distance_mm_ <= 450U || filtered_distance_mm() <= 450U) ? 64 : 120;
    const int turn = offset_ / 2;
    return {static_cast<uint8_t>(speed + turn), static_cast<uint8_t>(speed - turn)};
}

uint16_t MotionController::filtered_distance_mm() const {
    return static_cast<uint16_t>((ema_q8_ + 128UL) >> 8U);
}

} // namespace cpp025
