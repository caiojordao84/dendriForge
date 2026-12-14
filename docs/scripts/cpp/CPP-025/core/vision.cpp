#include "vision.h"
#include "protocol.h"

namespace cpp025 {

GuideReading detect_guide(const GrayFrame& frame) {
    constexpr uint8_t GRID_COLUMNS = 12U;
    constexpr uint8_t GRID_ROWS = 6U;
    constexpr uint8_t DARK_MAX = 80U;
    constexpr uint8_t LIGHT_MIN = 160U;
    if (!frame.pixels || frame.width < GRID_COLUMNS || frame.height < 2U * GRID_ROWS ||
        static_cast<uint32_t>(frame.width) * frame.height != frame.size) {
        return {false, 0};
    }

    const uint16_t bottom = frame.height / 2U;
    uint8_t dark_samples = 0U;
    uint8_t light_samples = 0U;
    int16_t column_sum = 0;
    for (uint8_t y = 0U; y < GRID_ROWS; ++y) {
        const uint16_t row = bottom + static_cast<uint32_t>(2U * y + 1U) *
                             (frame.height - bottom) / (2U * GRID_ROWS);
        for (uint8_t x = 0U; x < GRID_COLUMNS; ++x) {
            const uint16_t column = static_cast<uint32_t>(2U * x + 1U) *
                                    frame.width / (2U * GRID_COLUMNS);
            const uint8_t value = frame.pixels[static_cast<size_t>(row) * frame.width + column];
            if (value <= DARK_MAX) {
                ++dark_samples;
                column_sum += static_cast<int16_t>(2 * x - (GRID_COLUMNS - 1));
            } else if (value >= LIGHT_MIN) {
                ++light_samples;
            }
        }
    }
    if (dark_samples < 4U || dark_samples > 36U || light_samples < 24U) {
        return {false, 0};
    }
    const int16_t span = (GRID_COLUMNS - 1) * dark_samples;
    return {true, static_cast<int8_t>(static_cast<int32_t>(column_sum) * STEERING_LIMIT / span)};
}

} // namespace cpp025
