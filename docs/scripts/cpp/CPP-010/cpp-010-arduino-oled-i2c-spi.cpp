/**
 * @file cpp-010-arduino-oled-i2c-spi.cpp
 * @brief Arduino-targeted OLED I2C/SPI driver in two configurations (CPP-010).
 *
 * Mirrors the deterministic pointer, reference, member access, nullptr,
 * pointer-to-member (->*), and framebuffer behavior of
 * cpp-010-oled-i2c-spi.cpp using the Arduino Wire and SPI libraries.
 * Select the backend with OLED_BACKEND_I2C / OLED_BACKEND_SPI (default I2C).
 */

#include <Arduino.h>
#include <Wire.h>
#include <SPI.h>
#include <stdint.h>
#include <stddef.h>

// -----------------------------------------------------------------------------
// Backend Selection
// -----------------------------------------------------------------------------

#ifndef OLED_BACKEND_I2C
#define OLED_BACKEND_I2C 1
#endif
#ifndef OLED_BACKEND_SPI
#define OLED_BACKEND_SPI 0
#endif

static_assert(OLED_BACKEND_I2C + OLED_BACKEND_SPI == 1U,
              "select exactly one OLED backend (I2C or SPI)");

// -----------------------------------------------------------------------------
// OLED Geometry & Command Set (SSD1306-compatible subset)
// -----------------------------------------------------------------------------
namespace cfg {

constexpr uint8_t  OLED_WIDTH        = 128U;
constexpr uint8_t  OLED_HEIGHT       = 64U;
constexpr uint8_t  OLED_PAGES        = OLED_HEIGHT / 8U; // 8 pages
constexpr uint8_t  OLED_COLS_PER_PAGE = OLED_WIDTH;       // 128 columns
constexpr size_t   OLED_FB_SIZE       = OLED_PAGES * OLED_COLS_PER_PAGE; // 1024 bytes

// I2C
constexpr uint8_t  I2C_ADDR_OLED     = 0x3CU;
constexpr uint8_t  I2C_CMD           = 0x00U; // Co=0, D/C#=0
constexpr uint8_t  I2C_DATA          = 0x40U; // Co=0, D/C#=1

// SPI
constexpr uint8_t  PIN_SPI_CS        = 10U;
constexpr uint8_t  PIN_SPI_DC        = 9U;

// Commands
constexpr uint8_t  CMD_DISPLAY_OFF   = 0xAEU;
constexpr uint8_t  CMD_DISPLAY_ON    = 0xAFU;
constexpr uint8_t  CMD_SET_MEM_MODE  = 0x20U;
constexpr uint8_t  CMD_SET_COL_RANGE = 0x21U;
constexpr uint8_t  CMD_SET_PAGE_RANGE= 0x22U;
constexpr uint8_t  CMD_SET_START_LINE= 0x40U;
constexpr uint8_t  CMD_SET_CONTRAST  = 0x81U;

// Backend type
enum class Backend : uint8_t { I2C = 0U, SPI = 1U };

} // namespace cfg

// -----------------------------------------------------------------------------
// Hardware Abstraction Layer (HAL) over Arduino Wire / SPI
// -----------------------------------------------------------------------------
namespace hal {

void i2c_init(uint32_t clock_hz) {
    Wire.begin();
    Wire.setClock(static_cast<uint32_t>(clock_hz));
}

void i2c_start(uint8_t address) {
    Wire.beginTransmission(address);
}

void i2c_write_byte(uint8_t byte) {
    Wire.write(byte);
}

void i2c_stop() {
    Wire.endTransmission();
}

void spi_init(uint32_t clock_hz) {
    SPI.begin();
}

void spi_cs(bool low) {
    digitalWrite(cfg::PIN_SPI_CS, low ? LOW : HIGH);
}

void spi_dc(bool data) {
    digitalWrite(cfg::PIN_SPI_DC, data ? HIGH : LOW);
}

void spi_transfer(const uint8_t* buf, uint8_t length) {
    for (uint8_t i = 0U; i < length; ++i) {
        SPI.transfer(buf[i]);
    }
}

void gpio_set_output(uint8_t pin) {
    pinMode(pin, OUTPUT);
}

void gpio_write(uint8_t pin, bool level) {
    digitalWrite(pin, level ? HIGH : LOW);
}

uint32_t uptime_ms() {
    return millis();
}

} // namespace hal

