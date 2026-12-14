#!/usr/bin/env python3
"""Host deterministic oracle for MPY-018 (Hybrid PLC-MCU Modbus TCP Cell)."""

import ast
from pathlib import Path
import sys
import warnings

from mpy_shim import SimEnvironment, TICKS_MAX


CASE_DIR = Path(__file__).resolve().parent.parent / "MPY-018"
PKG_DIR = CASE_DIR / "modbus_cell"
BOARD_SRC = CASE_DIR / "mpy-018-modbus-tcp-cell.py"
PKG_FILES = (
    PKG_DIR / "__init__.py",
    PKG_DIR / "mbap.py",
    PKG_DIR / "transport.py",
    PKG_DIR / "sync_client.py",
    BOARD_SRC,
)


def check_syntax_imports_and_abstraction() -> None:
    trees = {}
    for src in PKG_FILES:
        text = src.read_text(encoding="utf-8")
        with warnings.catch_warnings():
            warnings.simplefilter("error", SyntaxWarning)
            tree = ast.parse(text, filename=str(src))
            compile(tree, str(src), "exec")
        trees[src.name] = tree

    # sync_client.py and mbap.py must contain zero socket imports
    for mod_name in ("mbap.py", "sync_client.py"):
        for node in ast.walk(trees[mod_name]):
            if isinstance(node, ast.Import):
                assert all(a.name != "socket" for a in node.names), mod_name
            elif isinstance(node, ast.ImportFrom):
                assert node.module != "socket", mod_name

    # Verify explicit `import ... as ...` and `from ... import ... as ...` in sync_client.py & board
    sync_imports = [
        n for n in ast.walk(trees["sync_client.py"]) if isinstance(n, (ast.Import, ast.ImportFrom))
    ]
    assert any(
        isinstance(n, ast.Import) and any(a.asname == "mbap" for a in n.names)
        for n in sync_imports
    )
    assert any(
        isinstance(n, ast.ImportFrom) and any(a.asname == "Transport" for a in n.names)
        for n in sync_imports
    )


def check_mbap_codec_and_txid_wrap() -> None:
    sys.path.insert(0, str(CASE_DIR))
    try:
        import modbus_cell.mbap as mbap
    finally:
        sys.path.pop(0)

    assert mbap.next_tx_id(0) == 1
    assert mbap.next_tx_id(1) == 2
    assert mbap.next_tx_id(65534) == 65535
    assert mbap.next_tx_id(65535) == 1

    req = mbap.build_read_holding_req(0x1234, 0x01, 0x0000, 3)
    assert req == bytes.fromhex("12 34 00 00 00 06 01 03 00 00 00 03")
    parsed = mbap.parse_mbap_frame(req)
    assert parsed == (0x1234, 0x0000, 6, 0x01, bytes.fromhex("03 00 00 00 03"))

    wreq = mbap.build_write_multiple_req(7, 0x01, 0x0003, (3, 1250, 9))
    # PDU: 10 0003 0003 06 0003 04E2 0009 (12 bytes) -> Len = 1 + 12 = 13 (0x000D)
    assert wreq == bytes.fromhex("00 07 00 00 00 0D 01 10 00 03 00 03 06 00 03 04 E2 00 09")


def _make_read_resp(mbap_mod, tx_id: int, regs: tuple, *, proto_id: int = 0x0000, unit_id: int = 0x01) -> bytes:
    pdu = bytearray((0x03, len(regs) * 2))
    for r in regs:
        pdu.append((r >> 8) & 0xFF)
        pdu.append(r & 0xFF)
    length = 1 + len(pdu)
    return (
        bytes(((tx_id >> 8) & 0xFF, tx_id & 0xFF, (proto_id >> 8) & 0xFF, proto_id & 0xFF, (length >> 8) & 0xFF, length & 0xFF, unit_id))
        + bytes(pdu)
    )


