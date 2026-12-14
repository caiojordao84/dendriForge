#include "../CPP-018/core/modbus_tcp.cpp"
#include "../CPP-018/core/cell_controller.cpp"
#include "../CPP-018/cpp-018-modbus-tcp-cell.cpp"

#include <cassert>
#include <cstdint>
#include <cstring>
#include <deque>
#include <limits>
#include <vector>

namespace {

uint32_t g_clock_ms = 0UL;
bool g_connect_succeeds = true;
bool g_tcp_connected = false;
bool g_send_succeeds = true;
bool g_input_high[3] = {false, true, true}; // carrier=LOW(ready), run=HIGH(off), reset=HIGH(off)
bool g_pullup_cfg[3] = {};
bool g_output_cfg[4] = {};
bool g_output_high[4] = {};
std::vector<std::vector<uint8_t>> g_tx_frames;
std::deque<uint8_t> g_rx_stream;

std::vector<uint8_t> make_read_resp(uint16_t tx_id,
                                    uint8_t unit_id,
                                    const std::vector<uint16_t>& regs,
                                    uint16_t proto_id = 0x0000U) {
    const uint8_t byte_count = static_cast<uint8_t>(regs.size() * 2U);
    const uint16_t mbap_len = static_cast<uint16_t>(3U + byte_count);
    std::vector<uint8_t> frame = {
        static_cast<uint8_t>((tx_id >> 8U) & 0xFFU),
        static_cast<uint8_t>(tx_id & 0xFFU),
        static_cast<uint8_t>((proto_id >> 8U) & 0xFFU),
        static_cast<uint8_t>(proto_id & 0xFFU),
        static_cast<uint8_t>((mbap_len >> 8U) & 0xFFU),
        static_cast<uint8_t>(mbap_len & 0xFFU),
        unit_id,
        0x03U,
        byte_count
    };
    for (uint16_t reg : regs) {
        frame.push_back(static_cast<uint8_t>((reg >> 8U) & 0xFFU));
        frame.push_back(static_cast<uint8_t>(reg & 0xFFU));
    }
    return frame;
}

std::vector<uint8_t> make_write_ack(uint16_t tx_id,
                                    uint8_t unit_id,
                                    uint16_t start_addr,
                                    uint16_t qty) {
    return {
        static_cast<uint8_t>((tx_id >> 8U) & 0xFFU),
        static_cast<uint8_t>(tx_id & 0xFFU),
        0x00U, 0x00U,
        0x00U, 0x06U,
        unit_id,
        0x10U,
        static_cast<uint8_t>((start_addr >> 8U) & 0xFFU),
        static_cast<uint8_t>(start_addr & 0xFFU),
        static_cast<uint8_t>((qty >> 8U) & 0xFFU),
        static_cast<uint8_t>(qty & 0xFFU)
    };
}

std::vector<uint8_t> make_exception_resp(uint16_t tx_id,
                                         uint8_t unit_id,
                                         uint8_t func_code,
                                         uint8_t ex_code) {
    return {
        static_cast<uint8_t>((tx_id >> 8U) & 0xFFU),
        static_cast<uint8_t>(tx_id & 0xFFU),
        0x00U, 0x00U,
        0x00U, 0x03U,
        unit_id,
        static_cast<uint8_t>(func_code | 0x80U),
        ex_code
    };
}

void push_rx(const std::vector<uint8_t>& bytes) {
    for (uint8_t b : bytes) {
        g_rx_stream.push_back(b);
    }
}

uint16_t read_u16_be(const std::vector<uint8_t>& buf, size_t offset) {
    return static_cast<uint16_t>(
        (static_cast<uint16_t>(buf[offset]) << 8U) |
        static_cast<uint16_t>(buf[offset + 1U])
    );
}

} // namespace

