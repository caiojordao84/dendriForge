/**
 * @file cpp-023-uart-diag-console.cpp
 * @brief UART diagnostic console exercising C++17 lexical, escape, raw,
 *        concatenation, encoding, Unicode identifier, and terminator semantics (CPP-023).
 */

#include <stddef.h>
#include <stdint.h>

constexpr size_t operator"" _bytes(const char*, size_t n) {
    return n;
}

constexpr uint8_t PIN_STATUS_LED = 8U;
constexpr uint8_t PIN_ERR_LED = 9U;

constexpr size_t MAX_CMD_LEN = 32U;
constexpr uint16_t MAX_VOLTAGE_MV = 5000U;

// Unicode identifiers: both literal UTF-8 and universal-character-names (\u, \U).
// Note: tensão_mV is also referenced via its UCN spelling tens\u00E3o_mV below.
uint16_t tensão_mV = 3300U;
uint16_t c\u00F3digo_erro = 0U;
uint8_t padr\U000000E3o = 1U;
int16_t α_offset = 12;

constexpr char k_help_banner[] =
    "DIAG" " " "v1.0\r\n"
    "\tCMDS: HELP|INFO|RAW|UTF8|ESC|ENC|BIN|SET <mV>|CLR\r\n"
    R"(PATH=C:\diag\log "ok" '1')" "\r\n";

// Raw literals: 0-char delimiter, custom delimiter ("msg"), and max 16-char delimiter.
constexpr char k_raw_msg[] =
    R"(A\nB)" "|" R"msg(C\tD)msg" "|" R"DIAG_CONSOLE_016(E\"F)DIAG_CONSOLE_016" "\r\n";

// Encoding concatenation: u8 literal + narrow space + UCN degree + u8 raw Omega.
constexpr char k_utf8_msg[] =
    u8"caf\xC3\xA9" " " u8"25\u00B0C" " " u8R"lbl(10Ω)lbl" "\r\n";

// Character & string escapes: octal, alerts, backspace, form feed, vtab, tab, \?, \\, \", \', hex ESC.
constexpr char k_esc_msg[] = "\033[0m\a\b\f\v\t\?\\\"\'\x1B\r\n";

// Binary wire frame containing embedded NUL bytes and non-UTF-8 octets.
constexpr char k_wire_frame[] = "\xAA\x00\xFF\x80\x00\x55";
constexpr size_t k_wire_frame_len = "\xAA\x00\xFF\x80\x00\x55"_bytes;

// Distinct character and string encodings (ordinary, u8, UTF-16, UTF-32, wide, and raw forms).
constexpr char k_enc_u8 = u8'A';
constexpr char16_t k_enc_u16[] = u"\u00B0";
constexpr char32_t k_enc_u32[] = U"\U000003A9";
constexpr wchar_t k_enc_wide = L'Z';

constexpr char16_t k_u16_raw[] = uR"(°)";
constexpr char32_t k_u32_raw[] = UR"(Ω)";
constexpr wchar_t k_w_raw[] = LR"(Z)";

static_assert('\033' == '\x1B', "octal and hex ESC must match");
static_assert(u8'A' == 0x41, "u8 ASCII char mismatch");
static_assert(k_u16_raw[0] == u'\u00B0', "u16 raw degree mismatch");
static_assert(k_u32_raw[0] == U'\U000003A9', "u32 raw omega mismatch");
static_assert(k_w_raw[0] == L'Z', "wide raw Z mismatch");
static_assert(sizeof(k_wire_frame) - 1U == k_wire_frame_len && k_wire_frame_len == 6U,
              "embedded NUL wire frame length mismatch");
static_assert(sizeof(k_raw_msg) - 1U == 16U, "k_raw_msg exact byte count mismatch");
static_assert(sizeof(k_utf8_msg) - 1U == 18U, "k_utf8_msg exact byte count mismatch");
static_assert(sizeof(k_esc_msg) - 1U == 16U, "k_esc_msg exact byte count mismatch");

