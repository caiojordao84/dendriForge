#include "cell_controller.hpp"
#include "register_map.hpp"

namespace cell::ctrl {

static uint16_t clamp_u16(uint16_t value, uint16_t min_val, uint16_t max_val) {
    if (value < min_val) {
        return min_val;
    }
    if (value > max_val) {
        return max_val;
    }
    return value;
}

void CellController::init(uint32_t now_ms) {
    state_ = LinkState::Disconnected;
    link_loss_alarm_ = true;
    write_dirty_ = false;
    heartbeat_bit_ = false;
    tx_id_ = 0U;
    disconnected_at_ms_ = static_cast<uint32_t>(now_ms - cell::config::RECONNECT_INTERVAL_MS);
    connect_started_ms_ = now_ms;
    last_poll_ms_ = now_ms;
    recipe_ = {
        false,
        false,
        cell::config::DEFAULT_DOSE_MG,
        cell::config::DEFAULT_BATCH_TARGET
    };
    telemetry_ = PlcTelemetry{};
    pending_ = PendingRequest{};
    diag_ = Diagnostics{};
    rx_len_ = 0U;
}

void CellController::set_recipe(const RecipeCommand& cmd) {
    const uint16_t clamped_dose = clamp_u16(
        cmd.dose_setpoint_mg,
        cell::config::DOSE_MIN_MG,
        cell::config::DOSE_MAX_MG
    );
    const uint16_t clamped_batch = clamp_u16(
        cmd.batch_target,
        cell::config::BATCH_MIN_COUNT,
        cell::config::BATCH_MAX_COUNT
    );

    if (cmd.run_cmd != recipe_.run_cmd ||
        cmd.reset_fault ||
        clamped_dose != recipe_.dose_setpoint_mg ||
        clamped_batch != recipe_.batch_target) {
        recipe_.run_cmd = cmd.run_cmd;
        recipe_.reset_fault = cmd.reset_fault;
        recipe_.dose_setpoint_mg = clamped_dose;
        recipe_.batch_target = clamped_batch;
        write_dirty_ = true;
    }
}

void CellController::enter_disconnected(uint32_t now_ms, const TransportOps& transport) {
    if (transport.disconnect != nullptr) {
        transport.disconnect();
    }
    state_ = LinkState::Disconnected;
    link_loss_alarm_ = true;
    telemetry_ = PlcTelemetry{};
    pending_ = PendingRequest{};
    rx_len_ = 0U;
    disconnected_at_ms_ = now_ms;
}

void CellController::record_failure(uint32_t now_ms, const TransportOps& transport) {
    ++diag_.consecutive_failures;
    if (diag_.consecutive_failures >= cell::config::MAX_CONSECUTIVE_FAILS) {
        enter_disconnected(now_ms, transport);
    }
}

void CellController::consume_rx_bytes(uint8_t count) {
    if (count >= rx_len_) {
        rx_len_ = 0U;
        return;
    }
    const uint8_t remaining = static_cast<uint8_t>(rx_len_ - count);
    for (uint8_t i = 0U; i < remaining; ++i) {
        rx_buf_[i] = rx_buf_[count + i];
    }
    rx_len_ = remaining;
}

bool CellController::send_sync_or_poll_read(uint32_t now_ms, const TransportOps& transport) {
    using modbus::tcp::build_read_holding_request;
    using modbus::tcp::next_transaction_id;

    if (transport.send_bytes == nullptr) {
        return false;
    }
    const uint16_t next_id = next_transaction_id(tx_id_);
    uint8_t frame[12];
    const uint8_t len = build_read_holding_request(
        next_id,
        cell::config::UNIT_ID,
        modbus::regs::REG_STATUS_WORD,
        modbus::regs::STATUS_REG_COUNT,
        frame,
        sizeof(frame)
    );
    if (len == 0U || !transport.send_bytes(frame, len)) {
        record_failure(now_ms, transport);
        return false;
    }
    tx_id_ = next_id;
    pending_ = {true, next_id, modbus::tcp::FUNC_READ_HOLDING, now_ms};
    return true;
}

bool CellController::send_recipe_write(uint32_t now_ms, const TransportOps& transport) {
    using modbus::tcp::build_write_multiple_request;
    using modbus::tcp::next_transaction_id;

    if (transport.send_bytes == nullptr) {
        return false;
    }
    heartbeat_bit_ = !heartbeat_bit_;
    uint16_t cmd_word = 0U;
    if (recipe_.run_cmd && !telemetry_.emergency_active) {
        cmd_word = static_cast<uint16_t>(cmd_word | modbus::regs::CMD_BIT_RUN);
    }
    if (recipe_.reset_fault) {
        cmd_word = static_cast<uint16_t>(cmd_word | modbus::regs::CMD_BIT_RESET);
    }
    if (heartbeat_bit_) {
        cmd_word = static_cast<uint16_t>(cmd_word | modbus::regs::CMD_BIT_HEARTBEAT);
    }

    const uint16_t values[modbus::regs::CMD_REG_COUNT] = {
        cmd_word,
        recipe_.dose_setpoint_mg,
        recipe_.batch_target
    };

    const uint16_t next_id = next_transaction_id(tx_id_);
    uint8_t frame[24];
    const uint8_t len = build_write_multiple_request(
        next_id,
        cell::config::UNIT_ID,
        modbus::regs::REG_CMD_WORD,
        values,
        modbus::regs::CMD_REG_COUNT,
        frame,
        sizeof(frame)
    );
    if (len == 0U || !transport.send_bytes(frame, len)) {
        record_failure(now_ms, transport);
        return false;
    }
    tx_id_ = next_id;
    pending_ = {true, next_id, modbus::tcp::FUNC_WRITE_MULTI, now_ms};
    return true;
}

void CellController::step(uint32_t now_ms, const TransportOps& transport) {
    using modbus::tcp::ParseStatus;
    using modbus::tcp::ResponseView;
    using modbus::tcp::expected_frame_length;
    using modbus::tcp::parse_response;

    if (state_ == LinkState::Disconnected) {
        if ((now_ms - disconnected_at_ms_) < cell::config::RECONNECT_INTERVAL_MS) {
            return;
        }
        ++diag_.reconnect_attempts;
        if (transport.connect == nullptr ||
            !transport.connect(cell::config::PLC_IP, cell::config::PLC_PORT)) {
            disconnected_at_ms_ = now_ms;
            return;
        }
        if (transport.is_connected != nullptr && transport.is_connected()) {
            state_ = LinkState::Syncing;
            pending_ = PendingRequest{};
            rx_len_ = 0U;
            diag_.consecutive_failures = 0U;
        } else {
            state_ = LinkState::Connecting;
            connect_started_ms_ = now_ms;
            return;
        }
    }

    if (state_ == LinkState::Connecting) {
        if (transport.is_connected != nullptr && transport.is_connected()) {
            state_ = LinkState::Syncing;
            pending_ = PendingRequest{};
            rx_len_ = 0U;
            diag_.consecutive_failures = 0U;
        } else if ((now_ms - connect_started_ms_) >= cell::config::RESPONSE_TIMEOUT_MS) {
            ++diag_.timeouts;
            enter_disconnected(now_ms, transport);
            return;
        } else {
            return;
        }
    }

    if (transport.is_connected == nullptr || !transport.is_connected()) {
        enter_disconnected(now_ms, transport);
        return;
    }

    if (transport.recv_bytes != nullptr) {
        const uint8_t free_cap = static_cast<uint8_t>(modbus::tcp::MAX_FRAME_SIZE - rx_len_);
        if (free_cap > 0U) {
            const uint8_t got = transport.recv_bytes(&rx_buf_[rx_len_], free_cap);
            rx_len_ = static_cast<uint8_t>(rx_len_ + got);
        }
    }

    while (rx_len_ > 0U && state_ != LinkState::Disconnected) {
        const uint8_t frame_len = expected_frame_length(rx_buf_, rx_len_);
        if (frame_len == 0U) {
            break;
        }
        if (frame_len == 0xFFU) {
            ++diag_.malformed_frames;
            rx_len_ = 0U;
            record_failure(now_ms, transport);
            break;
        }
        if (!pending_.active) {
            consume_rx_bytes(frame_len);
            ++diag_.stale_frames;
            continue;
        }

        const ResponseView resp = parse_response(
            rx_buf_,
            frame_len,
            pending_.tx_id,
            cell::config::UNIT_ID,
            pending_.func_code
        );
        consume_rx_bytes(frame_len);

        if (resp.status == ParseStatus::StaleTransaction) {
            ++diag_.stale_frames;
            continue;
        }
        if (resp.status == ParseStatus::Ok) {
            pending_.active = false;
            diag_.consecutive_failures = 0U;
            if (resp.function_code == modbus::tcp::FUNC_READ_HOLDING &&
                resp.quantity == modbus::regs::STATUS_REG_COUNT) {
                const uint16_t status_word = resp.registers[0];
                telemetry_.valid = true;
                telemetry_.status_word = status_word;
                telemetry_.plc_running = (status_word & modbus::regs::STATUS_BIT_RUNNING) != 0U;
                telemetry_.emergency_active = (status_word & modbus::regs::STATUS_BIT_EMERGENCY) != 0U;
                telemetry_.batch_done = (status_word & modbus::regs::STATUS_BIT_BATCH_DONE) != 0U;
                telemetry_.plc_fault = (status_word & modbus::regs::STATUS_BIT_FAULT) != 0U;
                telemetry_.actual_dose_mg = resp.registers[1];
                telemetry_.bottle_count = resp.registers[2];
                telemetry_.plc_heartbeat = resp.registers[3];
                last_poll_ms_ = now_ms;
                if (state_ == LinkState::Syncing) {
                    state_ = LinkState::Online;
                    link_loss_alarm_ = false;
                    ++diag_.sync_reads_completed;
                }
            } else if (resp.function_code == modbus::tcp::FUNC_WRITE_MULTI) {
                ++diag_.write_acks;
                write_dirty_ = false;
                recipe_.reset_fault = false;
            } else {
                ++diag_.malformed_frames;
                record_failure(now_ms, transport);
            }
            continue;
        }
        if (resp.status == ParseStatus::Exception) {
            pending_.active = false;
            ++diag_.exceptions;
            record_failure(now_ms, transport);
            continue;
        }

        ++diag_.malformed_frames;
        record_failure(now_ms, transport);
    }

    if (state_ == LinkState::Disconnected) {
        return;
    }

    if (pending_.active) {
        if ((now_ms - pending_.sent_at_ms) >= cell::config::RESPONSE_TIMEOUT_MS) {
            ++diag_.timeouts;
            ++diag_.consecutive_failures;
            enter_disconnected(now_ms, transport);
        }
        return;
    }

    if (state_ == LinkState::Syncing) {
        send_sync_or_poll_read(now_ms, transport);
        return;
    }

    if (write_dirty_) {
        send_recipe_write(now_ms, transport);
    } else if ((now_ms - last_poll_ms_) >= cell::config::POLL_PERIOD_MS) {
        send_sync_or_poll_read(now_ms, transport);
    }
}

} // namespace cell::ctrl