bool hal::tcp_connect(const uint8_t ip[4], uint16_t port) {
    assert(ip[0] == 192U && ip[1] == 168U && ip[2] == 1U && ip[3] == 10U);
    assert(port == 502U);
    if (!g_connect_succeeds) {
        g_tcp_connected = false;
        return false;
    }
    g_tcp_connected = true;
    return true;
}

void hal::tcp_disconnect() {
    g_tcp_connected = false;
}

bool hal::tcp_is_connected() {
    return g_tcp_connected;
}

bool hal::tcp_send(const uint8_t* data, uint8_t len) {
    if (!g_tcp_connected || !g_send_succeeds) {
        return false;
    }
    g_tx_frames.emplace_back(data, data + len);
    return true;
}

uint8_t hal::tcp_recv(uint8_t* out_buf, uint8_t max_len) {
    uint8_t count = 0U;
    while (count < max_len && !g_rx_stream.empty()) {
        out_buf[count++] = g_rx_stream.front();
        g_rx_stream.pop_front();
    }
    return count;
}

bool hal::gpio_read(uint8_t pin) {
    assert(pin < 3U && g_pullup_cfg[pin]);
    return g_input_high[pin];
}

void hal::gpio_write(uint8_t pin, bool level) {
    assert(pin >= cell::app::PIN_CELL_RUN_LIGHT && pin <= cell::app::PIN_PLC_FAULT_LIGHT);
    const uint8_t idx = static_cast<uint8_t>(pin - cell::app::PIN_CELL_RUN_LIGHT);
    assert(g_output_cfg[idx] || !level);
    g_output_high[idx] = level;
}

void hal::gpio_set_input_pullup(uint8_t pin) {
    assert(pin < 3U);
    g_pullup_cfg[pin] = true;
}

void hal::gpio_set_output(uint8_t pin) {
    assert(pin >= cell::app::PIN_CELL_RUN_LIGHT && pin <= cell::app::PIN_PLC_FAULT_LIGHT);
    const uint8_t idx = static_cast<uint8_t>(pin - cell::app::PIN_CELL_RUN_LIGHT);
    assert(!g_output_high[idx]);
    g_output_cfg[idx] = true;
}

uint32_t hal::uptime_ms() {
    return g_clock_ms;
}

static void reset_sim(uint32_t now_ms = 1000UL, bool run_on = false) {
    g_clock_ms = now_ms;
    g_connect_succeeds = true;
    g_tcp_connected = false;
    g_send_succeeds = true;
    g_input_high[0] = false;    // carrier up
    g_input_high[1] = !run_on;  // run switch
    g_input_high[2] = true;     // reset not pressed
    for (bool& cfg_flag : g_pullup_cfg) cfg_flag = false;
    for (bool& cfg_flag : g_output_cfg) cfg_flag = false;
    for (bool& lvl : g_output_high) lvl = false;
    g_tx_frames.clear();
    g_rx_stream.clear();
}

