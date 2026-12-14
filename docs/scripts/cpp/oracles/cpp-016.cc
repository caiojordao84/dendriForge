#include "../CPP-016/cpp-016-modbus-rtu-vfd.cpp"

#include <cassert>
#include <cstdint>
#include <deque>
#include <limits>
#include <vector>

static uint32_t clock_ms = 0UL;
static uint32_t uart_baud = 0UL;
static std::deque<uint8_t> rx_queue;
static std::vector<uint8_t> tx_bytes;

static bool emergency_pin_high = false; // NF with pull-up: LOW = OK
static bool pullup_configured = false;
static bool outputs_configured[5] = {};
static bool output_high[5] = {};

void hal::uart_init(uint32_t baud) {
    uart_baud = baud;
}

bool hal::uart_read_byte(uint8_t& out_byte) {
    if (rx_queue.empty()) {
        return false;
    }
    out_byte = rx_queue.front();
    rx_queue.pop_front();
    return true;
}

void hal::uart_write_bytes(const uint8_t* data, uint8_t length) {
    for (uint8_t i = 0U; i < length; ++i) {
        tx_bytes.push_back(data[i]);
    }
}

bool hal::gpio_read(uint8_t pin) {
    assert(pin == cfg::PIN_EMERGENCY && pullup_configured);
    return emergency_pin_high;
}

void hal::gpio_write(uint8_t pin, bool level) {
    assert(pin >= cfg::PIN_MOTOR_RUN_LIGHT && pin <= cfg::PIN_TIMEOUT_LIGHT);
    assert(outputs_configured[pin] || !level);
    output_high[pin] = level;
}

void hal::gpio_set_input_pullup(uint8_t pin) {
    assert(pin == cfg::PIN_EMERGENCY);
    pullup_configured = true;
}

void hal::gpio_set_output(uint8_t pin) {
    assert(pin >= cfg::PIN_MOTOR_RUN_LIGHT && pin <= cfg::PIN_TIMEOUT_LIGHT);
    assert(!output_high[pin]);
    outputs_configured[pin] = true;
}

uint32_t hal::uptime_ms() {
    return clock_ms;
}

static uint16_t crc16_ref(const std::vector<uint8_t>& data) {
    uint16_t crc = 0xFFFFU;
    for (uint8_t byte : data) {
        crc = static_cast<uint16_t>(crc ^ byte);
        for (int bit = 0; bit < 8; ++bit) {
            if ((crc & 1U) != 0U) {
                crc = static_cast<uint16_t>((crc >> 1U) ^ 0xA001U);
            } else {
                crc = static_cast<uint16_t>(crc >> 1U);
            }
        }
    }
    return crc;
}

static std::vector<uint8_t> with_crc(std::vector<uint8_t> payload) {
    const uint16_t crc = crc16_ref(payload);
    payload.push_back(static_cast<uint8_t>(crc & 0xFFU));
    payload.push_back(static_cast<uint8_t>((crc >> 8U) & 0xFFU));
    return payload;
}

static void prepare(uint32_t now_ms = 0UL, bool emerg_ok = true) {
    rx_queue.clear();
    tx_bytes.clear();
    clock_ms = now_ms;
    uart_baud = 0UL;
    emergency_pin_high = !emerg_ok;
    pullup_configured = false;
    for (bool& cfg_flag : outputs_configured) cfg_flag = false;
    for (bool& lvl : output_high) lvl = false;
    setup();
    loop();
}

static void step_after(uint32_t delta_ms) {
    clock_ms += delta_ms;
    loop();
}

static void push_frame_bytes(const std::vector<uint8_t>& frame, uint32_t byte_gap_ms = 1UL) {
    for (size_t i = 0; i < frame.size(); ++i) {
        rx_queue.push_back(frame[i]);
        step_after(i == 0 ? 0UL : byte_gap_ms);
    }
}

static std::vector<uint8_t> transact(const std::vector<uint8_t>& frame) {
    tx_bytes.clear();
    push_frame_bytes(frame);
    assert(tx_bytes.empty());
    step_after(9UL);
    assert(tx_bytes.empty()); // T3.5 (10 ms) has not elapsed yet
    step_after(1UL);
    return tx_bytes;
}

