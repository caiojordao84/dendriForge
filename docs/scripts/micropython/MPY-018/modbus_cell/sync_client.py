# Non-blocking Modbus TCP synchronization state machine for MPY-018.
# Demonstrates modular package imports (`import ... as ...` and `from ... import ... as ...`),
# TxID stale-frame rejection, timeout safe mode, and non-blocking reconnect.

import modbus_cell.mbap as mbap
from modbus_cell.transport import BaseTransport as Transport

TICKS_PERIOD = 1 << 30
TICKS_MAX = TICKS_PERIOD - 1
TICKS_HALFPERIOD = 1 << 29

STATE_DISCONNECTED = "DISCONNECTED"
STATE_CONNECTING = "CONNECTING"
STATE_SYNC_IDLE = "SYNC_IDLE"
STATE_WAIT_RESPONSE = "WAIT_RESPONSE"
STATE_RECONNECT_WAIT = "RECONNECT_WAIT"

RESPONSE_TIMEOUT_MS = 1000
MAX_TIMEOUTS = 3
RECONNECT_DELAY_MS = 2000
SYNC_PERIOD_MS = 250
CONNECT_TIMEOUT_MS = 1000
MAX_RX_POLLS_PER_STEP = 8


def ticks_diff_30(end: int, start: int) -> int:
    """Return the signed difference on a 30-bit tick ring."""
    return ((end - start + TICKS_HALFPERIOD) & TICKS_MAX) - TICKS_HALFPERIOD


