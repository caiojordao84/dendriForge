/**
 * @file cpp-016-arduino-modbus-rtu-vfd.cpp
 * @brief Arduino Uno variant of the CPP-016 VFD Modbus RTU slave over UART.
 *
 * Uses hardware Serial (9600 bps, 8N1) for Modbus RTU frames, D2 as an NC
 * emergency-stop input with INPUT_PULLUP, and D8..D11 as active-high status
 * indicators.
 */

#include <Arduino.h>
#include <stdint.h>

// -----------------------------------------------------------------------------
// Configuration, Register Map & Protocol Constants
// -----------------------------------------------------------------------------
namespace cfg {

constexpr uint8_t  SLAVE_ID             = 0x01U;
constexpr uint32_t UART_BAUD            = 9600UL;

constexpr uint32_t FRAME_SILENCE_MS     = 10UL;
constexpr uint32_t MASTER_TIMEOUT_MS    = 5000UL;
constexpr uint32_t COMM_OK_PULSE_MS     = 100UL;

constexpr uint8_t  RX_BUF_SIZE          = 32U;
constexpr uint8_t  TX_BUF_SIZE          = 32U;
constexpr uint8_t  MIN_FRAME_LEN        = 4U;

constexpr uint8_t  FUNC_READ_HOLDING    = 0x03U;
constexpr uint8_t  FUNC_WRITE_SINGLE    = 0x06U;
constexpr uint8_t  FUNC_EXCEPTION_BIT   = 0x80U;

constexpr uint8_t  EX_ILLEGAL_FUNCTION  = 0x01U;
constexpr uint8_t  EX_ILLEGAL_DATA_ADDR = 0x02U;
constexpr uint8_t  EX_ILLEGAL_DATA_VAL  = 0x03U;

constexpr uint16_t CRC_INIT             = 0xFFFFU;
constexpr uint16_t CRC_POLY             = 0xA001U;

// Holding registers (16-bit unsigned)
constexpr uint16_t REG_CONTROL_WORD     = 0x0000U;
constexpr uint16_t REG_FREQ_SETPOINT    = 0x0001U;
constexpr uint16_t REG_ACTUAL_FREQ      = 0x0002U;
constexpr uint16_t REG_MOTOR_TEMP       = 0x0003U;
constexpr uint16_t REG_FAULT_STATUS     = 0x0004U;
constexpr uint16_t REG_COUNT            = 5U;

constexpr uint16_t FREQ_MAX_DECI_HZ     = 500U;
constexpr uint16_t BASE_MOTOR_TEMP_DC   = 355U;

constexpr uint16_t FAULT_OK             = 0U;
constexpr uint16_t FAULT_EMERGENCY      = 1U;
constexpr uint16_t FAULT_TIMEOUT        = 2U;

// Arduino Uno pin map (UART uses D0/D1)
constexpr uint8_t  PIN_EMERGENCY        = 2U;  // D2 (PD2), NC to GND
constexpr uint8_t  PIN_MOTOR_RUN_LIGHT  = 8U;  // D8 (PB0)
constexpr uint8_t  PIN_COMM_OK_LIGHT    = 9U;  // D9 (PB1)
constexpr uint8_t  PIN_CRC_ERR_LIGHT    = 10U; // D10 (PB2)
constexpr uint8_t  PIN_TIMEOUT_LIGHT    = 11U; // D11 (PB3)

} // namespace cfg

// -----------------------------------------------------------------------------
// Arduino Hardware Abstraction Layer (HAL)
// -----------------------------------------------------------------------------
namespace hal {

void uart_init(uint32_t baud) { Serial.begin(baud); }

bool uart_read_byte(uint8_t& out_byte) {
    if (Serial.available() <= 0) {
        return false;
    }
    const int value = Serial.read();
    if (value < 0) {
        return false;
    }
    out_byte = static_cast<uint8_t>(value);
    return true;
}

void uart_write_bytes(const uint8_t* data, uint8_t length) {
    Serial.write(data, length);
}

bool gpio_read(uint8_t pin) { return digitalRead(pin) == HIGH; }
void gpio_write(uint8_t pin, bool level) { digitalWrite(pin, level ? HIGH : LOW); }
void gpio_set_input_pullup(uint8_t pin) { pinMode(pin, INPUT_PULLUP); }
void gpio_set_output(uint8_t pin) { pinMode(pin, OUTPUT); }
uint32_t uptime_ms() { return millis(); }

} // namespace hal