static void expect_lights(bool motor_run, bool comm_ok, bool crc_err, bool timeout) {
    assert(output_high[cfg::PIN_MOTOR_RUN_LIGHT] == motor_run);
    assert(output_high[cfg::PIN_COMM_OK_LIGHT] == comm_ok);
    assert(output_high[cfg::PIN_CRC_ERR_LIGHT] == crc_err);
    assert(output_high[cfg::PIN_TIMEOUT_LIGHT] == timeout);
}

static void check_initial_state() {
    prepare();
    assert(uart_baud == 9600UL);
    assert(app::g_vfd.control_word == 0U);
    assert(app::g_vfd.freq_setpoint == 0U);
    assert(app::g_vfd.fault_status == cfg::FAULT_OK);
    expect_lights(false, false, false, false);
}

static void check_tagged_union() {
    const std::vector<uint8_t> read_raw = with_crc({0x01U, 0x03U, 0x00U, 0x00U, 0x00U, 0x05U});
    const app::ModbusFrame read_req = app::parse_request(read_raw.data(), static_cast<uint8_t>(read_raw.size()));
    assert(read_req.slave_id == 0x01U);
    assert(read_req.kind == app::FrameKind::ReadReq);
    assert(read_req.data.read_req.start_addr == 0x0000U);
    assert(read_req.data.read_req.quantity == 0x0005U);

    const std::vector<uint8_t> write_raw = with_crc({0x01U, 0x06U, 0x00U, 0x01U, 0x01U, 0x5EU});
    const app::ModbusFrame write_req = app::parse_request(write_raw.data(), static_cast<uint8_t>(write_raw.size()));
    assert(write_req.kind == app::FrameKind::WriteReq);
    assert(write_req.data.write_req.addr == 0x0001U);
    assert(write_req.data.write_req.value == 350U);

    app::VfdState st = {};
    const app::ModbusFrame write_resp = app::handle_request(write_req, st, true);
    assert(write_resp.kind == app::FrameKind::WriteResp);
    assert(write_resp.data.write_resp.addr == 0x0001U);
    assert(write_resp.data.write_resp.value == 350U);

    const app::ModbusFrame read_resp = app::handle_request(read_req, st, true);
    assert(read_resp.kind == app::FrameKind::ReadResp);
    assert(read_resp.data.read_resp.byte_count == 10U);
    assert(read_resp.data.read_resp.values[1] == 350U);

    const std::vector<uint8_t> bad_func = with_crc({0x01U, 0x04U, 0x00U, 0x00U, 0x00U, 0x01U});
    const app::ModbusFrame ex_req = app::parse_request(bad_func.data(), static_cast<uint8_t>(bad_func.size()));
    assert(ex_req.kind == app::FrameKind::Exception);
    assert(ex_req.data.exception.func_code == 0x04U);
    assert(ex_req.data.exception.exception_code == cfg::EX_ILLEGAL_FUNCTION);
}