class HybridCellClient:
    def __init__(
        self,
        transport: Transport,
        unit_id: int = mbap.DEFAULT_UNIT_ID,
        now_ms: int = 0,
    ) -> None:
        self._transport = transport
        self.unit_id = unit_id

        self.state = STATE_DISCONNECTED
        self.tx_id = 0
        self.expected_tx_id = 0
        self.expected_func = 0
        self.req_sent_ms = now_ms
        self.last_sync_ms = now_ms
        self.reconnect_started_ms = now_ms
        self.connect_started_ms = now_ms
        self._rx = bytearray()

        self.stale_frame_count = 0
        self.consecutive_timeouts = 0
        self.needs_initial_read = True
        self.next_op_is_write = False
        self.local_enabled = False

        # Shared Modbus Holding Register cache (0x0000..0x0005)
        self.plc_cmd_word = mbap.PLC_CMD_STOP
        self.plc_weight_sp = 0
        self.plc_heartbeat = 0

        self.mcu_status_word = mbap.STATUS_READY
        self.mcu_measured_g = 0
        self.mcu_part_count = 0

    def set_local_telemetry(self, measured_g: int, part_count: int) -> None:
        self.mcu_measured_g = measured_g & 0xFFFF
        self.mcu_part_count = part_count & 0xFFFF

    def _enter_safe_disconnected(self, now_ms: int) -> None:
        self._transport.close()
        self._rx = bytearray()
        self.state = STATE_RECONNECT_WAIT
        self.reconnect_started_ms = now_ms
        self.needs_initial_read = True
        self.local_enabled = False
        self.plc_cmd_word = mbap.PLC_CMD_STOP
        self.mcu_status_word = mbap.STATUS_READY | mbap.STATUS_COMM_LOST_SAFE

    def _send_read_plc_block(self, now_ms: int) -> bool:
        self.tx_id = mbap.next_tx_id(self.tx_id)
        frame = mbap.build_read_holding_req(
            self.tx_id, self.unit_id, mbap.REG_PLC_CMD_WORD, 3
        )
        if not self._transport.send(frame):
            self._enter_safe_disconnected(now_ms)
            return False
        self.expected_tx_id = self.tx_id
        self.expected_func = mbap.FUNC_READ_HOLDING
        self.req_sent_ms = now_ms
        self.state = STATE_WAIT_RESPONSE
        return True

    def _send_write_mcu_block(self, now_ms: int) -> bool:
        self.tx_id = mbap.next_tx_id(self.tx_id)
        values = (self.mcu_status_word, self.mcu_measured_g, self.mcu_part_count)
        frame = mbap.build_write_multiple_req(
            self.tx_id, self.unit_id, mbap.REG_MCU_STATUS_WORD, values
        )
        if not self._transport.send(frame):
            self._enter_safe_disconnected(now_ms)
            return False
        self.expected_tx_id = self.tx_id
        self.expected_func = mbap.FUNC_WRITE_MULTIPLE
        self.req_sent_ms = now_ms
        self.state = STATE_WAIT_RESPONSE
        return True

    def _attempt_connect(self, now_ms: int, ticks_diff_fn) -> None:
        if self.state != STATE_CONNECTING:
            self.state = STATE_CONNECTING
            self.connect_started_ms = now_ms
        connected = self._transport.connect()
        if connected is None:
            if ticks_diff_fn(now_ms, self.connect_started_ms) >= CONNECT_TIMEOUT_MS:
                self._enter_safe_disconnected(now_ms)
            return
        if not connected:
            self._enter_safe_disconnected(now_ms)
            return
        self.state = STATE_SYNC_IDLE
        self.needs_initial_read = True
        self.consecutive_timeouts = 0
        self.last_sync_ms = now_ms
        self._send_read_plc_block(now_ms)

    def _poll_response(self, now_ms: int, ticks_diff_fn) -> None:
        if not self._transport.is_connected():
            self._enter_safe_disconnected(now_ms)
            return

        for _ in range(MAX_RX_POLLS_PER_STEP):
            frame_size = 0
            if len(self._rx) >= 6:
                length = (self._rx[4] << 8) | self._rx[5]
                if not 2 <= length <= mbap.MAX_MBAP_LENGTH:
                    self._enter_safe_disconnected(now_ms)
                    return
                frame_size = 6 + length
            if not frame_size or len(self._rx) < frame_size:
                chunk = self._transport.recv_nonblocking()
                if not self._transport.is_connected():
                    self._enter_safe_disconnected(now_ms)
                    return
                if not chunk:
                    break
                self._rx.extend(chunk)
                continue

            raw = self._rx[:frame_size]
            self._rx = self._rx[frame_size:]
            parsed = mbap.parse_mbap_frame(raw)
            if parsed is None:
                self.stale_frame_count += 1
                continue

            tx_id, proto_id, _length, unit_id, pdu = parsed
            if (
                (proto_id != mbap.MODBUS_PROTOCOL_ID)
                or (unit_id != self.unit_id)
                or (tx_id != self.expected_tx_id)
            ):
                # Ignore responses for an earlier transaction or a different protocol or unit.
                self.stale_frame_count += 1
                continue

            if self.expected_func == mbap.FUNC_READ_HOLDING:
                regs = mbap.parse_read_holding_resp(pdu, 3)
                if regs is None:
                    self.stale_frame_count += 1
                    continue
                self.plc_cmd_word, self.plc_weight_sp, self.plc_heartbeat = regs
                self.needs_initial_read = False
                self.local_enabled = True
                running_bit = (
                    mbap.STATUS_RUNNING
                    if (self.plc_cmd_word == mbap.PLC_CMD_RUN)
                    else 0
                )
                self.mcu_status_word = mbap.STATUS_READY | running_bit
                self.next_op_is_write = True
            elif self.expected_func == mbap.FUNC_WRITE_MULTIPLE:
                if not mbap.parse_write_multiple_resp(pdu, mbap.REG_MCU_STATUS_WORD, 3):
                    self.stale_frame_count += 1
                    continue
                self.next_op_is_write = False

            self.consecutive_timeouts = 0
            self.last_sync_ms = now_ms
            self.state = STATE_SYNC_IDLE
            return

        if ticks_diff_fn(now_ms, self.req_sent_ms) >= RESPONSE_TIMEOUT_MS:
            self.consecutive_timeouts += 1
            if self.consecutive_timeouts >= MAX_TIMEOUTS:
                self._enter_safe_disconnected(now_ms)
            else:
                self.last_sync_ms = now_ms
                self.state = STATE_SYNC_IDLE

    def step(self, now_ms: int, ticks_diff_fn=ticks_diff_30) -> str:
        """Advance the Modbus TCP state machine by one poll."""
        if self.state in (STATE_DISCONNECTED, STATE_CONNECTING):
            self._attempt_connect(now_ms, ticks_diff_fn)
        elif self.state == STATE_RECONNECT_WAIT:
            if ticks_diff_fn(now_ms, self.reconnect_started_ms) >= RECONNECT_DELAY_MS:
                self._attempt_connect(now_ms, ticks_diff_fn)
        elif self.state == STATE_WAIT_RESPONSE:
            self._poll_response(now_ms, ticks_diff_fn)
        elif self.state == STATE_SYNC_IDLE:
            if not self._transport.is_connected():
                self._enter_safe_disconnected(now_ms)
            elif self.needs_initial_read:
                self._send_read_plc_block(now_ms)
            elif ticks_diff_fn(now_ms, self.last_sync_ms) >= SYNC_PERIOD_MS:
                if self.next_op_is_write:
                    self._send_write_mcu_block(now_ms)
                else:
                    self._send_read_plc_block(now_ms)

        return self.state
