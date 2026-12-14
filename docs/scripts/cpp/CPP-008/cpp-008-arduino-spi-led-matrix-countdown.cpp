/**
 * @file cpp-008-arduino-spi-led-matrix-countdown.cpp
 * @brief SPI-driven 8x8 LED matrix countdown (CPP-008).
 *
 * Scan two-byte frames [row select, column data]. Use a complete glyph per
 * refresh and exercise all ten compound assignments in timing or bit packing.
 */

#include <Arduino.h>
#include <SPI.h>
#include <stdint.h>

namespace cfg {

constexpr uint8_t PIN_SPI_CS = 10U;
constexpr uint32_t SPI_CLOCK_HZ = 1'000'000UL;
constexpr uint8_t SPI_FRAME_BYTES = 2U;
constexpr uint8_t MATRIX_ROWS = 8U;
constexpr uint8_t MATRIX_COLS = 8U;
constexpr uint32_t ROW_SCAN_PERIOD_US = 2000UL;
constexpr uint32_t COUNTDOWN_STEP_US = 1'000'000UL;
constexpr uint8_t COUNTDOWN_START = 9U;

// 8x8 pixel bitmaps for digits 0..9 (1 byte per row, bit 7 = leftmost col)
constexpr uint8_t DIGIT_FONT[10][MATRIX_ROWS] = {
    // 0
    {0x3CU, 0x66U, 0x6EU, 0x76U, 0x66U, 0x66U, 0x3CU, 0x00U},
    // 1
    {0x18U, 0x38U, 0x18U, 0x18U, 0x18U, 0x18U, 0x7EU, 0x00U},
    // 2
    {0x3CU, 0x66U, 0x06U, 0x1CU, 0x30U, 0x60U, 0x7EU, 0x00U},
    // 3
    {0x3CU, 0x66U, 0x06U, 0x1CU, 0x06U, 0x66U, 0x3CU, 0x00U},
    // 4
    {0x0CU, 0x1CU, 0x3CU, 0x6CU, 0x7EU, 0x0CU, 0x0CU, 0x00U},
    // 5
    {0x7EU, 0x60U, 0x7CU, 0x06U, 0x06U, 0x66U, 0x3CU, 0x00U},
    // 6
    {0x3CU, 0x60U, 0x7CU, 0x66U, 0x66U, 0x66U, 0x3CU, 0x00U},
    // 7
    {0x7EU, 0x06U, 0x0CU, 0x18U, 0x30U, 0x30U, 0x30U, 0x00U},
    // 8
    {0x3CU, 0x66U, 0x66U, 0x3CU, 0x66U, 0x66U, 0x3CU, 0x00U},
    // 9
    {0x3CU, 0x66U, 0x66U, 0x3EU, 0x06U, 0x0CU, 0x38U, 0x00U}
};

} // namespace cfg

namespace hal {

static SPISettings settings;

void gpio_set_output(uint8_t pin) {
    pinMode(pin, OUTPUT);
}

void gpio_write(uint8_t pin, bool level) {
    digitalWrite(pin, level ? HIGH : LOW);
}

void spi_init(uint32_t clock_hz) {
    SPI.begin();
    settings = SPISettings(clock_hz, MSBFIRST, SPI_MODE0);
}

void spi_begin_transaction() {
    SPI.beginTransaction(settings);
}

void spi_transfer(const uint8_t* tx_buf, uint8_t length) {
    for (uint8_t i = 0U; i < length; ++i) {
        SPI.transfer(tx_buf[i]);
    }
}

void spi_end_transaction() {
    SPI.endTransaction();
}

uint32_t uptime_us() {
    return micros();
}

} // namespace hal