static void check_read_write_and_comm_light() {
    prepare(1000UL);

    // Read all 5 holding registers at startup.
    std::vector<uint8_t> resp = transact(with_crc({0x01U, 0x03U, 0x00U, 0x00U, 0x00U, 0x05U}));
    assert(resp == with_crc({
        0x01U, 0x03U, 0x0AU,
        0x00U, 0x00U, // Control_Word = 0
        0x00U, 0x00U, // Freq_Setpoint = 0
        0x00U, 0x00U, // Actual_Freq = 0
        0x01U, 0x63U, // Motor_Temp = 355 (35.5 C)
        0x00U, 0x00U  // Fault_Status = 0
    }));
    expect_lights(false, true, false, false);
    step_after(99UL);
    expect_lights(false, true, false, false);
    step_after(1UL);
    expect_lights(false, false, false, false);

    // Write Freq_Setpoint = 350 (35.0 Hz -> 0x015E).
    resp = transact(with_crc({0x01U, 0x06U, 0x00U, 0x01U, 0x01U, 0x5EU}));
    assert(resp == with_crc({0x01U, 0x06U, 0x00U, 0x01U, 0x01U, 0x5EU}));
    expect_lights(false, true, false, false);

    // While stopped, Actual_Freq stays 0 and Motor_Temp stays 355.
    resp = transact(with_crc({0x01U, 0x03U, 0x00U, 0x01U, 0x00U, 0x03U}));
    assert(resp == with_crc({
        0x01U, 0x03U, 0x06U,
        0x01U, 0x5EU, // Freq_Setpoint = 350
        0x00U, 0x00U, // Actual_Freq = 0
        0x01U, 0x63U  // Motor_Temp = 355
    }));

    // Write Control_Word = 1 -> motor runs at 35.0 Hz, temp 39.0 C (390 = 0x0186).
    resp = transact(with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U, 0x01U}));
    assert(resp == with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U, 0x01U}));
    expect_lights(true, true, false, false);

    resp = transact(with_crc({0x01U, 0x03U, 0x00U, 0x00U, 0x00U, 0x05U}));
    assert(resp == with_crc({
        0x01U, 0x03U, 0x0AU,
        0x00U, 0x01U, // Control_Word = 1
        0x01U, 0x5EU, // Freq_Setpoint = 350
        0x01U, 0x5EU, // Actual_Freq = 350
        0x01U, 0x86U, // Motor_Temp = 390
        0x00U, 0x00U  // Fault_Status = 0
    }));

    // Update Freq_Setpoint to boundary 500 (0x01F4 -> temp 405 = 0x0195), then stop.
    resp = transact(with_crc({0x01U, 0x06U, 0x00U, 0x01U, 0x01U, 0xF4U}));
    assert(resp == with_crc({0x01U, 0x06U, 0x00U, 0x01U, 0x01U, 0xF4U}));
    resp = transact(with_crc({0x01U, 0x03U, 0x00U, 0x02U, 0x00U, 0x02U}));
    assert(resp == with_crc({0x01U, 0x03U, 0x04U, 0x01U, 0xF4U, 0x01U, 0x95U}));

    resp = transact(with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U, 0x00U}));
    assert(resp == with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U, 0x00U}));
    expect_lights(false, true, false, false);
}

static void check_discards_and_crc_errors() {
    prepare(100UL);

    // Other slave ID: discarded silently, no response, CRC_Err_Light stays off.
    std::vector<uint8_t> resp = transact(with_crc({0x02U, 0x03U, 0x00U, 0x00U, 0x00U, 0x01U}));
    assert(resp.empty());
    expect_lights(false, false, false, false);

    // Short frame (< 4 bytes) after T3.5: discarded silently.
    resp = transact({0x01U, 0x03U, 0x00U});
    assert(resp.empty());
    expect_lights(false, false, false, false);

    // RX buffer overflow (> 32 bytes): discarded silently.
    std::vector<uint8_t> oversized(33U, 0x01U);
    resp = transact(oversized);
    assert(resp.empty());
    expect_lights(false, false, false, false);

    // Corrupted CRC for slave 0x01: no response, CRC_Err_Light turns on.
    std::vector<uint8_t> bad_crc = with_crc({0x01U, 0x03U, 0x00U, 0x00U, 0x00U, 0x01U});
    bad_crc.back() ^= 0x01U;
    resp = transact(bad_crc);
    assert(resp.empty());
    expect_lights(false, false, true, false);

    // Next valid frame clears CRC_Err_Light and responds normally.
    resp = transact(with_crc({0x01U, 0x03U, 0x00U, 0x00U, 0x00U, 0x01U}));
    assert(resp == with_crc({0x01U, 0x03U, 0x02U, 0x00U, 0x00U}));
    expect_lights(false, true, false, false);

    // Inter-byte gap of 9 ms keeps frame open across 32-bit clock rollover.
    prepare(std::numeric_limits<uint32_t>::max() - 5UL);
    const std::vector<uint8_t> rollover_req = with_crc({0x01U, 0x06U, 0x00U, 0x01U, 0x00U, 0x64U});
    tx_bytes.clear();
    push_frame_bytes(rollover_req, 9UL);
    assert(tx_bytes.empty());
    step_after(9UL);
    assert(tx_bytes.empty());
    step_after(1UL);
    assert(tx_bytes == rollover_req);
}