static void check_mbap_and_tx_id() {
    using modbus::tcp::ParseStatus;
    using modbus::tcp::ResponseView;
    using modbus::tcp::build_read_holding_request;
    using modbus::tcp::build_write_multiple_request;
    using modbus::tcp::next_transaction_id;
    using modbus::tcp::parse_response;

    assert(next_transaction_id(0U) == 1U);
    assert(next_transaction_id(1U) == 2U);
    assert(next_transaction_id(65534U) == 65535U);
    assert(next_transaction_id(65535U) == 1U);

    uint8_t req[32] = {};
    const uint8_t read_len = build_read_holding_request(
        7U, cell::config::UNIT_ID, modbus::regs::REG_STATUS_WORD, modbus::regs::STATUS_REG_COUNT,
        req, sizeof(req)
    );
    assert(read_len == 12U);
    assert(req[0] == 0x00U && req[1] == 0x07U);
    assert(req[2] == 0x00U && req[3] == 0x00U);
    assert(req[4] == 0x00U && req[5] == 0x06U);
    assert(req[6] == 0x01U && req[7] == 0x03U);
    assert(req[8] == 0x00U && req[9] == 0x10U);
    assert(req[10] == 0x00U && req[11] == 0x04U);

    const uint16_t vals[3] = {0x0005U, 1250U, 200U};
    const uint8_t write_len = build_write_multiple_request(
        8U, cell::config::UNIT_ID, modbus::regs::REG_CMD_WORD, vals, 3U, req, sizeof(req)
    );
    assert(write_len == 19U);
    assert(req[5] == 13U && req[7] == 0x10U && req[12] == 6U);

    const std::vector<uint8_t> good_read = make_read_resp(7U, 1U, {0x0001U, 1250U, 42U, 99U});
    const ResponseView ok = parse_response(good_read.data(), static_cast<uint8_t>(good_read.size()), 7U, 1U, 0x03U);
    assert(ok.status == ParseStatus::Ok && ok.quantity == 4U && ok.registers[2] == 42U);

    const ResponseView inc = parse_response(good_read.data(), 5U, 7U, 1U, 0x03U);
    assert(inc.status == ParseStatus::Incomplete);

    const std::vector<uint8_t> bad_proto = make_read_resp(7U, 1U, {1U}, 0x0001U);
    assert(parse_response(bad_proto.data(), static_cast<uint8_t>(bad_proto.size()), 7U, 1U, 0x03U).status ==
           ParseStatus::InvalidProtocol);

    const std::vector<uint8_t> bad_unit = make_read_resp(7U, 2U, {1U});
    assert(parse_response(bad_unit.data(), static_cast<uint8_t>(bad_unit.size()), 7U, 1U, 0x03U).status ==
           ParseStatus::WrongUnitId);

    const std::vector<uint8_t> stale = make_read_resp(6U, 1U, {1U});
    assert(parse_response(stale.data(), static_cast<uint8_t>(stale.size()), 7U, 1U, 0x03U).status ==
           ParseStatus::StaleTransaction);

    const std::vector<uint8_t> ex = make_exception_resp(7U, 1U, 0x03U, 0x02U);
    const ResponseView ex_view = parse_response(ex.data(), static_cast<uint8_t>(ex.size()), 7U, 1U, 0x03U);
    assert(ex_view.status == ParseStatus::Exception && ex_view.exception_code == 0x02U);
}

