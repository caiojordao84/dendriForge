#include "protocol.h"

namespace cpp025 {

constexpr uint8_t START = 0xa5U;

static uint8_t crc8(const uint8_t* bytes, uint8_t length) {
    uint8_t crc = 0U;
    for (uint8_t i = 0U; i < length; ++i) {
        crc ^= bytes[i];
        for (uint8_t bit = 0U; bit < 8U; ++bit) {
            const bool high = (crc & 0x80U) != 0U;
            crc <<= 1U;
            if (high) {
                crc ^= 0x07U;
            }
        }
    }
    return crc;
}

void encode_observation(const Observation& sample, uint8_t (&packet)[PACKET_SIZE]) {
    const bool valid = sample.valid && sample.offset >= -STEERING_LIMIT &&
                       sample.offset <= STEERING_LIMIT;
    packet[0] = START;
    packet[1] = sample.sequence & SEQUENCE_MASK;
    packet[2] = valid ? 1U : 0U;
    packet[3] = static_cast<uint8_t>(STEERING_LIMIT + (valid ? sample.offset : 0));
    const uint8_t checksum = crc8(&packet[1], 3U);
    packet[4] = checksum >> 4U;
    packet[5] = checksum & 0x0fU;
}

bool ObservationDecoder::push(uint8_t byte, Observation& sample) {
    if (byte == START) {
        used_ = 0;
        receiving_ = true;
        return false;
    }
    if (!receiving_ || (byte & 0x80U) != 0U) {
        receiving_ = false;
        return false;
    }
    body_[used_++] = byte;
    if (used_ != sizeof(body_)) {
        return false;
    }

    receiving_ = false;
    const uint8_t checksum = crc8(body_, 3U);
    if (body_[1] > 1U || body_[2] > 2U * STEERING_LIMIT ||
        (body_[1] == 0U && body_[2] != STEERING_LIMIT) ||
        body_[3] != (checksum >> 4U) || body_[4] != (checksum & 0x0fU)) {
        return false;
    }
    sample.sequence = body_[0];
    sample.valid = body_[1] == 1U;
    sample.offset = static_cast<int8_t>(static_cast<int>(body_[2]) - STEERING_LIMIT);
    return true;
}

} // namespace cpp025