static void check_exceptions() {
    prepare(200UL);

    // 0x01 Illegal Function
    assert(transact(with_crc({0x01U, 0x04U, 0x00U, 0x00U, 0x00U, 0x01U})) ==
           with_crc({0x01U, 0x84U, 0x01U}));
    assert(transact(with_crc({0x01U, 0x10U, 0x00U, 0x00U, 0x00U, 0x01U, 0x02U, 0x00U, 0x00U})) ==
           with_crc({0x01U, 0x90U, 0x01U}));

    // 0x02 Illegal Data Address (reads out of bounds, including uint16_t overflow)
    assert(transact(with_crc({0x01U, 0x03U, 0x00U, 0x05U, 0x00U, 0x01U})) ==
           with_crc({0x01U, 0x83U, 0x02U}));
    assert(transact(with_crc({0x01U, 0x03U, 0x00U, 0x03U, 0x00U, 0x03U})) ==
           with_crc({0x01U, 0x83U, 0x02U}));
    assert(transact(with_crc({0x01U, 0x03U, 0xFFU, 0xFFU, 0x00U, 0x02U})) ==
           with_crc({0x01U, 0x83U, 0x02U}));

    // 0x02 Illegal Data Address (writes to read-only or unknown registers)
    assert(transact(with_crc({0x01U, 0x06U, 0x00U, 0x02U, 0x00U, 0x00U})) ==
           with_crc({0x01U, 0x86U, 0x02U}));
    assert(transact(with_crc({0x01U, 0x06U, 0x00U, 0x03U, 0x00U, 0x00U})) ==
           with_crc({0x01U, 0x86U, 0x02U}));
    assert(transact(with_crc({0x01U, 0x06U, 0x00U, 0x04U, 0x00U, 0x00U})) ==
           with_crc({0x01U, 0x86U, 0x02U}));
    assert(transact(with_crc({0x01U, 0x06U, 0x00U, 0x05U, 0x00U, 0x00U})) ==
           with_crc({0x01U, 0x86U, 0x02U}));

    // 0x03 Illegal Data Value
    assert(transact(with_crc({0x01U, 0x06U, 0x00U, 0x01U, 0x01U, 0xF5U})) == // 501 > 500
           with_crc({0x01U, 0x86U, 0x03U}));
    assert(transact(with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U, 0x02U})) == // Control_Word = 2
           with_crc({0x01U, 0x86U, 0x03U}));
    assert(transact(with_crc({0x01U, 0x03U, 0x00U, 0x00U, 0x00U, 0x00U})) == // qty = 0
           with_crc({0x01U, 0x83U, 0x03U}));
    assert(transact(with_crc({0x01U, 0x03U, 0x00U, 0x00U, 0x00U})) ==        // wrong length (7)
           with_crc({0x01U, 0x83U, 0x03U}));
    assert(transact(with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U})) ==        // wrong length (7)
           with_crc({0x01U, 0x86U, 0x03U}));
}

static void check_emergency_stop() {
    prepare(0UL);

    // Set frequency and start motor.
    assert(transact(with_crc({0x01U, 0x06U, 0x00U, 0x01U, 0x01U, 0x2CU})) ==
           with_crc({0x01U, 0x06U, 0x00U, 0x01U, 0x01U, 0x2CU}));
    assert(transact(with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U, 0x01U})) ==
           with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U, 0x01U}));
    expect_lights(true, true, false, false);

    // Open NC emergency contact (pin reads HIGH).
    emergency_pin_high = true;
    step_after(1UL);
    expect_lights(false, true, false, false);
    assert(app::g_vfd.control_word == 0U);
    assert(app::g_vfd.fault_status == cfg::FAULT_EMERGENCY);

    // Writing Control_Word = 1 while emergency is open must be ignored.
    assert(transact(with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U, 0x01U})) ==
           with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U, 0x01U}));
    expect_lights(false, true, false, false);
    assert(app::g_vfd.control_word == 0U);
    assert(app::g_vfd.fault_status == cfg::FAULT_EMERGENCY);

    // Read confirms Actual_Freq = 0 and Fault_Status = 1.
    assert(transact(with_crc({0x01U, 0x03U, 0x00U, 0x00U, 0x00U, 0x05U})) ==
           with_crc({
               0x01U, 0x03U, 0x0AU,
               0x00U, 0x00U,
               0x01U, 0x2CU,
               0x00U, 0x00U,
               0x01U, 0x63U,
               0x00U, 0x01U
           }));

    // Close NC emergency contact: fault clears, motor stays stopped until new command.
    emergency_pin_high = false;
    step_after(100UL);
    expect_lights(false, false, false, false);
    assert(app::g_vfd.fault_status == cfg::FAULT_OK);
    assert(app::g_vfd.control_word == 0U);

    assert(transact(with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U, 0x01U})) ==
           with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U, 0x01U}));
    expect_lights(true, true, false, false);
}

