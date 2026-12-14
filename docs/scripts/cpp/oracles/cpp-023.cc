#include "../CPP-023/cpp-023-uart-diag-console.cpp"

#include <cassert>
#include <cstdint>
#include <cstring>
#include <vector>

namespace {

bool g_out_cfg[16] = {};
bool g_out_state[16] = {};
uint32_t g_baud = 0UL;
std::vector<uint8_t> g_rx_stream;
size_t g_rx_idx = 0U;
std::vector<uint8_t> g_tx_stream;

void reset_sim() {
    for (bool& c : g_out_cfg) c = false;
    for (bool& s : g_out_state) s = false;
    g_baud = 0UL;
    g_rx_stream.clear();
    g_rx_idx = 0U;
    g_tx_stream.clear();
    setup();
}

std::vector<uint8_t> transact_bytes(const void* data, size_t len) {
    g_tx_stream.clear();
    const uint8_t* bytes = static_cast<const uint8_t*>(data);
    g_rx_stream.assign(bytes, bytes + len);
    g_rx_idx = 0U;
    loop();
    return g_tx_stream;
}

std::vector<uint8_t> transact_str(const char* text) {
    return transact_bytes(text, std::strlen(text));
}

void assert_tx_equals(const std::vector<uint8_t>& actual, const void* expected, size_t len) {
    const uint8_t* exp_bytes = static_cast<const uint8_t*>(expected);
    assert(actual.size() == len);
    if (len > 0U) {
        assert(std::memcmp(actual.data(), exp_bytes, len) == 0);
    }
}

void assert_tx_str(const std::vector<uint8_t>& actual, const char* expected) {
    assert_tx_equals(actual, expected, std::strlen(expected));
}

} // namespace

namespace hal {

void gpio_set_output(uint8_t pin) {
    assert(pin < 16U);
    g_out_cfg[pin] = true;
}

void gpio_write(uint8_t pin, bool level) {
    assert(pin < 16U);
    assert(g_out_cfg[pin]);
    g_out_state[pin] = level;
}

void uart_init(uint32_t baud) {
    g_baud = baud;
}

bool uart_read_byte(uint8_t& out) {
    if (g_rx_idx < g_rx_stream.size()) {
        out = g_rx_stream[g_rx_idx++];
        return true;
    }
    return false;
}

void uart_write_byte(uint8_t byte) {
    g_tx_stream.push_back(byte);
}

} // namespace hal