namespace hal {
void gpio_set_output(uint8_t pin);
void gpio_write(uint8_t pin, bool level);
void uart_init(uint32_t baud);
bool uart_read_byte(uint8_t& out);
void uart_write_byte(uint8_t byte);
} // namespace hal

namespace console_detail {

// Line continuation outside directive and string literal.
inline bool str_equals(const char* buf, size_t len, \
                       const char* lit) {
    size_t i = 0U;
    while (i < len && lit[i] != '\0') {
        if (buf[i] != lit[i]) {
            return false;
        }
        ++i;
    }
    return i == len && lit[i] == '\0';
}

inline bool starts_with(const char* buf, size_t len, const char* prefix, size_t prefix_len) {
    if (len < prefix_len) {
        return false;
    }
    for (size_t i = 0U; i < prefix_len; ++i) {
        if (buf[i] != prefix[i]) {
            return false;
        }
    }
    return true;
}

inline void write_bytes(const char* data, size_t len) {
    for (size_t i = 0U; i < len; ++i) {
        hal::uart_write_byte(static_cast<uint8_t>(data[i]));
    }
}

inline void write_cstr(const char* str) {
    for (size_t i = 0U; str[i] != '\0'; ++i) {
        hal::uart_write_byte(static_cast<uint8_t>(str[i]));
    }
}

inline void write_u32(uint32_t value) {
    char digits[10] = {};
    size_t count = 0U;
    do {
        digits[count++] = static_cast<char>('0' + (value % 10UL));
        value /= 10UL;
    } while (value > 0UL);
    while (count > 0U) {
        hal::uart_write_byte(static_cast<uint8_t>(digits[--count]));
    }
}

inline void write_i32(int32_t value) {
    if (value < 0) {
        hal::uart_write_byte(static_cast<uint8_t>('-'));
        write_u32(static_cast<uint32_t>(-static_cast<int64_t>(value)));
    } else {
        write_u32(static_cast<uint32_t>(value));
    }
}

inline void write_hex_fixed(uint32_t value, size_t nibbles) {
    static constexpr char HEX_DIGITS[] = "0123456789ABCDEF";
    for (size_t s = nibbles; s > 0U; --s) {
        const uint8_t nibble = static_cast<uint8_t>((value >> ((s - 1U) * 4U)) & 0x0FUL);
        hal::uart_write_byte(static_cast<uint8_t>(HEX_DIGITS[nibble]));
    }
}

inline bool parse_u16_decimal(const char* s, size_t len, uint16_t& out) {
    if (len == 0U || len > 5U) {
        return false;
    }
    uint32_t acc = 0UL;
    for (size_t i = 0U; i < len; ++i) {
        const char ch = s[i];
        if (ch < '0' || ch > '9') {
            return false;
        }
        acc = acc * 10UL + static_cast<uint32_t>(ch - '0');
        if (acc > 65535UL) {
            return false;
        }
    }
    out = static_cast<uint16_t>(acc);
    return true;
}

} // namespace console_detail

char g_rx_buf[MAX_CMD_LEN] = {};
size_t g_rx_len = 0U;
bool g_overflow = false;
bool g_prev_was_cr = false;

inline void update_error_led() {
    hal::gpio_write(PIN_ERR_LED, c\u00F3digo_erro != 0U);
}