static void check_master_watchdog() {
    prepare(1000UL);

    // Idle motor must not trigger master timeout even after > 5000 ms.
    step_after(10000UL);
    assert(app::g_vfd.fault_status == cfg::FAULT_OK);
    expect_lights(false, false, false, false);

    // Start motor at t = 11000.
    transact(with_crc({0x01U, 0x06U, 0x00U, 0x01U, 0x00U, 0xFAU})); // 25.0 Hz
    transact(with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U, 0x01U}));
    const uint32_t start_comm = app::g_vfd.last_valid_comm_ms;

    // Complete a valid read at exactly +4999 ms from last valid comm (8 bytes * 1 ms gaps = 7 ms, + 10 ms T3.5 = 17 ms).
    clock_ms = start_comm + 4982UL;
    loop();
    expect_lights(true, false, false, false);

    // Valid read renews the 5000 ms watchdog at +4999 ms.
    assert(transact(with_crc({0x01U, 0x03U, 0x00U, 0x00U, 0x00U, 0x01U})) ==
           with_crc({0x01U, 0x03U, 0x02U, 0x00U, 0x01U}));
    const uint32_t renewed_comm = app::g_vfd.last_valid_comm_ms;
    assert(renewed_comm == start_comm + 4999UL);

    // Bad CRC frame at +4000 ms must NOT renew watchdog.
    clock_ms = renewed_comm + 3990UL;
    loop();
    std::vector<uint8_t> bad_crc = with_crc({0x01U, 0x03U, 0x00U, 0x00U, 0x00U, 0x01U});
    bad_crc.back() ^= 0xFFU;
    assert(transact(bad_crc).empty());
    expect_lights(true, false, true, false);
    assert(app::g_vfd.last_valid_comm_ms == renewed_comm);

    // At exactly +4999 ms from renewed_comm still running; at +5000 ms trips timeout.
    clock_ms = renewed_comm + 4999UL;
    loop();
    expect_lights(true, false, true, false);

    clock_ms = renewed_comm + 5000UL;
    loop();
    assert(app::g_vfd.control_word == 0U);
    assert(app::g_vfd.fault_status == cfg::FAULT_TIMEOUT);
    expect_lights(false, false, true, true);

    // Reading Fault_Status via 0x03 clears CRC_Err_Light (valid frame) but keeps Fault_Status = 2 and Timeout_Light.
    assert(transact(with_crc({0x01U, 0x03U, 0x00U, 0x04U, 0x00U, 0x01U})) ==
           with_crc({0x01U, 0x03U, 0x02U, 0x00U, 0x02U}));
    expect_lights(false, true, false, true);

    // Writing Control_Word clears timeout and restarts across uint32_t wraparound.
    clock_ms = std::numeric_limits<uint32_t>::max() - 1000UL;
    loop();
    assert(transact(with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U, 0x01U})) ==
           with_crc({0x01U, 0x06U, 0x00U, 0x00U, 0x00U, 0x01U}));
    expect_lights(true, true, false, false);
    assert(app::g_vfd.fault_status == cfg::FAULT_OK);

    step_after(4999UL);
    expect_lights(true, false, false, false);
    step_after(1UL);
    assert(app::g_vfd.control_word == 0U);
    assert(app::g_vfd.fault_status == cfg::FAULT_TIMEOUT);
    expect_lights(false, false, false, true);
}

int main() {
    check_initial_state();
    check_tagged_union();
    check_read_write_and_comm_light();
    check_discards_and_crc_errors();
    check_exceptions();
    check_emergency_stop();
    check_master_watchdog();
    return 0;
}