// -----------------------------------------------------------------------------
// OLED Display State & Framebuffer
// -----------------------------------------------------------------------------
namespace app {

struct OledDisplay {
    cfg::Backend backend;
    uint8_t      i2c_addr;
    uint8_t      contrast;
    bool         powered_on;
    uint8_t      page;
    uint8_t      column;
    uint8_t      framebuffer[cfg::OLED_FB_SIZE];
    uint8_t      dirty_page_mask;
    uint8_t      last_cmd;
    uint8_t      last_data_byte;
    uint32_t     last_update_ms;
};

// Pointer-to-member type for selecting the framebuffer array.
using PagePtr = uint8_t (OledDisplay::*)[cfg::OLED_FB_SIZE];

#if OLED_BACKEND_I2C
static OledDisplay oled_i2c = {
    cfg::Backend::I2C, cfg::I2C_ADDR_OLED, 0x7FU, false,
    0U, 0U, {0}, 0U, 0U, 0U, 0UL
};
#elif OLED_BACKEND_SPI
static OledDisplay oled_spi = {
    cfg::Backend::SPI, 0U, 0x7FU, false,
    0U, 0U, {0}, 0U, 0U, 0U, 0UL
};
#endif

static OledDisplay* g_oled = nullptr;

// -----------------------------------------------------------------------------
// Low-Level Backend Helpers
// -----------------------------------------------------------------------------

static void oled_send_cmd(OledDisplay& disp, uint8_t cmd) {
    disp.last_cmd = cmd;
    if (disp.backend == cfg::Backend::I2C) {
        hal::i2c_start(disp.i2c_addr);
        hal::i2c_write_byte(cfg::I2C_CMD);
        hal::i2c_write_byte(cmd);
        hal::i2c_stop();
    } else {
        hal::spi_dc(false);
        hal::spi_cs(true);
        hal::spi_transfer(&cmd, 1U);
        hal::spi_cs(false);
    }
}

static void oled_send_data(OledDisplay& disp, const uint8_t* buf, uint8_t len) {
    for (uint8_t i = 0U; i < len; ++i) {
        disp.last_data_byte = buf[i];
    }
    if (disp.backend == cfg::Backend::I2C) {
        hal::i2c_start(disp.i2c_addr);
        hal::i2c_write_byte(cfg::I2C_DATA);
        for (uint8_t i = 0U; i < len; ++i) {
            hal::i2c_write_byte(buf[i]);
        }
        hal::i2c_stop();
    } else {
        hal::spi_dc(true);
        hal::spi_cs(true);
        hal::spi_transfer(buf, len);
        hal::spi_cs(false);
    }
}

// -----------------------------------------------------------------------------
// Framebuffer Helpers (pointer-to-member, reference, nullptr)
// -----------------------------------------------------------------------------

static uint8_t* page_region(OledDisplay& disp, uint8_t page) {
    // Pointer-to-member: obtain the framebuffer array, then offset by page.
    static const PagePtr fb_ptr = &OledDisplay::framebuffer;
    if (page >= cfg::OLED_PAGES) {
        return nullptr;
    }
    return ((&disp)->*fb_ptr) + static_cast<size_t>(page) * cfg::OLED_COLS_PER_PAGE;
}

static void oled_clear_page(OledDisplay& disp, uint8_t page) {
    uint8_t* region = page_region(disp, page);
    if (region == nullptr) {
        return;
    }
    for (uint8_t col = 0U; col < cfg::OLED_COLS_PER_PAGE; ++col) {
        region[col] = 0x00U;
    }
    disp.dirty_page_mask = static_cast<uint8_t>(
        disp.dirty_page_mask & static_cast<uint8_t>(~(1U << page)));
}

static void oled_draw_pixel(OledDisplay& disp,
                            uint8_t x, uint8_t y, bool on) {
    if (x >= cfg::OLED_WIDTH || y >= cfg::OLED_HEIGHT) {
        return;
    }
    const uint8_t page = static_cast<uint8_t>(y / 8U);
    const uint8_t bit  = static_cast<uint8_t>(y % 8U);
    uint8_t* region = page_region(disp, page);
    if (region == nullptr) {
        return;
    }
    uint8_t& byte = region[x];
    if (on) {
        byte = static_cast<uint8_t>(byte | (1U << bit));
    } else {
        byte = static_cast<uint8_t>(byte & static_cast<uint8_t>(~(1U << bit)));
    }
    disp.dirty_page_mask = static_cast<uint8_t>(disp.dirty_page_mask | (1U << page));
}

// -----------------------------------------------------------------------------
// Public API
// -----------------------------------------------------------------------------

static void oled_init(OledDisplay& disp) {
    disp.powered_on = false;
    disp.contrast   = 0x7FU;
    disp.page       = 0U;
    disp.column     = 0U;
    disp.dirty_page_mask = 0U;
    disp.last_update_ms  = 0UL;

    for (size_t i = 0U; i < cfg::OLED_FB_SIZE; ++i) {
        disp.framebuffer[i] = 0x00U;
    }

    oled_send_cmd(disp, cfg::CMD_DISPLAY_OFF);
    oled_send_cmd(disp, cfg::CMD_SET_MEM_MODE);
    oled_send_cmd(disp, 0x00U);
    oled_send_cmd(disp, cfg::CMD_SET_START_LINE);
    oled_send_cmd(disp, cfg::CMD_SET_CONTRAST);
    oled_send_cmd(disp, disp.contrast);
    oled_send_cmd(disp, cfg::CMD_DISPLAY_ON);

    disp.powered_on = true;
}

static void oled_clear(OledDisplay& disp) {
    for (uint8_t p = 0U; p < cfg::OLED_PAGES; ++p) {
        oled_clear_page(disp, p);
    }
    disp.dirty_page_mask = 0xFFU;
}

static void oled_set_contrast(OledDisplay& disp, uint8_t contrast) {
    disp.contrast = contrast;
    oled_send_cmd(disp, cfg::CMD_SET_CONTRAST);
    oled_send_cmd(disp, contrast);
}

static void oled_refresh(OledDisplay& disp) {
    if (!disp.powered_on) {
        return;
    }
    const uint8_t mask = disp.dirty_page_mask;
    disp.dirty_page_mask = 0U;

    for (uint8_t p = 0U; p < cfg::OLED_PAGES; ++p) {
        if ((mask & (1U << p)) == 0U) {
            continue;
        }
        uint8_t* region = page_region(disp, p);
        if (region == nullptr) {
            continue;
        }
        oled_send_cmd(disp, cfg::CMD_SET_COL_RANGE);
        oled_send_cmd(disp, 0U);
        oled_send_cmd(disp, static_cast<uint8_t>(cfg::OLED_WIDTH - 1U));
        oled_send_cmd(disp, cfg::CMD_SET_PAGE_RANGE);
        oled_send_cmd(disp, p);
        oled_send_cmd(disp, p);
        oled_send_data(disp, region, cfg::OLED_COLS_PER_PAGE);
    }
    disp.last_update_ms = hal::uptime_ms();
}

// -----------------------------------------------------------------------------
// Demo Pattern: draw a border and a diagonal line
// -----------------------------------------------------------------------------

static void draw_demo(OledDisplay& disp) {
    oled_clear(disp);
    const uint8_t w = cfg::OLED_WIDTH;
    const uint8_t h = cfg::OLED_HEIGHT;

    for (uint8_t x = 0U; x < w; ++x) {
        oled_draw_pixel(disp, x, 0U, true);
        oled_draw_pixel(disp, x, h - 1U, true);
    }
    for (uint8_t y = 0U; y < h; ++y) {
        oled_draw_pixel(disp, 0U, y, true);
        oled_draw_pixel(disp, w - 1U, y, true);
    }

    OledDisplay& ref = disp;
    for (uint8_t i = 0U; i < (w < h ? w : h); ++i) {
        oled_draw_pixel(ref, i, i, true);
    }
}

} // namespace app

// -----------------------------------------------------------------------------
// Entry Points
// -----------------------------------------------------------------------------

void setup() {
#if OLED_BACKEND_I2C
    hal::i2c_init(400000UL);
    app::g_oled = &app::oled_i2c;
    app::oled_init(app::oled_i2c);
#elif OLED_BACKEND_SPI
    hal::spi_init(4000000UL);
    hal::gpio_set_output(cfg::PIN_SPI_CS);
    hal::gpio_set_output(cfg::PIN_SPI_DC);
    app::g_oled = &app::oled_spi;
    app::oled_init(app::oled_spi);
#endif
    app::draw_demo(*app::g_oled);
    app::oled_refresh(*app::g_oled);
}

void loop() {
    const uint32_t now_ms = hal::uptime_ms();
    if (app::g_oled != nullptr &&
        (now_ms - app::g_oled->last_update_ms) >= 1000UL) {
        app::oled_refresh(*app::g_oled);
    }
}
