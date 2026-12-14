#include "../CPP-008/cpp-008-spi-led-matrix-countdown.cpp"

#include <cassert>
#include <vector>

namespace {

struct Transfer {
    uint32_t elapsed_us;
    uint8_t select;
    uint8_t columns;
};

constexpr uint8_t FONT[10][8] = {
    {0x3c, 0x66, 0x6e, 0x76, 0x66, 0x66, 0x3c, 0x00},
    {0x18, 0x38, 0x18, 0x18, 0x18, 0x18, 0x7e, 0x00},
    {0x3c, 0x66, 0x06, 0x1c, 0x30, 0x60, 0x7e, 0x00},
    {0x3c, 0x66, 0x06, 0x1c, 0x06, 0x66, 0x3c, 0x00},
    {0x0c, 0x1c, 0x3c, 0x6c, 0x7e, 0x0c, 0x0c, 0x00},
    {0x7e, 0x60, 0x7c, 0x06, 0x06, 0x66, 0x3c, 0x00},
    {0x3c, 0x60, 0x7c, 0x66, 0x66, 0x66, 0x3c, 0x00},
    {0x7e, 0x06, 0x0c, 0x18, 0x30, 0x30, 0x30, 0x00},
    {0x3c, 0x66, 0x66, 0x3c, 0x66, 0x66, 0x3c, 0x00},
    {0x3c, 0x66, 0x66, 0x3e, 0x06, 0x0c, 0x38, 0x00},
};

std::vector<Transfer> transfers;
uint32_t clock_us;
uint32_t start_us;
bool select_high;
bool pin_ready;
bool bus_ready;
bool transaction;
bool sent;

void reset(uint32_t time) {
    transfers.clear();
    clock_us = start_us = time;
    select_high = pin_ready = bus_ready = transaction = sent = false;
    setup();
}

void tick(uint32_t elapsed_us) {
    clock_us = start_us + elapsed_us;
    loop();
}

void check_countdown(uint32_t start) {
    reset(start);
    assert(transfers.size() == 1 && transfers[0].select == 1 &&
           transfers[0].columns == FONT[9][0]);
    for (uint32_t t = 2000U; t <= 9'050'000U; t += 2000U) {
        tick(t - 1);
        assert(transfers.size() == t / 2000);
        tick(t);
        assert(transfers.size() == t / 2000 + 1);
    }

    uint8_t checksum = 0;
    for (std::size_t i = 0; i < transfers.size(); ++i) {
        const Transfer& packet = transfers[i];
        const std::size_t row = i % 8;
        const uint32_t seconds = transfers[i - row].elapsed_us / 1'000'000;
        const uint32_t digit = seconds < 9 ? 9 - seconds : 0;
        assert(packet.elapsed_us == i * 2000);
        assert(packet.select == (1U << row));
        assert(packet.columns == FONT[digit][row]);
        checksum ^= packet.select;
        checksum ^= packet.columns;
    }
    assert(app::g_mat.countdown_done && app::g_mat.current_digit == 0);
    assert(app::g_mat.spi_frames_sent == transfers.size());
    assert(app::g_mat.tx_xor_acc == checksum);
    assert(app::g_mat.row_scan_hz == 500 && app::g_mat.frame_refresh_millihz == 62500);
}

void check_delayed_scan() {
    reset(0);
    tick(3'500'000);
    assert(transfers.size() == 2 && transfers.back().columns == FONT[9][1]);
    tick(3'500'000);
    tick(3'501'999);
    assert(transfers.size() == 2);
    for (uint8_t row = 2; row < 8; ++row) {
        tick(3'500'000U + (row - 1) * 2000U);
        assert(transfers.back().columns == FONT[9][row]);
    }
    tick(3'514'000);
    assert(transfers.back().select == 1 && transfers.back().columns == FONT[6][0]);
    tick(3'516'000);
    assert(transfers.back().select == 2 && transfers.back().columns == FONT[6][1]);
}

} // namespace

void hal::gpio_set_output(uint8_t pin) {
    assert(pin == 10 && select_high);
    pin_ready = true;
}
void hal::gpio_write(uint8_t pin, bool level) {
    assert(pin == 10);
    if (!level) {
        assert(select_high && transaction && !sent);
    } else if (transaction) {
        assert(!select_high && sent);
    }
    select_high = level;
}
void hal::spi_init(uint32_t clock_hz) {
    assert(pin_ready && clock_hz == 1'000'000);
    bus_ready = true;
}
void hal::spi_begin_transaction() {
    assert(bus_ready && select_high && !transaction);
    transaction = true;
    sent = false;
}
void hal::spi_transfer(const uint8_t* tx_buf, uint8_t length) {
    assert(transaction && !select_high && !sent && length == 2);
    transfers.push_back({clock_us - start_us, tx_buf[0], tx_buf[1]});
    sent = true;
}
void hal::spi_end_transaction() {
    assert(transaction && select_high && sent);
    transaction = false;
}
uint32_t hal::uptime_us() {
    return clock_us;
}

int main() {
    const uint8_t left[8] = {1, 0, 0, 0, 0, 0, 0, 0};
    const uint8_t right[8] = {0, 0, 0, 0, 0, 0, 0, 1};
    assert(app::pack_row_bits(left) == 0x80 && app::pack_row_bits(right) == 0x01);
    check_countdown(0);
    check_countdown(UINT32_MAX - 1000U);
    check_delayed_scan();
}