static void check_sync_stale_and_timeout_recovery() {
    using cell::ctrl::LinkState;

    reset_sim(5000UL, true);
    setup();
    loop();

    // First step must connect, enter Syncing, and send 0x03 sync read (TxID=1), NOT 0x10 write.
    assert(cell::app::g_cell.link_state() == LinkState::Syncing);
    assert(cell::app::g_cell.link_loss_alarm() == true);
    assert(g_tx_frames.size() == 1U);
    assert(read_u16_be(g_tx_frames[0], 0U) == 1U);
    assert(g_tx_frames[0][7] == modbus::tcp::FUNC_READ_HOLDING);
    assert(read_u16_be(g_tx_frames[0], 8U) == modbus::regs::REG_STATUS_WORD);

    // Late/stale response (TxID=99) must be discarded without promoting to Online.
    push_rx(make_read_resp(99U, 1U, {0x0001U, 500U, 10U, 1U}));
    g_clock_ms += 50UL;
    loop();
    assert(cell::app::g_cell.link_state() == LinkState::Syncing);
    assert(cell::app::g_cell.diagnostics().stale_frames == 1U);
    assert(g_output_high[2] == false); // SYNC_OK still false
    assert(g_output_high[1] == true);  // LINK_LOSS_ALARM still true

    // Matching sync response (TxID=1) promotes Syncing -> Online and clears Link_Loss_Alarm.
    push_rx(make_read_resp(1U, 1U, {0x0000U, 0U, 0U, 5U}));
    g_clock_ms += 10UL;
    loop();
    assert(cell::app::g_cell.link_state() == LinkState::Online);
    assert(cell::app::g_cell.link_loss_alarm() == false);
    assert(cell::app::g_cell.diagnostics().sync_reads_completed == 1U);
    assert(g_output_high[2] == true);  // SYNC_OK
    assert(g_output_high[1] == false); // LINK_LOSS_ALARM

    // Now Online can send the queued 0x10 write (TxID=2).
    assert(g_tx_frames.size() == 2U);
    assert(read_u16_be(g_tx_frames[1], 0U) == 2U);
    assert(g_tx_frames[1][7] == modbus::tcp::FUNC_WRITE_MULTI);
    assert(read_u16_be(g_tx_frames[1], 8U) == modbus::regs::REG_CMD_WORD);
    assert((read_u16_be(g_tx_frames[1], 13U) & modbus::regs::CMD_BIT_RUN) != 0U);
    assert(read_u16_be(g_tx_frames[1], 15U) == cell::config::DEFAULT_DOSE_MG);
    assert(read_u16_be(g_tx_frames[1], 17U) == cell::config::DEFAULT_BATCH_TARGET);

    push_rx(make_write_ack(2U, 1U, modbus::regs::REG_CMD_WORD, 3U));
    g_clock_ms += 20UL;
    loop();
    assert(cell::app::g_cell.diagnostics().write_acks == 1U);

    // Wait POLL_PERIOD_MS (200 ms) -> sends poll 0x03 (TxID=3), PLC reports running=1.
    g_clock_ms += cell::config::POLL_PERIOD_MS;
    loop();
    assert(g_tx_frames.size() == 3U);
    assert(read_u16_be(g_tx_frames[2], 0U) == 3U);
    assert(g_tx_frames[2][7] == modbus::tcp::FUNC_READ_HOLDING);

    push_rx(make_read_resp(3U, 1U, {modbus::regs::STATUS_BIT_RUNNING, 500U, 12U, 6U}));
    g_clock_ms += 10UL;
    loop();
    assert(g_output_high[0] == true); // CELL_RUN_LIGHT

    // Next poll (TxID=4) receives no answer -> timeout at 1000 ms (across uint32_t rollover).
    g_clock_ms = std::numeric_limits<uint32_t>::max() - 500UL;
    loop();
    assert(g_tx_frames.size() == 4U);
    const uint32_t req4_sent = g_clock_ms;

    g_clock_ms = req4_sent + (cell::config::RESPONSE_TIMEOUT_MS - 1UL);
    loop();
    assert(cell::app::g_cell.link_state() == LinkState::Online);

    g_clock_ms = req4_sent + cell::config::RESPONSE_TIMEOUT_MS;
    loop();
    assert(cell::app::g_cell.link_state() == LinkState::Disconnected);
    assert(cell::app::g_cell.link_loss_alarm() == true);
    assert(cell::app::g_cell.telemetry().valid == false);
    assert(cell::app::g_cell.diagnostics().timeouts == 1U);
    assert(g_output_high[0] == false);
    assert(g_output_high[1] == true);
    assert(g_output_high[2] == false);

    // Recipe change while Disconnected must NOT transmit before reconnect + sync.
    g_input_high[1] = true; // turn off run switch
    g_clock_ms += 1999UL;
    loop();
    assert(cell::app::g_cell.link_state() == LinkState::Disconnected);
    assert(g_tx_frames.size() == 4U);

    // Failed reconnect attempt at +2000 ms schedules another 2000 ms wait.
    g_connect_succeeds = false;
    g_clock_ms += 1UL;
    loop();
    assert(cell::app::g_cell.link_state() == LinkState::Disconnected);
    assert(cell::app::g_cell.diagnostics().reconnect_attempts == 2U);

    g_connect_succeeds = true;
    g_clock_ms += 1999UL;
    loop();
    assert(cell::app::g_cell.link_state() == LinkState::Disconnected);

    // Successful reconnect at +2000 ms enters Syncing and sends 0x03 (TxID=5) first.
    g_clock_ms += 1UL;
    loop();
    assert(cell::app::g_cell.link_state() == LinkState::Syncing);
    assert(g_tx_frames.size() == 5U);
    assert(read_u16_be(g_tx_frames[4], 0U) == 5U);
    assert(g_tx_frames[4][7] == modbus::tcp::FUNC_READ_HOLDING);

    // PLC reports Emergency_Active + PLC_Fault -> Sync completes and inhibits Run_Cmd.
    push_rx(make_read_resp(
        5U, 1U,
        {modbus::regs::STATUS_BIT_EMERGENCY | modbus::regs::STATUS_BIT_FAULT, 0U, 12U, 7U}
    ));
    g_clock_ms += 10UL;
    loop();
    assert(cell::app::g_cell.link_state() == LinkState::Online);
    assert(cell::app::g_cell.link_loss_alarm() == false);
    assert(g_output_high[3] == true);  // PLC_FAULT_LIGHT
    assert(g_tx_frames.size() == 6U);
    assert(g_tx_frames[5][7] == modbus::tcp::FUNC_WRITE_MULTI);
    assert((read_u16_be(g_tx_frames[5], 13U) & modbus::regs::CMD_BIT_RUN) == 0U);
}

