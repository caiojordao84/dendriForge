#ifndef MODBUS_TCP_HPP
#define MODBUS_TCP_HPP

#include <stdint.h>

namespace modbus::tcp {

constexpr uint16_t PROTOCOL_ID_MODBUS = 0x0000U;
constexpr uint8_t  MBAP_SIZE          = 7U;
constexpr uint8_t  FUNC_READ_HOLDING  = 0x03U;
constexpr uint8_t  FUNC_WRITE_MULTI   = 0x10U;
constexpr uint8_t  FUNC_EXCEPTION_BIT = 0x80U;
constexpr uint8_t  MAX_FRAME_SIZE     = 64U;
constexpr uint8_t  MAX_REGS           = 8U;

struct MbapHeader {
    uint16_t transaction_id;
    uint16_t protocol_id;
    uint16_t length;
    uint8_t  unit_id;
};

enum class ParseStatus : uint8_t {
    Ok = 0U,
    Incomplete,
    InvalidProtocol,
    WrongUnitId,
    StaleTransaction,
    Exception,
    Malformed
};

struct ResponseView {
    ParseStatus status;
    MbapHeader  header;
    uint8_t     function_code;
    uint8_t     exception_code;
    uint16_t    start_addr;
    uint16_t    quantity;
    uint16_t    registers[MAX_REGS];
};

uint16_t next_transaction_id(uint16_t current_id);

uint8_t build_read_holding_request(uint16_t tx_id,
                                   uint8_t  unit_id,
                                   uint16_t start_addr,
                                   uint16_t quantity,
                                   uint8_t* out_buf,
                                   uint8_t  out_cap);

uint8_t build_write_multiple_request(uint16_t        tx_id,
                                     uint8_t         unit_id,
                                     uint16_t        start_addr,
                                     const uint16_t* values,
                                     uint16_t        quantity,
                                     uint8_t*        out_buf,
                                     uint8_t         out_cap);

// Returns 0 if incomplete, 0xFF if invalid MBAP length, or full frame size.
uint8_t expected_frame_length(const uint8_t* buf, uint8_t len);

ResponseView parse_response(const uint8_t* buf,
                            uint8_t        len,
                            uint16_t       expected_tx_id,
                            uint8_t        expected_unit_id,
                            uint8_t        expected_func);

} // namespace modbus::tcp

#endif // MODBUS_TCP_HPP
