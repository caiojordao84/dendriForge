#pragma once

#include <stddef.h>
#include <stdint.h>

namespace cpp025 {

struct GrayFrame {
    const uint8_t* pixels;
    size_t size;
    uint16_t width;
    uint16_t height;
};

struct GuideReading {
    bool valid;
    int8_t offset;
};

GuideReading detect_guide(const GrayFrame& frame);

} // namespace cpp025