static void check_three_failures_exact() {
    using cell::ctrl::LinkState;
    using cell::ctrl::TransportOps;

    static const TransportOps k_ops = {
        hal::tcp_connect,
        hal::tcp_disconnect,
        hal::tcp_is_connected,
        hal::tcp_send,
        hal::tcp_recv
    };

    reset_sim(100UL, false);
    cell::ctrl::CellController ctrl;
    ctrl.init(100UL);
    ctrl.step(100UL, k_ops);
    assert(ctrl.link_state() == LinkState::Syncing);
    assert(g_tx_frames.size() == 1U);

    // Complete initial sync.
    push_rx(make_read_resp(1U, 1U, {0U, 500U, 1U, 1U}));
    ctrl.step(120UL, k_ops);
    assert(ctrl.link_state() == LinkState::Online);

    // 3 consecutive malformed/exception failures -> Disconnected on the 3rd.
    for (uint8_t fail = 1U; fail <= 3U; ++fail) {
        const uint32_t t = 120UL + (static_cast<uint32_t>(fail) * cell::config::POLL_PERIOD_MS);
        ctrl.step(t, k_ops);
        assert(ctrl.link_state() == LinkState::Online);
        const uint16_t tx = ctrl.last_tx_id();
        push_rx(make_exception_resp(tx, 1U, 0x03U, 0x04U));
        ctrl.step(t + 10UL, k_ops);
        if (fail < 3U) {
            assert(ctrl.link_state() == LinkState::Online);
            assert(ctrl.diagnostics().consecutive_failures == fail);
        } else {
            assert(ctrl.link_state() == LinkState::Disconnected);
            assert(ctrl.link_loss_alarm() == true);
            assert(ctrl.diagnostics().exceptions == 3U);
        }
    }

    // Reconnect after 2000 ms, then fail send_bytes 3 times in Syncing -> Disconnected.
    g_send_succeeds = false;
    uint32_t t = 120UL + (3U * cell::config::POLL_PERIOD_MS) + 10UL + cell::config::RECONNECT_INTERVAL_MS;
    ctrl.step(t, k_ops);
    assert(ctrl.link_state() == LinkState::Syncing);
    assert(ctrl.diagnostics().consecutive_failures == 1U);
    ctrl.step(t + 10UL, k_ops);
    assert(ctrl.link_state() == LinkState::Syncing);
    assert(ctrl.diagnostics().consecutive_failures == 2U);
    ctrl.step(t + 20UL, k_ops);
    assert(ctrl.link_state() == LinkState::Disconnected);
    assert(ctrl.link_loss_alarm() == true);
}

int main() {
    check_mbap_and_tx_id();
    check_sync_stale_and_timeout_recovery();
    check_three_failures_exact();
    return 0;
}