namespace app {

struct MatrixController {
    uint8_t framebuffer[cfg::MATRIX_ROWS];
    uint8_t last_spi_tx[cfg::SPI_FRAME_BYTES];
    uint8_t active_row;
    uint8_t current_digit;
    uint8_t tx_xor_acc;
    bool countdown_done;
    uint32_t last_scan_us;
    uint32_t countdown_started_us;
    uint32_t spi_frames_sent;
    uint32_t row_scan_hz;
    uint32_t frame_refresh_millihz;
};

static MatrixController g_mat;

static uint8_t pack_row_bits(const uint8_t pixels[cfg::MATRIX_COLS]) {
    uint8_t packed = 0U;
    for (uint8_t col = 0U; col < cfg::MATRIX_COLS; ++col) {
        packed <<= 1U;
        if (pixels[col] != 0U) {
            packed |= 1U;
        }
    }
    return packed;
}

static void load_digit_into_framebuffer(uint8_t digit) {
    for (uint8_t row = 0U; row < cfg::MATRIX_ROWS; ++row) {
        uint8_t raw_row = cfg::DIGIT_FONT[digit][row];
        uint8_t pixels[cfg::MATRIX_COLS];
        for (uint8_t col = cfg::MATRIX_COLS; col > 0U; --col) {
            uint8_t pixel = raw_row;
            pixel &= 1U;
            pixels[col - 1U] = pixel;
            raw_row >>= 1U;
        }
        g_mat.framebuffer[row] = pack_row_bits(pixels);
    }
}

static void compute_scan_frequencies() {
    uint32_t frame_period_us = cfg::ROW_SCAN_PERIOD_US;
    frame_period_us *= cfg::MATRIX_ROWS;
    g_mat.row_scan_hz = 1'000'000UL / cfg::ROW_SCAN_PERIOD_US;
    g_mat.frame_refresh_millihz = 1'000'000'000UL / frame_period_us;
}

static void update_countdown(uint32_t now_us) {
    if (g_mat.countdown_done) {
        return;
    }

    uint32_t seconds = now_us - g_mat.countdown_started_us;
    seconds /= cfg::COUNTDOWN_STEP_US;
    uint8_t digit = 0U;
    if (seconds < cfg::COUNTDOWN_START) {
        digit = cfg::COUNTDOWN_START;
        digit -= static_cast<uint8_t>(seconds);
    }
    if (digit != g_mat.current_digit) {
        g_mat.current_digit = digit;
        load_digit_into_framebuffer(digit);
    }
    g_mat.countdown_done = digit == 0U;
}

static void scan_next_row(uint32_t now_us) {
    if (g_mat.active_row == 0U) {
        // A new digit takes effect at the start of an eight-row refresh.
        update_countdown(now_us);
    }

    uint8_t row_select = 1U;
    row_select <<= g_mat.active_row;
    g_mat.last_spi_tx[0] = row_select;
    g_mat.last_spi_tx[1] = g_mat.framebuffer[g_mat.active_row];
    g_mat.tx_xor_acc ^= g_mat.last_spi_tx[0];
    g_mat.tx_xor_acc ^= g_mat.last_spi_tx[1];

    g_mat.last_scan_us = hal::uptime_us();
    hal::spi_begin_transaction();
    hal::gpio_write(cfg::PIN_SPI_CS, false);
    hal::spi_transfer(g_mat.last_spi_tx, cfg::SPI_FRAME_BYTES);
    hal::gpio_write(cfg::PIN_SPI_CS, true);
    hal::spi_end_transaction();

    g_mat.spi_frames_sent += 1UL;
    g_mat.active_row += 1U;
    g_mat.active_row %= cfg::MATRIX_ROWS;
}

} // namespace app

void setup() {
    // Set the output latch high before enabling the active-low select pin.
    hal::gpio_write(cfg::PIN_SPI_CS, true);
    hal::gpio_set_output(cfg::PIN_SPI_CS);
    hal::spi_init(cfg::SPI_CLOCK_HZ);

    app::g_mat = {};
    app::g_mat.current_digit = cfg::COUNTDOWN_START;
    app::compute_scan_frequencies();
    app::load_digit_into_framebuffer(cfg::COUNTDOWN_START);
    const uint32_t now_us = hal::uptime_us();
    app::g_mat.countdown_started_us = now_us;
    app::scan_next_row(now_us);
}

void loop() {
    const uint32_t now_us = hal::uptime_us();
    if ((now_us - app::g_mat.last_scan_us) >= cfg::ROW_SCAN_PERIOD_US) {
        // Late scans send one row and resume the cadence from this scan.
        app::scan_next_row(now_us);
    }
}
