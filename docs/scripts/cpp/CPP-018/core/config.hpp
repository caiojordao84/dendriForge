#ifndef CELL_CONFIG_HPP
#define CELL_CONFIG_HPP

#include <stdint.h>

namespace cell::config {

constexpr uint8_t  PLC_IP[4]             = {192U, 168U, 1U, 10U};
constexpr uint16_t PLC_PORT              = 502U;
constexpr uint8_t  UNIT_ID               = 1U;

constexpr uint32_t POLL_PERIOD_MS        = 200UL;
constexpr uint32_t RESPONSE_TIMEOUT_MS   = 1000UL;
constexpr uint32_t RECONNECT_INTERVAL_MS = 2000UL;
constexpr uint8_t  MAX_CONSECUTIVE_FAILS = 3U;

constexpr uint16_t DOSE_MIN_MG           = 100U;
constexpr uint16_t DOSE_MAX_MG           = 5000U;
constexpr uint16_t BATCH_MIN_COUNT       = 1U;
constexpr uint16_t BATCH_MAX_COUNT       = 1000U;

constexpr uint16_t DEFAULT_DOSE_MG       = 500U;
constexpr uint16_t DEFAULT_BATCH_TARGET  = 100U;

} // namespace cell::config

#endif // CELL_CONFIG_HPP
