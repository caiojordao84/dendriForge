# MPY-016 · Interface Modbus RTU de Variador de Velocidade (VFD) sobre UART

| Ficheiro | Perfil |
|---|---|
| [modbus_vfd_core.py](modbus_vfd_core.py) | MCU-agnostic. Escravo Modbus RTU (`SLAVE_ID = 0x01`), *buffers* pré-alocados `bytearray(64)`, fatias zero-copy em `memoryview`, CRC-16/MODBUS (`0xA001`), exceções `0x01`/`0x02`/`0x03`, *timeout* de trama (`10 ms`) e *watchdog* (`5000 ms`) |
| [mpy-016-vfd-modbus-rtu.py](mpy-016-vfd-modbus-rtu.py) | Adaptador de placa (`UART0` `9600 8N1`, `TX = GP0`, `RX = GP1`) com leitura não bloqueante `uart.any()`/`uart.readinto()` e envio `uart.write(memoryview)` |

## Registos, CRC-16 e *watchdog*

- **Mapa de *Holding Registers* (`0x0000..0x0003`):** `CONTROL_WORD` (`0=STOP`, `1=RUN`, `2=FAULT_RESET`), `FREQ_REF` (`0..500` décimos de Hz), `STATUS_WORD` (`RUNNING` / `COMM_WATCHDOG_FAULT`, *read-only*) e `ACTUAL_FREQ` (*read-only*).
- **Zero-copy e *endianness*:** `rx_buf`/`tx_buf` são pré-alocados em `bytearray(64)`; dados e endereços são codificados em **Big-Endian** (`<< 8`, `>> 8`, `& 0xFF`), e o CRC-16 é anexado em **Little-Endian** (`[CRC_Lo, CRC_Hi]`) usando fatias `memoryview`.
- **Silêncio e segurança:** tramas `< 4` bytes, com `SLAVE_ID != 0x01`, erro de CRC-16 ou *overflow* de linha RS-485 produzem silêncio absoluto sem reiniciar o *watchdog*. Após `WATCHDOG_TIMEOUT_MS = 5000` sem tramas válidas, o variador pára e ativa `COMM_WATCHDOG_FAULT = 0x0002` até `FAULT_RESET`.
- Pedidos `0x03` e `0x06` de comprimento incorreto também deixam o watchdog intacto. A UART usa `timeout=0` e `timeout_char=0`. Se aceitar parte de uma resposta, o adaptador retoma o envio na chamada seguinte enquanto continua a verificar o watchdog.

## Verificação

O oráculo verifica os bytes de resposta a `0x03` e `0x06`, as exceções e os pedidos descartados, o intervalo de silêncio de `10 ms`, a retoma de escritas parciais e a integridade dos buffers. Testa ainda o watchdog de `5000 ms` através do rollover e a reposição do variador. [Oráculo de host](../oracles/mpy-016.py) · [Procedimento do banco](../README.md#execução-dos-casos)

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