def _make_write_mult_resp(tx_id: int, start_addr: int, qty: int) -> bytes:
    pdu = bytes((0x10, (start_addr >> 8) & 0xFF, start_addr & 0xFF, (qty >> 8) & 0xFF, qty & 0xFF))
    return bytes(((tx_id >> 8) & 0xFF, tx_id & 0xFF, 0x00, 0x00, 0x00, 1 + len(pdu), 0x01)) + pdu


def check_sync_stale_timeout_and_reconnect() -> None:
    import modbus_cell.mbap as mbap
    import modbus_cell.sync_client as sc
    from modbus_cell.transport import BaseTransport

    class MockPlcTransport(BaseTransport):
        def __init__(self) -> None:
            self.connected = False
            self.connect_calls = 0
            self.close_calls = 0
            self.allow_connect = True
            self.connect_pending = 1
            self.sent_frames: list[bytes] = []
            self.rx_queue: list[bytes] = []

        def connect(self) -> bool | None:
            self.connect_calls += 1
            if self.connect_pending:
                self.connect_pending -= 1
                return None
            if not self.allow_connect:
                self.connected = False
                return False
            self.connected = True
            return True

        def close(self) -> None:
            if self.connected:
                self.close_calls += 1
            self.connected = False

        def send(self, data: bytes) -> bool:
            if not self.connected:
                return False
            self.sent_frames.append(bytes(data))
            return True

        def recv_nonblocking(self) -> bytes:
            if (not self.connected) or (not self.rx_queue):
                return b""
            return self.rx_queue.pop(0)

        def is_connected(self) -> bool:
            return self.connected

    sim = SimEnvironment(start_ms=TICKS_MAX - 1500)
    mod = sim.load_module(BOARD_SRC, "mpy_018")
    transport = MockPlcTransport()
    mod.setup(transport=transport)
    client = mod.get_client()

    # 1. Connect + immediate mandatory initial PLC read (TxID=1, func=0x03)
    assert mod.loop() == sc.STATE_CONNECTING and not transport.sent_frames
    assert mod.loop() == sc.STATE_WAIT_RESPONSE
    assert len(transport.sent_frames) == 1
    tx1, _p, _l, _u, pdu1 = mbap.parse_mbap_frame(transport.sent_frames[0])
    assert tx1 == 1 and pdu1[0] == mbap.FUNC_READ_HOLDING
    assert client.local_enabled is False

    # PLC responds with RUN=1, SP=1250 g, HB=42
    response = _make_read_resp(mbap, 1, (mbap.PLC_CMD_RUN, 1250, 42))
    for chunk in (response[:4], response[4:9]):
        transport.rx_queue.append(chunk)
        assert mod.loop() == sc.STATE_WAIT_RESPONSE
        assert client.local_enabled is False
    transport.rx_queue.append(response[9:])
    assert mod.loop() == sc.STATE_SYNC_IDLE
    assert (client.plc_cmd_word, client.plc_weight_sp, client.plc_heartbeat) == (1, 1250, 42)
    assert client.local_enabled is True
    assert client.mcu_status_word == (mbap.STATUS_READY | mbap.STATUS_RUNNING)

    # 2. Alternates to 0x10 Write Multiple Registers after SYNC_PERIOD_MS = 250 ms
    client.set_local_telemetry(1248, 17)
    sim.advance_ms(249)
    assert mod.loop() == sc.STATE_SYNC_IDLE
    sim.advance_ms(1)
    assert mod.loop() == sc.STATE_WAIT_RESPONSE
    tx2, _p, _l, _u, pdu2 = mbap.parse_mbap_frame(transport.sent_frames[-1])
    assert tx2 == 2 and pdu2[0] == mbap.FUNC_WRITE_MULTIPLE
    transport.rx_queue.append(_make_write_mult_resp(2, 0x0003, 3))
    assert mod.loop() == sc.STATE_SYNC_IDLE

    # 3. Next cycle alternates back to 0x03 Read (TxID=3); inject stale TxID=1 and bad Proto=0x0001
    sim.advance_ms(250)
    assert mod.loop() == sc.STATE_WAIT_RESPONSE
    assert client.expected_tx_id == 3

    stale = _make_read_resp(mbap, 1, (0, 999, 1))
    wrong_protocol = _make_read_resp(mbap, 3, (0, 888, 2), proto_id=1)
    match = _make_read_resp(mbap, 3, (1, 1250, 43))
    transport.rx_queue.append(stale + wrong_protocol + match[:5])
    assert mod.loop() == sc.STATE_WAIT_RESPONSE  # stays waiting, PLC cache untouched!
    assert client.stale_frame_count == 2
    assert (client.plc_cmd_word, client.plc_weight_sp, client.plc_heartbeat) == (1, 1250, 42)

    # Matching TxID=3 arrives inside timeout -> updates heartbeat
    transport.rx_queue.append(match[5:])
    assert mod.loop() == sc.STATE_SYNC_IDLE
    assert client.plc_heartbeat == 43

    # 4. 3 consecutive response timeouts (1000 ms each) -> COMM_LOST_SAFE + RECONNECT_WAIT
    for _attempt in range(3):
        sim.advance_ms(250)
        assert mod.loop() == sc.STATE_WAIT_RESPONSE
        sim.advance_ms(999)
        assert mod.loop() == sc.STATE_WAIT_RESPONSE
        sim.advance_ms(1)
        st = mod.loop()
    assert st == sc.STATE_RECONNECT_WAIT
    assert transport.connected is False
    assert client.consecutive_timeouts == 3
    assert client.local_enabled is False
    assert client.plc_cmd_word == mbap.PLC_CMD_STOP
    assert (client.mcu_status_word & mbap.STATUS_COMM_LOST_SAFE) != 0
    assert (client.mcu_status_word & mbap.STATUS_RUNNING) == 0

    # 5. Non-blocking reconnect after RECONNECT_DELAY_MS = 2000 ms across 30-bit rollover
    sim.advance_ms(1999)
    assert mod.loop() == sc.STATE_RECONNECT_WAIT
    sim.advance_ms(1)
    assert mod.loop() == sc.STATE_WAIT_RESPONSE
    assert transport.connected is True

    # First frame after reconnect MUST be mandatory sync READ (0x03), never WRITE (0x10)
    tx_re, _p, _l, _u, pdu_re = mbap.parse_mbap_frame(transport.sent_frames[-1])
    assert pdu_re[0] == mbap.FUNC_READ_HOLDING
    transport.rx_queue.append(_make_read_resp(mbap, tx_re, (1, 1500, 44)))
    assert mod.loop() == sc.STATE_SYNC_IDLE
    assert (client.mcu_status_word & mbap.STATUS_COMM_LOST_SAFE) == 0
    assert (client.plc_cmd_word, client.plc_weight_sp, client.plc_heartbeat) == (1, 1500, 44)
    assert client.local_enabled is True

    # An out-of-range MBAP length cannot be framed safely on this stream.
    sim.advance_ms(sc.SYNC_PERIOD_MS)
    assert mod.loop() == sc.STATE_WAIT_RESPONSE
    transport.rx_queue.append(b"\x00\x01\x00\x00\x00\xFF")
    assert mod.loop() == sc.STATE_RECONNECT_WAIT
    assert not transport.connected and not client.local_enabled
    assert client.mcu_status_word & mbap.STATUS_COMM_LOST_SAFE

    # A connect attempt that never completes enters safe retry at its deadline.
    transport.connect_pending = 3
    sim.advance_ms(sc.RECONNECT_DELAY_MS)
    assert mod.loop() == sc.STATE_CONNECTING
    sim.advance_ms(sc.CONNECT_TIMEOUT_MS - 1)
    assert mod.loop() == sc.STATE_CONNECTING
    sim.advance_ms(1)
    assert mod.loop() == sc.STATE_RECONNECT_WAIT
    assert sim.sleep_calls == 0


def run() -> None:
    check_syntax_imports_and_abstraction()
    check_mbap_codec_and_txid_wrap()
    check_sync_stale_timeout_and_reconnect()


if __name__ == "__main__":
    run()
