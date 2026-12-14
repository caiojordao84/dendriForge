#include "../CPP-010/cpp-010-oled-i2c-spi.cpp"

#include <cassert>
#include <vector>
#include <cstdint>
#include <cstddef>

// -----------------------------------------------------------------------------
// HAL mock
// -----------------------------------------------------------------------------
static uint32_t clock_ms = 0UL;
static std::vector<uint8_t> i2c_bytes;
static uint8_t last_i2c_addr = 0U;
static std::vector<uint8_t> spi_bytes;
static uint32_t spi_cs_transitions = 0UL;
static bool last_dc_level = false;

void hal::i2c_init(uint32_t clock_hz) {
    assert(clock_hz == 400000UL);
}
void hal::i2c_start(uint8_t address) {
    last_i2c_addr = address;
    assert(last_i2c_addr == cfg::I2C_ADDR_OLED);
    i2c_bytes.clear();
}
void hal::i2c_write_byte(uint8_t byte) {
    i2c_bytes.push_back(byte);
}
void hal::i2c_stop() {}

void hal::spi_init(uint32_t clock_hz) {
    assert(clock_hz == 4000000UL);
}
void hal::spi_cs(bool /*low*/) {
    ++spi_cs_transitions;
}
void hal::spi_dc(bool data) {
    last_dc_level = data;
}
void hal::spi_transfer(const uint8_t* buf, uint8_t length) {
    for (uint8_t i = 0U; i < length; ++i) {
        spi_bytes.push_back(buf[i]);
    }
}

void hal::gpio_set_output(uint8_t pin) {
    assert(pin < 32);
}
void hal::gpio_write(uint8_t pin, bool level) {
    if (pin == cfg::PIN_SPI_DC) {
        last_dc_level = level;
    }
}
uint32_t hal::uptime_ms() {
    return clock_ms;
}

// -----------------------------------------------------------------------------
// Helpers
// -----------------------------------------------------------------------------

static uint8_t fb_at(const app::OledDisplay& disp, uint8_t page, uint8_t col) {
    return disp.framebuffer[page * cfg::OLED_COLS_PER_PAGE + col];
}

static bool pixel_on(const app::OledDisplay& disp, uint8_t x, uint8_t y) {
    const uint8_t page = y / 8U;
    const uint8_t bit  = y % 8U;
    return (fb_at(disp, page, x) & (1U << bit)) != 0U;
}

// -----------------------------------------------------------------------------
// Tests
// -----------------------------------------------------------------------------

int main() {
    // ============ Active Backend (I2C or SPI) ============
#if OLED_BACKEND_I2C
    app::OledDisplay& disp = app::oled_i2c;
#elif OLED_BACKEND_SPI
    app::OledDisplay& disp = app::oled_spi;
#endif
    {
        setup();
        assert(app::g_oled == &disp);
        assert(disp.powered_on == true);
        assert(disp.contrast == 0x7FU);
        assert(disp.dirty_page_mask == 0U);
        assert(disp.last_update_ms == clock_ms);

#if OLED_BACKEND_I2C
        assert(!i2c_bytes.empty());
        assert(i2c_bytes[0] == cfg::I2C_DATA);
        assert(i2c_bytes.size() == cfg::OLED_COLS_PER_PAGE + 1U);
#elif OLED_BACKEND_SPI
        assert(last_dc_level == true);
        assert(spi_cs_transitions > 0UL);
        assert(spi_bytes.size() > cfg::OLED_FB_SIZE);
#endif

        // Re-init clears framebuffer and resets dirty mask.
        app::oled_init(disp);
        assert(disp.dirty_page_mask == 0U);
        for (size_t i = 0U; i < cfg::OLED_FB_SIZE; ++i) {
            assert(disp.framebuffer[i] == 0x00U);
        }

        // Draw demo + refresh.
        app::draw_demo(disp);

        // Border pixels must be on.
        for (uint8_t x = 0U; x < cfg::OLED_WIDTH; ++x) {
            assert(pixel_on(disp, x, 0U));
            assert(pixel_on(disp, x, cfg::OLED_HEIGHT - 1U));
        }
        for (uint8_t y = 0U; y < cfg::OLED_HEIGHT; ++y) {
            assert(pixel_on(disp, 0U, y));
            assert(pixel_on(disp, cfg::OLED_WIDTH - 1U, y));
        }

        // Diagonal pixels must be on (only up to height 64).
        for (uint8_t i = 0U; i < cfg::OLED_HEIGHT; ++i) {
            assert(pixel_on(disp, i, i));
        }

        // All pages dirty.
        assert(disp.dirty_page_mask == 0xFFU);

        // Refresh clears dirty mask and records timestamp.
        clock_ms = 1000UL;
        i2c_bytes.clear();
        spi_bytes.clear();
        app::oled_refresh(disp);
        assert(disp.dirty_page_mask == 0U);
        assert(disp.last_update_ms == clock_ms);

#if OLED_BACKEND_I2C
        assert(!i2c_bytes.empty());
        assert(i2c_bytes[0] == cfg::I2C_DATA);
#elif OLED_BACKEND_SPI
        assert(last_dc_level == true);
        assert(!spi_bytes.empty());
#endif
    }

    // ============ g_oled nullptr guard ============
    {
        app::g_oled = nullptr;
        assert(app::g_oled == nullptr);

        // loop() with g_oled == nullptr must not crash.
        clock_ms = 5000UL;
        loop();
    }

    // ============ Pointer-to-member page_region ============
    {
        // page_region returns a pointer into framebuffer at the right offset.
        uint8_t* p0 = app::page_region(disp, 0U);
        assert(p0 == &disp.framebuffer[0]);
        uint8_t* p1 = app::page_region(disp, 1U);
        assert(p1 == &disp.framebuffer[128U]);
        uint8_t* p7 = app::page_region(disp, 7U);
        assert(p7 == &disp.framebuffer[896U]);

        // Out-of-range page returns nullptr.
        assert(app::page_region(disp, 8U) == nullptr);
        assert(app::page_region(disp, 255U) == nullptr);
    }

    // ============ Reference to member byte ============
    {
        // oled_draw_pixel modifies via a reference (uint8_t& byte).
        app::oled_clear(disp);
        assert(!pixel_on(disp, 10U, 10U));
        app::oled_draw_pixel(disp, 10U, 10U, true);
        assert(pixel_on(disp, 10U, 10U));
        app::oled_draw_pixel(disp, 10U, 10U, false);
        assert(!pixel_on(disp, 10U, 10U));

        // Out-of-bounds coordinates are ignored.
        app::oled_draw_pixel(disp, 255U, 255U, true);
        app::oled_draw_pixel(disp, cfg::OLED_WIDTH, 0U, true);
        app::oled_draw_pixel(disp, 0U, cfg::OLED_HEIGHT, true);
    }

    // ============ Dirty page mask ============
    {
        app::oled_clear(disp);
        app::oled_draw_pixel(disp, 5U, 3U, true);  // page 0
        assert((disp.dirty_page_mask & 0x01U) != 0U);
        app::oled_draw_pixel(disp, 5U, 11U, true); // page 1
        assert((disp.dirty_page_mask & 0x02U) != 0U);

        app::oled_clear_page(disp, 0U);
        assert((disp.dirty_page_mask & 0x01U) == 0U);
    }

    // ============ Contrast ============
    {
        app::oled_set_contrast(disp, 0x3FU);
        assert(disp.contrast == 0x3FU);
        assert(disp.last_cmd == 0x3FU); // last byte sent as command
    }

    return 0;
}
