#pragma once

#include <stdint.h>

namespace cpp025 {

constexpr uint32_t LINK_BAUD = 9600UL;
constexpr uint8_t PACKET_SIZE = 6U;
constexpr uint8_t SEQUENCE_MASK = 0x7fU;
constexpr int8_t STEERING_LIMIT = 63;

struct Observation {
    uint8_t sequence;
    bool valid;
    int8_t offset;
};

void encode_observation(const Observation& sample, uint8_t (&packet)[PACKET_SIZE]);

class ObservationDecoder {
public:
    bool push(uint8_t byte, Observation& sample);

private:
    uint8_t body_[PACKET_SIZE - 1U] = {};
    uint8_t used_ = 0;
    bool receiving_ = false;
};

} // namespace cpp025