// -----------------------------------------------------------------------------
// Modbus RTU Tagged Union, Byte Helpers & VFD State Machine
// -----------------------------------------------------------------------------
namespace app {

enum class FrameKind : uint8_t {
    None = 0U,
    ReadReq,
    WriteReq,
    ReadResp,
    WriteResp,
    Exception
};

struct ReadReqPayload {
    uint16_t start_addr;
    uint16_t quantity;
};

struct WriteReqPayload {
    uint16_t addr;
    uint16_t value;
};

struct ReadRespPayload {
    uint8_t  byte_count;
    uint16_t values[cfg::REG_COUNT];
};

struct WriteRespPayload {
    uint16_t addr;
    uint16_t value;
};

struct ExceptionPayload {
    uint8_t func_code;
    uint8_t exception_code;
};

union FrameData {
    ReadReqPayload   read_req;
    WriteReqPayload  write_req;
    ReadRespPayload  read_resp;
    WriteRespPayload write_resp;
    ExceptionPayload exception;
};

struct ModbusFrame {
    uint8_t   slave_id;
    FrameKind kind;
    FrameData data;
};

struct VfdState {
    uint16_t control_word;
    uint16_t freq_setpoint;
    uint16_t fault_status;

    bool     motor_run_light;
    bool     comm_ok_active;
    bool     crc_err_light;
    bool     timeout_light;

    uint32_t comm_ok_start_ms;
    uint32_t last_valid_comm_ms;

