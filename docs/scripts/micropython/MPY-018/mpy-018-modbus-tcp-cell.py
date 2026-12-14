# MPY-018: Board adapter for a hybrid PLC-MCU cell over Modbus TCP.
# Bind the portable client to a TCP transport and the MicroPython clock.

from micropython import const
import time

from modbus_cell.sync_client import HybridCellClient as CellClient
from modbus_cell.transport import TcpSocketTransport as TcpTransport

MODBUS_PORT = const(502)
UNIT_ID = const(1)

_runtime = {
    "client": None,
}


def get_client():
    return _runtime["client"]


def setup(
    host: str = "192.168.1.10",
    port: int = MODBUS_PORT,
    unit_id: int = UNIT_ID,
    transport=None,
) -> None:
    """Configure the Modbus client with the selected transport."""
    tx = transport if (transport is not None) else TcpTransport(host, port)
    _runtime["client"] = CellClient(tx, unit_id=unit_id, now_ms=time.ticks_ms())


def loop() -> str:
    """Advance Modbus synchronization by one poll."""
    client = _runtime["client"]
    if client is None:
        return "DISCONNECTED"
    return client.step(time.ticks_ms(), time.ticks_diff)
