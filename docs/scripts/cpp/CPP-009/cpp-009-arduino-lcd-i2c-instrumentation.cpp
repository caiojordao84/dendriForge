/**
 * @file cpp-009-arduino-lcd-i2c-instrumentation.cpp
 * @brief Arduino-targeted I2C instrumentation LCD driver (CPP-009).
 *
 * Mirrors the deterministic conditional operator, comma operator, function
 * arguments, string literals and escape sequences, plus I2C command/data
 * frame sequencing, text alignment and truncation of
 * cpp-009-lcd-i2c-instrumentation.cpp using the Arduino Wire library.
 */

#include <Arduino.h>
#include <Wire.h>
#include <stdint.h>
#include <stddef.h>

// -----------------------------------------------------------------------------
// I2C Address, Display Geometry & Command Set
// -----------------------------------------------------------------------------
namespace cfg {

constexpr uint8_t  I2C_ADDR_LCD     = 0x27U;
constexpr uint8_t  LCD_COLS         = 16U;
constexpr uint8_t  LCD_ROWS         = 2U;
constexpr uint8_t  LCD_CHARS_MAX    = LCD_COLS * LCD_ROWS;

// LCD instruction set (HD44780-compatible, 4-bit mode commands)
constexpr uint8_t  CMD_CLEAR        = 0x01U;
constexpr uint8_t  CMD_HOME         = 0x02U;
constexpr uint8_t  CMD_ENTRY_MODE   = 0x06U;
constexpr uint8_t  CMD_DISPLAY_ON   = 0x0CU;
constexpr uint8_t  CMD_FUNCTION_SET = 0x28U;

// Register select: 0 = command, 1 = data
constexpr uint8_t  RS_COMMAND       = 0x00U;
constexpr uint8_t  RS_DATA          = 0x01U;

// Backlight bit
constexpr uint8_t  BACKLIGHT_ON     = 0x08U;

// Alignment modes
enum class Align : uint8_t { Left = 0U, Center = 1U, Right = 2U };

} // namespace cfg

// -----------------------------------------------------------------------------
// Hardware Abstraction Layer (HAL) over Arduino Wire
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

bool i2c_write_burst(const uint8_t* buf, uint8_t length) {
    for (uint8_t i = 0U; i < length; ++i) {
        Wire.write(buf[i]);
    }
    return true;
}

void i2c_stop() {
    Wire.endTransmission();
}

uint32_t uptime_ms() {
    return millis();
}

} // namespace hal

