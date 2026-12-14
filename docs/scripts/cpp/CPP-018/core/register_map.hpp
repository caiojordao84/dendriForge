#ifndef MODBUS_REGISTER_MAP_HPP
#define MODBUS_REGISTER_MAP_HPP

#include <stdint.h>

namespace modbus::regs {

// Write registers (MCU -> PLC, base-0 addressing)
constexpr uint16_t REG_CMD_WORD        = 0x0000U;
constexpr uint16_t REG_DOSE_SETPOINT   = 0x0001U;
constexpr uint16_t REG_BATCH_TARGET    = 0x0002U;
constexpr uint16_t CMD_REG_COUNT       = 3U;

constexpr uint16_t CMD_BIT_RUN         = 0x0001U;
constexpr uint16_t CMD_BIT_RESET       = 0x0002U;
constexpr uint16_t CMD_BIT_HEARTBEAT   = 0x0004U;

// Read registers (PLC -> MCU, base-0 addressing)
constexpr uint16_t REG_STATUS_WORD     = 0x0010U;
constexpr uint16_t REG_ACTUAL_DOSE     = 0x0011U;
constexpr uint16_t REG_BOTTLE_COUNT    = 0x0012U;
constexpr uint16_t REG_PLC_HEARTBEAT   = 0x0013U;
constexpr uint16_t STATUS_REG_COUNT    = 4U;

constexpr uint16_t STATUS_BIT_RUNNING  = 0x0001U;
constexpr uint16_t STATUS_BIT_EMERGENCY = 0x0002U;
constexpr uint16_t STATUS_BIT_BATCH_DONE = 0x0004U;
constexpr uint16_t STATUS_BIT_FAULT    = 0x0008U;

} // namespace modbus::regs

#endif // MODBUS_REGISTER_MAP_HPP