    uint8_t  rx_buf[cfg::RX_BUF_SIZE];
    uint8_t  rx_len;
    bool     rx_active;
    bool     rx_overflow;
    uint32_t last_rx_byte_ms;
};

static VfdState g_vfd;

static uint16_t read_be16(const uint8_t* buf) {
    return static_cast<uint16_t>(
        (static_cast<uint16_t>(buf[0]) << 8U) |
        static_cast<uint16_t>(buf[1])
    );
}

static void write_be16(uint8_t* buf, uint16_t word) {
    buf[0] = static_cast<uint8_t>((word >> 8U) & 0xFFU);
    buf[1] = static_cast<uint8_t>(word & 0xFFU);
}

static uint16_t read_le16(const uint8_t* buf) {
    return static_cast<uint16_t>(
        static_cast<uint16_t>(buf[0]) |
        (static_cast<uint16_t>(buf[1]) << 8U)
    );
}

static void write_le16(uint8_t* buf, uint16_t word) {
    buf[0] = static_cast<uint8_t>(word & 0xFFU);
    buf[1] = static_cast<uint8_t>((word >> 8U) & 0xFFU);
}

static uint16_t crc16_modbus(const uint8_t* data, uint8_t len) {
    uint16_t crc = cfg::CRC_INIT;
    for (uint8_t i = 0U; i < len; ++i) {
        crc = static_cast<uint16_t>(crc ^ static_cast<uint16_t>(data[i]));
        for (uint8_t bit = 0U; bit < 8U; ++bit) {
            if ((crc & 0x0001U) != 0U) {
                crc = static_cast<uint16_t>((crc >> 1U) ^ cfg::CRC_POLY);
            } else {
                crc = static_cast<uint16_t>(crc >> 1U);
            }
        }
    }
    return crc;
}

static uint16_t compute_actual_freq(const VfdState& st, bool emerg_ok) {
    return (emerg_ok && st.control_word == 1U) ? st.freq_setpoint : 0U;
}

static uint16_t compute_motor_temp(const VfdState& st, bool emerg_ok) {
    const uint16_t actual_freq = compute_actual_freq(st, emerg_ok);
    return static_cast<uint16_t>(cfg::BASE_MOTOR_TEMP_DC + (actual_freq / 10U));
}

static uint16_t read_register(const VfdState& st, uint16_t addr, bool emerg_ok) {
    switch (addr) {
        case cfg::REG_CONTROL_WORD:  return st.control_word;
        case cfg::REG_FREQ_SETPOINT: return st.freq_setpoint;
        case cfg::REG_ACTUAL_FREQ:   return compute_actual_freq(st, emerg_ok);
        case cfg::REG_MOTOR_TEMP:    return compute_motor_temp(st, emerg_ok);
        case cfg::REG_FAULT_STATUS:  return st.fault_status;
        default:                     return 0U;
    }
}

static ModbusFrame make_exception(uint8_t slave_id, uint8_t func_code, uint8_t ex_code) {
    ModbusFrame frame = {};
    frame.slave_id = slave_id;
    frame.kind = FrameKind::Exception;
    frame.data.exception.func_code = func_code;
    frame.data.exception.exception_code = ex_code;
    return frame;
}

static ModbusFrame parse_request(const uint8_t* buf, uint8_t len) {
    const uint8_t slave_id = buf[0];
    const uint8_t func = buf[1];
    ModbusFrame frame = {};
    frame.slave_id = slave_id;

    if (func == cfg::FUNC_READ_HOLDING) {
        if (len != 8U) {
            return make_exception(slave_id, func, cfg::EX_ILLEGAL_DATA_VAL);
        }
        frame.kind = FrameKind::ReadReq;
        frame.data.read_req.start_addr = read_be16(&buf[2]);
        frame.data.read_req.quantity = read_be16(&buf[4]);
        return frame;
    }

    if (func == cfg::FUNC_WRITE_SINGLE) {
        if (len != 8U) {
            return make_exception(slave_id, func, cfg::EX_ILLEGAL_DATA_VAL);
        }
        frame.kind = FrameKind::WriteReq;
        frame.data.write_req.addr = read_be16(&buf[2]);
        frame.data.write_req.value = read_be16(&buf[4]);
        return frame;
    }

    return make_exception(slave_id, func, cfg::EX_ILLEGAL_FUNCTION);
}

static ModbusFrame handle_request(const ModbusFrame& req, VfdState& st, bool emerg_ok) {
    if (req.kind == FrameKind::Exception) {
        return req;
    }

    if (req.kind == FrameKind::ReadReq) {
        const uint16_t start = req.data.read_req.start_addr;
        const uint16_t qty = req.data.read_req.quantity;

        if (qty == 0U || qty > 125U) {
            return make_exception(req.slave_id, cfg::FUNC_READ_HOLDING, cfg::EX_ILLEGAL_DATA_VAL);
        }
        if (start >= cfg::REG_COUNT || qty > (cfg::REG_COUNT - start)) {
            return make_exception(req.slave_id, cfg::FUNC_READ_HOLDING, cfg::EX_ILLEGAL_DATA_ADDR);
        }

        ModbusFrame resp = {};
        resp.slave_id = req.slave_id;
        resp.kind = FrameKind::ReadResp;
        resp.data.read_resp.byte_count = static_cast<uint8_t>(qty * 2U);
        for (uint16_t i = 0U; i < qty; ++i) {
            resp.data.read_resp.values[i] =
                read_register(st, static_cast<uint16_t>(start + i), emerg_ok);
        }
        return resp;
    }

    if (req.kind == FrameKind::WriteReq) {
        const uint16_t addr = req.data.write_req.addr;
        const uint16_t value = req.data.write_req.value;

        if (addr >= cfg::REG_COUNT) {
            return make_exception(req.slave_id, cfg::FUNC_WRITE_SINGLE, cfg::EX_ILLEGAL_DATA_ADDR);
        }
        if (addr == cfg::REG_ACTUAL_FREQ ||
            addr == cfg::REG_MOTOR_TEMP ||
            addr == cfg::REG_FAULT_STATUS) {
            return make_exception(req.slave_id, cfg::FUNC_WRITE_SINGLE, cfg::EX_ILLEGAL_DATA_ADDR);
        }

        if (addr == cfg::REG_CONTROL_WORD) {
            if (value > 1U) {
                return make_exception(req.slave_id, cfg::FUNC_WRITE_SINGLE, cfg::EX_ILLEGAL_DATA_VAL);
            }
            if (emerg_ok) {
                st.control_word = value;
                st.timeout_light = false;
                st.fault_status = cfg::FAULT_OK;
            }
        } else if (addr == cfg::REG_FREQ_SETPOINT) {
            if (value > cfg::FREQ_MAX_DECI_HZ) {
                return make_exception(req.slave_id, cfg::FUNC_WRITE_SINGLE, cfg::EX_ILLEGAL_DATA_VAL);
            }
            st.freq_setpoint = value;
        }

        ModbusFrame resp = {};
        resp.slave_id = req.slave_id;
        resp.kind = FrameKind::WriteResp;
        resp.data.write_resp.addr = addr;
        resp.data.write_resp.value = value;
        return resp;
    }

    return make_exception(req.slave_id, 0U, cfg::EX_ILLEGAL_FUNCTION);
}

static uint8_t encode_response(const ModbusFrame& resp, uint8_t* out_buf) {
    uint8_t len = 0U;
    out_buf[len++] = resp.slave_id;

    switch (resp.kind) {
        case FrameKind::ReadResp: {
            out_buf[len++] = cfg::FUNC_READ_HOLDING;
            out_buf[len++] = resp.data.read_resp.byte_count;
            const uint8_t count = static_cast<uint8_t>(resp.data.read_resp.byte_count / 2U);
            for (uint8_t i = 0U; i < count; ++i) {
                write_be16(&out_buf[len], resp.data.read_resp.values[i]);
                len = static_cast<uint8_t>(len + 2U);
            }
            break;
        }
        case FrameKind::WriteResp:
            out_buf[len++] = cfg::FUNC_WRITE_SINGLE;
            write_be16(&out_buf[len], resp.data.write_resp.addr);
            len = static_cast<uint8_t>(len + 2U);
            write_be16(&out_buf[len], resp.data.write_resp.value);
            len = static_cast<uint8_t>(len + 2U);
            break;

        case FrameKind::Exception:
            out_buf[len++] = static_cast<uint8_t>(
                resp.data.exception.func_code | cfg::FUNC_EXCEPTION_BIT
            );
            out_buf[len++] = resp.data.exception.exception_code;
            break;

        case FrameKind::None:
        case FrameKind::ReadReq:
        case FrameKind::WriteReq:
        default:
            return 0U;
    }

    const uint16_t crc = crc16_modbus(out_buf, len);
    write_le16(&out_buf[len], crc);
    len = static_cast<uint8_t>(len + 2U);
    return len;
}

static void reset_rx_buffer(VfdState& st) {
    st.rx_len = 0U;
    st.rx_active = false;
    st.rx_overflow = false;
}

static void process_rx_buffer(VfdState& st, bool emerg_ok, uint32_t now_ms) {
    const uint8_t len = st.rx_len;
    const bool overflow = st.rx_overflow;
    if (overflow || len < cfg::MIN_FRAME_LEN) {
        reset_rx_buffer(st);
        return;
    }

    if (st.rx_buf[0] != cfg::SLAVE_ID) {
        reset_rx_buffer(st);
        return;
    }

    const uint8_t payload_len = static_cast<uint8_t>(len - 2U);
    const uint16_t expected_crc = crc16_modbus(st.rx_buf, payload_len);
    const uint16_t received_crc = read_le16(&st.rx_buf[payload_len]);
    if (expected_crc != received_crc) {
        st.crc_err_light = true;
        reset_rx_buffer(st);
        return;
    }

    st.crc_err_light = false;
    st.last_valid_comm_ms = now_ms;
    st.comm_ok_active = true;
    st.comm_ok_start_ms = now_ms;

    const ModbusFrame req = parse_request(st.rx_buf, len);
    reset_rx_buffer(st);

    const ModbusFrame resp = handle_request(req, st, emerg_ok);
    uint8_t tx_buf[cfg::TX_BUF_SIZE];
    const uint8_t tx_len = encode_response(resp, tx_buf);
    if (tx_len > 0U) {
        hal::uart_write_bytes(tx_buf, tx_len);
    }
}

static void vfd_init() {
    hal::uart_init(cfg::UART_BAUD);
    hal::gpio_set_input_pullup(cfg::PIN_EMERGENCY);

    constexpr uint8_t output_pins[] = {
        cfg::PIN_MOTOR_RUN_LIGHT,
        cfg::PIN_COMM_OK_LIGHT,
        cfg::PIN_CRC_ERR_LIGHT,
        cfg::PIN_TIMEOUT_LIGHT,
    };
    for (const uint8_t pin : output_pins) {
        hal::gpio_write(pin, false);
        hal::gpio_set_output(pin);
    }

    g_vfd = VfdState{};
    g_vfd.last_valid_comm_ms = hal::uptime_ms();
}

static void vfd_step() {
    const uint32_t now_ms = hal::uptime_ms();
    const bool emerg_ok = !hal::gpio_read(cfg::PIN_EMERGENCY);

    if (!emerg_ok) {
        g_vfd.control_word = 0U;
        g_vfd.fault_status = cfg::FAULT_EMERGENCY;
        g_vfd.timeout_light = false;
        g_vfd.motor_run_light = false;
    } else if (g_vfd.fault_status == cfg::FAULT_EMERGENCY) {
        g_vfd.fault_status = cfg::FAULT_OK;
    }

    uint8_t byte = 0U;
    while (hal::uart_read_byte(byte)) {
        if (g_vfd.rx_len < cfg::RX_BUF_SIZE) {
            g_vfd.rx_buf[g_vfd.rx_len++] = byte;
        } else {
            g_vfd.rx_overflow = true;
        }
        g_vfd.rx_active = true;
        g_vfd.last_rx_byte_ms = now_ms;
    }

    if (g_vfd.rx_active && (now_ms - g_vfd.last_rx_byte_ms) >= cfg::FRAME_SILENCE_MS) {
        process_rx_buffer(g_vfd, emerg_ok, now_ms);
    }

    if (emerg_ok && g_vfd.control_word == 1U) {
        if ((now_ms - g_vfd.last_valid_comm_ms) >= cfg::MASTER_TIMEOUT_MS) {
            g_vfd.control_word = 0U;
            g_vfd.timeout_light = true;
            g_vfd.fault_status = cfg::FAULT_TIMEOUT;
        }
    }

    g_vfd.motor_run_light = emerg_ok && (g_vfd.control_word == 1U);
    if (g_vfd.comm_ok_active && (now_ms - g_vfd.comm_ok_start_ms) >= cfg::COMM_OK_PULSE_MS) {
        g_vfd.comm_ok_active = false;
    }

    hal::gpio_write(cfg::PIN_MOTOR_RUN_LIGHT, g_vfd.motor_run_light);
    hal::gpio_write(cfg::PIN_COMM_OK_LIGHT, g_vfd.comm_ok_active);
    hal::gpio_write(cfg::PIN_CRC_ERR_LIGHT, g_vfd.crc_err_light);
    hal::gpio_write(cfg::PIN_TIMEOUT_LIGHT, g_vfd.timeout_light);
}

} // namespace app

void setup() {
    app::vfd_init();
}

void loop() {
    app::vfd_step();
}