// -----------------------------------------------------------------------------
// LCD I2C Driver State
// -----------------------------------------------------------------------------
namespace app {

struct LcdState {
    uint8_t  backlight;
    bool     display_on;
    bool     cursor_on;
    bool     blink_on;
    uint8_t  col;
    uint8_t  row;
    cfg::Align align;
    char     line_buf[cfg::LCD_ROWS][cfg::LCD_COLS];
    uint8_t  last_i2c_addr;
    uint8_t  last_rs;
    uint8_t  i2c_frame[cfg::LCD_COLS + 2U];
    uint8_t  i2c_frame_len;
    uint32_t last_write_ms;
};

static LcdState lcd = {
    cfg::BACKLIGHT_ON,
    true,
    false,
    false,
    0U,
    0U,
    cfg::Align::Left,
    {},
    cfg::I2C_ADDR_LCD,
    cfg::RS_COMMAND,
    {0},
    0U,
    0UL
};

// -----------------------------------------------------------------------------
// Low-Level I2C Helpers
// -----------------------------------------------------------------------------

static void lcd_send_raw(uint8_t rs, uint8_t data) {
    const uint8_t frame[2U] = {static_cast<uint8_t>(rs | lcd.backlight), data};
    hal::i2c_start(cfg::I2C_ADDR_LCD);
    hal::i2c_write_byte(frame[0U]);
    hal::i2c_write_byte(frame[1U]);
    hal::i2c_stop();
    lcd.last_i2c_addr = cfg::I2C_ADDR_LCD;
    lcd.last_rs       = rs;
}

static void lcd_command(uint8_t cmd) {
    lcd_send_raw(cfg::RS_COMMAND, cmd);
}

static void lcd_data(uint8_t ch) {
    lcd_send_raw(cfg::RS_DATA, ch);
}

// -----------------------------------------------------------------------------
// Alignment & Truncation
// -----------------------------------------------------------------------------

static uint8_t align_column(const char* text, uint8_t len, cfg::Align align) {
    (void)text; // Kept for signature clarity; length drives the alignment math.
    // Ternary operator selects the alignment base column.
    const uint8_t base = (align == cfg::Align::Left)   ? 0U
                       : (align == cfg::Align::Center) ? (cfg::LCD_COLS - len) / 2U
                                                       : (cfg::LCD_COLS >= len)
                                                           ? cfg::LCD_COLS - len
                                                           : 0U;
    return base;
}

static uint8_t strnlen_bounded(const char* src, uint8_t max_chars) {
    uint8_t n = 0U;
    while (n < max_chars && src[n] != '\0') {
        ++n;
    }
    return n;
}

static uint8_t fit_text(char* dst, const char* src, uint8_t max_chars) {
    // Comma operator: evaluate source length, then copy bounded by max_chars.
    uint8_t copied = 0U;
    const uint8_t src_len = strnlen_bounded(src, max_chars);
    while (copied < max_chars && src[copied] != '\0') {
        dst[copied] = src[copied];
        ++copied;
    }
    // Pad remaining cells with spaces.
    while (copied < max_chars) {
        dst[copied] = ' ';
        ++copied;
    }
    return src_len;
}

// -----------------------------------------------------------------------------
// Public API
// -----------------------------------------------------------------------------

static void lcd_init() {
    lcd_command(cfg::CMD_FUNCTION_SET);
    lcd_command(cfg::CMD_DISPLAY_ON);
    lcd_command(cfg::CMD_CLEAR);
    lcd_command(cfg::CMD_ENTRY_MODE);
    lcd.col = 0U;
    lcd.row = 0U;
    lcd.backlight = cfg::BACKLIGHT_ON;
}

static void lcd_clear() {
    lcd_command(cfg::CMD_CLEAR);
    for (uint8_t r = 0U; r < cfg::LCD_ROWS; ++r) {
        for (uint8_t c = 0U; c < cfg::LCD_COLS; ++c) {
            lcd.line_buf[r][c] = ' ';
        }
    }
    lcd.col = 0U;
    lcd.row = 0U;
}

static void lcd_set_cursor(uint8_t col, uint8_t row) {
    lcd.col = (col < cfg::LCD_COLS) ? col : cfg::LCD_COLS - 1U;
    lcd.row = (row < cfg::LCD_ROWS) ? row : cfg::LCD_ROWS - 1U;
}

static void lcd_set_align(cfg::Align align) {
    lcd.align = align;
}

static void lcd_write(const char* text) {
    const uint8_t row_capacity = static_cast<uint8_t>(cfg::LCD_COLS - lcd.col);
    char row_buf[cfg::LCD_COLS];

    const uint8_t copied = fit_text(row_buf, text, row_capacity);

    // Write characters at the current cursor position first.
    for (uint8_t i = 0U; i < copied; ++i) {
        lcd.line_buf[lcd.row][lcd.col + i] = row_buf[i];
        lcd_data(static_cast<uint8_t>(row_buf[i]));
    }

    // Comma operator: advance col then wrap row when the line ends.
    lcd.col = static_cast<uint8_t>(lcd.col + copied),
    lcd.row = (lcd.col >= cfg::LCD_COLS) ? static_cast<uint8_t>(lcd.row + 1U) : lcd.row;
    if (lcd.row >= cfg::LCD_ROWS) {
        lcd.row = 0U;
    }
}

static void lcd_write_aligned(const char* text, cfg::Align align) {
    const uint8_t len = strnlen_bounded(text, cfg::LCD_COLS);
    const uint8_t col = align_column(text, len, align);
    lcd_set_cursor(col, lcd.row);
    lcd_write(text);
}

// -----------------------------------------------------------------------------
// Demo Sequence (Instrumentation Screen)
// -----------------------------------------------------------------------------

static void show_instrumentation_screen(uint32_t now_ms) {
    // Ternary operator selects the header label based on time parity.
    const char* header = ((now_ms / 1000UL) % 2U == 0U)
        ? "VOLTAGE  mV"
        : "CURRENT  mA";

    lcd_clear();
    lcd_set_align(cfg::Align::Left);
    lcd_set_cursor(0U, 0U);
    lcd_write(header);

    // Comma operator sequences multiple framed writes on the same line.
    lcd_set_cursor(0U, 1U);
    lcd_write("CH1="),
    lcd_write_aligned("1234", cfg::Align::Right),
    lcd_write("  CH2="),
    lcd_write_aligned("5678", cfg::Align::Right);
}

} // namespace app

// -----------------------------------------------------------------------------
// Entry Points
// -----------------------------------------------------------------------------

void setup() {
    hal::i2c_init(100000UL);
    app::lcd_init();
    app::lcd_clear();
}

void loop() {
    const uint32_t now_ms = hal::uptime_ms();
    app::show_instrumentation_screen(now_ms);
}
