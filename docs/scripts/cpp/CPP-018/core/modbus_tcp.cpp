#include "modbus_tcp.hpp"

namespace modbus::tcp {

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

uint16_t next_transaction_id(uint16_t current_id) {
    if (current_id == 0U || current_id == 0xFFFFU) {
        return 1U;
    }
    return static_cast<uint16_t>(current_id + 1U);
}

uint8_t build_read_holding_request(uint16_t tx_id,
                                   uint8_t  unit_id,
                                   uint16_t start_addr,
                                   uint16_t quantity,
                                   uint8_t* out_buf,
                                   uint8_t  out_cap) {
    constexpr uint8_t k_frame_len = 12U;
    if (out_buf == nullptr || out_cap < k_frame_len) {
        return 0U;
    }
    write_be16(&out_buf[0], tx_id);
    write_be16(&out_buf[2], PROTOCOL_ID_MODBUS);
    write_be16(&out_buf[4], 6U);
    out_buf[6] = unit_id;
    out_buf[7] = FUNC_READ_HOLDING;
    write_be16(&out_buf[8], start_addr);
    write_be16(&out_buf[10], quantity);
    return k_frame_len;
}

uint8_t build_write_multiple_request(uint16_t        tx_id,
                                     uint8_t         unit_id,
                                     uint16_t        start_addr,
                                     const uint16_t* values,
                                     uint16_t        quantity,
                                     uint8_t*        out_buf,
                                     uint8_t         out_cap) {
    if (values == nullptr || out_buf == nullptr || quantity == 0U || quantity > MAX_REGS) {
        return 0U;
    }
    const uint8_t byte_count = static_cast<uint8_t>(quantity * 2U);
    const uint8_t total_len = static_cast<uint8_t>(13U + byte_count);
    if (out_cap < total_len) {
        return 0U;
    }
    write_be16(&out_buf[0], tx_id);
    write_be16(&out_buf[2], PROTOCOL_ID_MODBUS);
    write_be16(&out_buf[4], static_cast<uint16_t>(7U + byte_count));
    out_buf[6] = unit_id;
    out_buf[7] = FUNC_WRITE_MULTI;
    write_be16(&out_buf[8], start_addr);
    write_be16(&out_buf[10], quantity);
    out_buf[12] = byte_count;
    for (uint16_t i = 0U; i < quantity; ++i) {
        write_be16(&out_buf[13U + (i * 2U)], values[i]);
    }
    return total_len;
}

uint8_t expected_frame_length(const uint8_t* buf, uint8_t len) {
    if (buf == nullptr || len < 6U) {
        return 0U;
    }
    const uint16_t mbap_len = read_be16(&buf[4]);
    if (mbap_len < 2U || mbap_len > static_cast<uint16_t>(MAX_FRAME_SIZE - 6U)) {
        return 0xFFU;
    }
    const uint8_t total_len = static_cast<uint8_t>(6U + mbap_len);
    if (len < total_len) {
        return 0U;
    }
    return total_len;
}

ResponseView parse_response(const uint8_t* buf,
                            uint8_t        len,
                            uint16_t       expected_tx_id,
                            uint8_t        expected_unit_id,
                            uint8_t        expected_func) {
    using modbus::tcp::MbapHeader;
    using modbus::tcp::ParseStatus;
    using modbus::tcp::ResponseView;

    ResponseView view = {};
    const uint8_t expected_len = expected_frame_length(buf, len);
    if (expected_len == 0U) {
        view.status = ParseStatus::Incomplete;
        return view;
    }
    if (expected_len == 0xFFU || len < expected_len) {
        view.status = ParseStatus::Malformed;
        return view;
    }

    const MbapHeader header = {
        read_be16(&buf[0]),
        read_be16(&buf[2]),
        read_be16(&buf[4]),
        buf[6]
    };
    view.header = header;

    if (header.protocol_id != PROTOCOL_ID_MODBUS) {
        view.status = ParseStatus::InvalidProtocol;
        return view;
    }
    if (header.unit_id != expected_unit_id) {
        view.status = ParseStatus::WrongUnitId;
        return view;
    }
    if (header.transaction_id != expected_tx_id) {
        view.status = ParseStatus::StaleTransaction;
        return view;
    }

    const uint8_t func = buf[7];
    view.function_code = func;

    if ((func & FUNC_EXCEPTION_BIT) != 0U) {
        if (header.length != 3U ||
            static_cast<uint8_t>(func & ~FUNC_EXCEPTION_BIT) != expected_func) {
            view.status = ParseStatus::Malformed;
            return view;
        }
        view.status = ParseStatus::Exception;
        view.exception_code = buf[8];
        return view;
    }

    if (func != expected_func) {
        view.status = ParseStatus::Malformed;
        return view;
    }

    if (func == FUNC_READ_HOLDING) {
        if (header.length < 3U) {
            view.status = ParseStatus::Malformed;
            return view;
        }
        const uint8_t byte_count = buf[8];
        if (byte_count == 0U || (byte_count % 2U) != 0U) {
            view.status = ParseStatus::Malformed;
            return view;
        }
        const uint16_t qty = static_cast<uint16_t>(byte_count / 2U);
        if (qty > MAX_REGS || header.length != static_cast<uint16_t>(3U + byte_count)) {
            view.status = ParseStatus::Malformed;
            return view;
        }
        view.quantity = qty;
        for (uint16_t i = 0U; i < qty; ++i) {
            view.registers[i] = read_be16(&buf[9U + (i * 2U)]);
        }
        view.status = ParseStatus::Ok;
        return view;
    }

    if (func == FUNC_WRITE_MULTI) {
        if (header.length != 6U) {
            view.status = ParseStatus::Malformed;
            return view;
        }
        view.start_addr = read_be16(&buf[8]);
        view.quantity = read_be16(&buf[10]);
        view.status = ParseStatus::Ok;
        return view;
    }

    view.status = ParseStatus::Malformed;
    return view;
}

} // namespace modbus::tcp