inline void dispatch_line(const char* line, size_t len) {
    using namespace console_detail;

    if (len == 0U) {
        write_cstr("> ");
        return;
    }

    if (str_equals(line, len, "HELP")) {
        write_bytes(k_help_banner, sizeof(k_help_banner) - 1U);
    } else if (str_equals(line, len, "RAW")) {
        write_bytes(k_raw_msg, sizeof(k_raw_msg) - 1U);
    } else if (str_equals(line, len, "UTF8")) {
        write_bytes(k_utf8_msg, sizeof(k_utf8_msg) - 1U);
    } else if (str_equals(line, len, "ESC")) {
        write_bytes(k_esc_msg, sizeof(k_esc_msg) - 1U);
    } else if (str_equals(line, len, "ENC")) {
        write_cstr("ENC:");
        write_hex_fixed(static_cast<uint8_t>(k_enc_u8), 2U);
        hal::uart_write_byte(static_cast<uint8_t>(','));
        write_hex_fixed(static_cast<uint16_t>(k_enc_u16[0]), 4U);
        hal::uart_write_byte(static_cast<uint8_t>(','));
        write_hex_fixed(static_cast<uint32_t>(k_enc_u32[0]), 8U);
        hal::uart_write_byte(static_cast<uint8_t>(','));
        write_hex_fixed(static_cast<uint16_t>(k_enc_wide), 4U);
        write_cstr("\r\n");
    } else if (str_equals(line, len, "BIN")) {
        write_bytes(k_wire_frame, k_wire_frame_len);
    } else if (str_equals(line, len, "INFO")) {
        write_cstr("V=");
        write_u32(tensão_mV);
        write_cstr("mV ERR=");
        write_u32(c\u00F3digo_erro);
        write_cstr(" MODE=");
        write_u32(padr\U000000E3o);
        write_cstr(" OFF=");
        write_i32(\u03B1_offset);
        write_cstr("\r\n");
    } else if (starts_with(line, len, "SET ", 4U)) {
        uint16_t next_mv = 0U;
        if (parse_u16_decimal(line + 4U, len - 4U, next_mv) && next_mv <= MAX_VOLTAGE_MV) {
            tens\u00E3o_mV = next_mv;
            c\u00F3digo_erro = 0U;
            update_error_led();
            write_cstr("OK:V=");
            write_u32(tens\u00E3o_mV);
            write_cstr("mV\r\n");
        } else {
            c\u00F3digo_erro = 3U;
            update_error_led();
            write_cstr("ERR:ARG\r\n");
        }
    } else if (str_equals(line, len, "SET")) {
        c\u00F3digo_erro = 3U;
        update_error_led();
        write_cstr("ERR:ARG\r\n");
    } else if (str_equals(line, len, "CLR")) {
        c\u00F3digo_erro = 0U;
        update_error_led();
        write_cstr("OK:CLR\r\n");
    } else {
        c\u00F3digo_erro = 1U;
        update_error_led();
        write_cstr("ERR:UNKNOWN\r\n");
    }
}

inline void process_rx_byte(uint8_t byte) {
    if (byte == static_cast<uint8_t>('\n') && g_prev_was_cr) {
        g_prev_was_cr = false;
        return;
    }
    g_prev_was_cr = false;

    if (byte == static_cast<uint8_t>('\r') || byte == static_cast<uint8_t>('\n')) {
        g_prev_was_cr = (byte == static_cast<uint8_t>('\r'));
        if (g_overflow) {
            c\u00F3digo_erro = 2U;
            update_error_led();
            console_detail::write_cstr("ERR:OVERFLOW\r\n");
        } else {
            dispatch_line(g_rx_buf, g_rx_len);
        }
        g_rx_len = 0U;
        g_overflow = false;
        return;
    }

    if (byte == static_cast<uint8_t>('\b') || byte == 0x7FU) {
        if (!g_overflow && g_rx_len > 0U) {
            --g_rx_len;
        }
        return;
    }

    if (g_rx_len < MAX_CMD_LEN) {
        g_rx_buf[g_rx_len++] = static_cast<char>(byte);
    } else {
        g_overflow = true;
    }
}

inline void setup() {
    hal::gpio_set_output(PIN_STATUS_LED);
    hal::gpio_set_output(PIN_ERR_LED);
    hal::uart_init(9600UL);

    tensão_mV = 3300U;
    c\u00F3digo_erro = 0U;
    padr\U000000E3o = 1U;
    α_offset = 12;
    g_rx_len = 0U;
    g_overflow = false;
    g_prev_was_cr = false;

    hal::gpio_write(PIN_STATUS_LED, true);
    update_error_led();
}

inline void loop() {
    uint8_t byte = 0U;
    while (hal::uart_read_byte(byte)) {
        process_rx_byte(byte);
    }
}
