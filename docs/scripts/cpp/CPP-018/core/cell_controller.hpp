#ifndef CELL_CONTROLLER_HPP
#define CELL_CONTROLLER_HPP

#include <stdint.h>

#include "config.hpp"
#include "modbus_tcp.hpp"

namespace cell::ctrl {

enum class LinkState : uint8_t {
    Disconnected = 0U,
    Connecting,
    Syncing,
    Online
};

struct RecipeCommand {
    bool     run_cmd;
    bool     reset_fault;
    uint16_t dose_setpoint_mg;
    uint16_t batch_target;
};

struct PlcTelemetry {
    bool     valid;
    uint16_t status_word;
    bool     plc_running;
    bool     emergency_active;
    bool     batch_done;
    bool     plc_fault;
    uint16_t actual_dose_mg;
    uint16_t bottle_count;
    uint16_t plc_heartbeat;
};

struct PendingRequest {
    bool     active;
    uint16_t tx_id;
    uint8_t  func_code;
    uint32_t sent_at_ms;
};

struct Diagnostics {
    uint32_t stale_frames;
    uint32_t timeouts;
    uint32_t exceptions;
    uint32_t malformed_frames;
    uint32_t reconnect_attempts;
    uint32_t sync_reads_completed;
    uint32_t write_acks;
    uint8_t  consecutive_failures;
};

struct TransportOps {
    bool    (*connect)(const uint8_t ip[4], uint16_t port);
    void    (*disconnect)();
    bool    (*is_connected)();
    bool    (*send_bytes)(const uint8_t* data, uint8_t len);
    uint8_t (*recv_bytes)(uint8_t* out_buf, uint8_t max_len);
};

class CellController {
public:
    void init(uint32_t now_ms);
    void set_recipe(const RecipeCommand& cmd);
    void step(uint32_t now_ms, const TransportOps& transport);

    LinkState           link_state() const { return state_; }
    bool                link_loss_alarm() const { return link_loss_alarm_; }
    bool                write_pending() const { return write_dirty_; }
    const PlcTelemetry& telemetry() const { return telemetry_; }
    const Diagnostics&  diagnostics() const { return diag_; }
    uint16_t            last_tx_id() const { return tx_id_; }

private:
    void enter_disconnected(uint32_t now_ms, const TransportOps& transport);
    void record_failure(uint32_t now_ms, const TransportOps& transport);
    void consume_rx_bytes(uint8_t count);
    bool send_sync_or_poll_read(uint32_t now_ms, const TransportOps& transport);
    bool send_recipe_write(uint32_t now_ms, const TransportOps& transport);

    LinkState      state_               = LinkState::Disconnected;
    bool           link_loss_alarm_     = true;
    bool           write_dirty_         = false;
    bool           heartbeat_bit_       = false;
    uint16_t       tx_id_               = 0U;
    uint32_t       disconnected_at_ms_  = 0UL;
    uint32_t       connect_started_ms_  = 0UL;
    uint32_t       last_poll_ms_        = 0UL;
    RecipeCommand  recipe_              = {false, false, cell::config::DEFAULT_DOSE_MG, cell::config::DEFAULT_BATCH_TARGET};
    PlcTelemetry   telemetry_           = {};
    PendingRequest pending_             = {};
    Diagnostics    diag_                = {};
    uint8_t        rx_buf_[modbus::tcp::MAX_FRAME_SIZE] = {};
    uint8_t        rx_len_              = 0U;
};

} // namespace cell::ctrl

#endif // CELL_CONTROLLER_HPP