int main() {
    reset_sim();
    assert(g_baud == 9600UL);
    assert(g_out_cfg[PIN_STATUS_LED] && g_out_state[PIN_STATUS_LED]);
    assert(g_out_cfg[PIN_ERR_LED] && !g_out_state[PIN_ERR_LED]);

    // 1. HELP banner (concatenation + tabs + raw literal).
    assert_tx_equals(transact_str("HELP\r\n"), k_help_banner, sizeof(k_help_banner) - 1U);

    // 2. RAW (0-char, "msg", and 16-char delimiters).
    {
        const uint8_t expected[] = {
            'A', '\\', 'n', 'B', '|',
            'C', '\\', 't', 'D', '|',
            'E', '\\', '"', 'F', '\r', '\n'
        };
        assert_tx_equals(transact_str("RAW\n"), expected, sizeof(expected));
    }

    // 3. UTF8 (u8 hex escape + UCN degree + u8 raw Omega).
    {
        const uint8_t expected[] = {
            'c', 'a', 'f', 0xC3U, 0xA9U, ' ',
            '2', '5', 0xC2U, 0xB0U, 'C', ' ',
            '1', '0', 0xCEU, 0xA9U, '\r', '\n'
        };
        assert_tx_equals(transact_str("UTF8\r"), expected, sizeof(expected));
    }

    // 4. ESC (octal ESC, simple escapes, hex ESC, line endings).
    {
        const uint8_t expected[] = {
            0x1BU, '[', '0', 'm',
            0x07U, 0x08U, 0x0CU, 0x0BU, 0x09U, '?', '\\', '"', '\'', 0x1BU,
            '\r', '\n'
        };
        assert_tx_equals(transact_str("ESC\r\n"), expected, sizeof(expected));
    }

    // 5. ENC (u8, u16, U32, L code units rendered deterministically).
    assert_tx_str(transact_str("ENC\n"), "ENC:41,00B0,000003A9,005A\r\n");

    // 6. BIN (wire payload with embedded NULs and non-UTF-8 bytes, distinct from C-strings).
    {
        const uint8_t expected_wire[] = {0xAAU, 0x00U, 0xFFU, 0x80U, 0x00U, 0x55U};
        assert_tx_equals(transact_str("BIN\r\n"), expected_wire, sizeof(expected_wire));
    }

    // 7. Unicode variables (tensão_mV / tens\u00E3o_mV, código_erro, padrão, α_offset) & SET.
    assert_tx_str(transact_str("INFO\n"), "V=3300mV ERR=0 MODE=1 OFF=12\r\n");
    assert_tx_str(transact_str("SET 4950\r\n"), "OK:V=4950mV\r\n");
    assert(tens\u00E3o_mV == 4950U && tensão_mV == 4950U);
    assert(!g_out_state[PIN_ERR_LED]);
    assert_tx_str(transact_str("INFO\r\n"), "V=4950mV ERR=0 MODE=1 OFF=12\r\n");

    // 8. Invalid SET variants must preserve tensão_mV and latch error code 3.
    for (const char* bad_set : {"SET\n", "SET \n", "SET 5001\r\n", "SET 12A\n"}) {
        assert_tx_str(transact_str(bad_set), "ERR:ARG\r\n");
        assert(c\u00F3digo_erro == 3U);
        assert(tensão_mV == 4950U);
        assert(g_out_state[PIN_ERR_LED]);
    }
    assert_tx_str(transact_str("CLR\r\n"), "OK:CLR\r\n");
    assert(c\u00F3digo_erro == 0U && !g_out_state[PIN_ERR_LED]);

    // 9. Backspace (\b) and DEL (0x7F) line editing.
    assert_tx_str(transact_str("INFF\bO\n"), "V=4950mV ERR=0 MODE=1 OFF=12\r\n");
    assert_tx_str(transact_str("CLX\x7fR\r\n"), "OK:CLR\r\n");

    // 10. Line terminators: single CRLF, double LF, double CR, split CRLF, and CR directly before next command.
    assert_tx_str(transact_str("\r\n"), "> ");
    assert_tx_str(transact_str("\n\n"), "> > ");
    assert_tx_str(transact_str("\r\r"), "> > ");
    assert_tx_str(transact_str("\n"), "");
    {
        const std::vector<uint8_t> combined = transact_str("RAW\rUTF8\n");
        std::vector<uint8_t> expected;
        expected.insert(expected.end(),
                        reinterpret_cast<const uint8_t*>(k_raw_msg),
                        reinterpret_cast<const uint8_t*>(k_raw_msg) + sizeof(k_raw_msg) - 1U);
        expected.insert(expected.end(),
                        reinterpret_cast<const uint8_t*>(k_utf8_msg),
                        reinterpret_cast<const uint8_t*>(k_utf8_msg) + sizeof(k_utf8_msg) - 1U);
        assert(combined == expected);
    }

    // 11. Unknown command and RX buffer overflow (>32 chars), followed by clean recovery.
    assert_tx_str(transact_str("NOPE\n"), "ERR:UNKNOWN\r\n");
    assert(c\u00F3digo_erro == 1U && g_out_state[PIN_ERR_LED]);

    assert_tx_str(transact_str("012345678901234567890123456789012\r\n"), "ERR:OVERFLOW\r\n");
    assert(c\u00F3digo_erro == 2U && g_out_state[PIN_ERR_LED]);

    assert_tx_str(transact_str("CLR\n"), "OK:CLR\r\n");
    assert(c\u00F3digo_erro == 0U && !g_out_state[PIN_ERR_LED]);

    return 0;
}
