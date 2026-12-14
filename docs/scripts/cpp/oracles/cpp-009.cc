#include "../CPP-009/cpp-009-lcd-i2c-instrumentation.cpp"

#include <cassert>
#include <cstring>
#include <vector>
#include <cstdint>

static uint32_t clock_ms = 0UL;
static std::vector<uint8_t> i2c_bytes;
static uint8_t last_addr = 0U;
static uint8_t last_rs   = 0U;

void hal::i2c_init(uint32_t clock_hz) {
    assert(clock_hz == 100000UL);
}
void hal::i2c_start(uint8_t address) {
    assert(address == cfg::I2C_ADDR_LCD);
    last_addr = address;
    i2c_bytes.clear();
}
void hal::i2c_write_byte(uint8_t byte) {
    i2c_bytes.push_back(byte);
}
bool hal::i2c_write_burst(const uint8_t* buf, uint8_t length) {
    for (uint8_t i = 0U; i < length; ++i) {
        i2c_bytes.push_back(buf[i]);
    }
    return true;
}
void hal::i2c_stop() {
    last_rs = app::lcd.last_rs;
}
uint32_t hal::uptime_ms() {
    return clock_ms;
}

int main() {
    // --- Setup: initializes LCD via I2C commands ---
    app::lcd_init();
    assert(app::lcd.backlight == cfg::BACKLIGHT_ON);
    assert(app::lcd.display_on == true);
    assert(app::lcd.col == 0U && app::lcd.row == 0U);

    // --- Clear writes CMD_CLEAR to command register ---
    app::lcd_clear();
    assert(app::lcd.col == 0U && app::lcd.row == 0U);
    for (uint8_t r = 0U; r < cfg::LCD_ROWS; ++r)
        for (uint8_t c = 0U; c < cfg::LCD_COLS; ++c)
            assert(app::lcd.line_buf[r][c] == ' ');

    // --- Alignment: Left / Center / Right ---
    app::lcd_set_align(cfg::Align::Left);
    assert(app::lcd.align == cfg::Align::Left);
    assert(app::align_column("abc", 3U, cfg::Align::Left) == 0U);
    assert(app::align_column("abc", 3U, cfg::Align::Center) ==
           (cfg::LCD_COLS - 3U) / 2U);
    assert(app::align_column("abc", 3U, cfg::Align::Right) ==
           cfg::LCD_COLS - 3U);

    // --- Fit text: truncation at column width ---
    char buf[cfg::LCD_COLS];
    uint8_t copied = app::fit_text(buf, "hello", cfg::LCD_COLS);
    assert(copied == 5U);
    assert(buf[0] == 'h' && buf[4] == 'o' && buf[5] == ' ');

    copied = app::fit_text(buf, "this is way too long for 16 columns",
                           cfg::LCD_COLS);
    assert(copied == cfg::LCD_COLS);
    assert(buf[15] == ' '); // truncation boundary

    // --- lcd_write at cursor position ---
    app::lcd_clear();
    app::lcd_set_cursor(0U, 0U);
    app::lcd_write("Hello");
    assert(app::lcd.line_buf[0][0] == 'H');
    assert(app::lcd.line_buf[0][4] == 'o');
    assert(app::lcd.line_buf[0][5] == ' ');
    assert(app::lcd.col == 5U && app::lcd.row == 0U);
    assert(last_rs == cfg::RS_DATA);
    assert(i2c_bytes.size() == 2U);
    assert(i2c_bytes[0] == (cfg::RS_DATA | cfg::BACKLIGHT_ON));
    assert(i2c_bytes[1] == static_cast<uint8_t>('o'));

    // --- lcd_write_aligned right ---
    app::lcd_clear();
    app::lcd_set_cursor(0U, 0U);
    app::lcd_write_aligned("Hi", cfg::Align::Right);
    assert(app::lcd.col == cfg::LCD_COLS); // advanced past last char
    assert(app::lcd.line_buf[0][cfg::LCD_COLS - 2] == 'H');
    assert(app::lcd.line_buf[0][cfg::LCD_COLS - 1] == 'i');

    // --- Comma operator: col advances, row wraps ---
    app::lcd_clear();
    app::lcd_set_cursor(15U, 0U);
    app::lcd_write("X"); // fills last col of row 0
    assert(app::lcd.col == cfg::LCD_COLS);
    assert(app::lcd.row == 1U); // wrapped to row 1

    // --- Demo screen runs without fault ---
    clock_ms = 0UL;
    app::show_instrumentation_screen(clock_ms);
    clock_ms = 1500UL;
    app::show_instrumentation_screen(clock_ms);

    return 0;
}
