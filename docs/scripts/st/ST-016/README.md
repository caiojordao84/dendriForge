# ST-016 · Variador de velocidade (VFD) por Modbus RTU

O `board_id` é `vfd_modbus`. O controlador implementa um escravo **Modbus RTU** (`Slave ID = 0x01`, `9600 bps`, `8N1` sobre RS-485 simulado byte a byte) para um variador de velocidade industrial, com cálculo bit-a-bit de **CRC-16/MODBUS** (`0xFFFF`, polinómio `0xA001`), silêncio de fim de trama (*T3.5* = `10 ms`), retoma de escrita parcial no FIFO UART de saída, contacto físico de emergência normalmente fechado (`EmergencyOk`) e *watchdog* de comunicação (`5000 ms`).

## Mapa de registos (*Holding Registers*)

| Endereço | Registo (`WORD`) | Acesso | Gama / Comportamento |
|---|---|---|---|
| `0x0000` | `ControlWord` | R/W | `0` = parar; `1` = arrancar (ignorado se `EmergencyOk = FALSE` ou falha *watchdog*); `2` = `FAULT_RESET` |
| `0x0001` | `FreqSetpoint` | R/W | Referência em décimos de Hz (`0..500`, i.e., `0.0..50.0 Hz`) |
| `0x0002` | `ActualFreq` | R | Frequência real (`FreqSetpoint` em marcha, `0` parado) |
| `0x0003` | `MotorTemp` | R | Temperatura em décimos de °C (`355 + ActualFreq / 10`) |
| `0x0004` | `FaultStatus` | R | `0` = OK; `1` = emergência (`NOT EmergencyOk`); `2` = *timeout* de comunicação |

## Protocolo, segurança e continuidade

- **Funções suportadas e exceções:** `0x03` (*Read Holding Registers*, `1..5` registos em `0x0000..0x0004`) e `0x06` (*Write Single Register* em `0x0000..0x0001`). Funções desconhecidas devolvem exceção `0x01`; endereços inválidos ou escrita em registos só de leitura devolvem `0x02`; valores fora de gama (`FreqSetpoint > 500`, `ControlWord > 2`, `Qty = 0` ou comprimento `<> 8`) devolvem `0x03`.
- **Silêncio RS-485 e *watchdog*:** tramas com menos de `4` bytes após `10 ms`, *overflow* (`>= 16` bytes), outro `Slave ID` ou **CRC-16 inválido** são descartadas sem resposta e não reiniciam o *watchdog* (`CrcErrLight` ativa apenas quando um pedido destinado a `0x01` falha o CRC).
- **Retoma de escrita parcial (`TxBudget`):** o FIFO de transmissão emite no máximo `TxBudget` bytes por varrimento (`TxChunkStart`, `TxChunkLen`, `TxPending`), continuando a vigiar emergência e *watchdog* durante a transferência.
- Compara com [CPP-016](../../cpp/CPP-016/README.md) (mapa `0x0000..0x0004`, `Emergency_Stop`, `Motor_Temp`, luzes de estado e *watchdog*) e [MPY-016](../../micropython/MPY-016/README.md) (`FAULT_RESET = 2`, silêncio absoluto em erro de trama/CRC e retoma de escritas parciais).

## I/O lógico e traço

| Entrada em `VAR_GLOBAL` | Tipo | Saída em `VAR_GLOBAL` | Tipo |
|---|---|---|---|
| `Now` | `TIME` | `ControlWord`, `FreqSetpoint`, `ActualFreq`, `MotorTemp`, `FaultStatus` | `WORD` |
| `EmergencyOk` | `BOOL` | `MotorRunLight`, `CommOkLight`, `CrcErrLight`, `TimeoutLight` | `BOOL` |
| `RxByteValid`, `RxByte` | `BOOL`, `BYTE` | `TxFrameLen`, `TxChunkStart`, `TxChunkLen`, `TxPending` | `DINT` |
| `TxBudget` | `DINT` | `TxBuf` (`ARRAY[0..15] OF BYTE`) | `ARRAY` |

O [traço de referência](trace.csv) contém `239` varrimentos em `6` cenários (`write_run_read_telemetry`, `silence_errors`, `modbus_exceptions`, `partial_tx_resume`, `emergency_stop`, `watchdog_and_reset`).

## Vistas e verificação

| Vista | Artefacto | Verificação |
|---|---|---|
| ST | [vfd-modbus.st](st/vfd-modbus.st), [declarações](st/vfd-modbus.decl.st.inc), [corpo](st/vfd-modbus.body.st.inc) | Roundtrip, RuSTy nativo (`239` varrimentos) e `BoardVm` |
| LD | [vfd-modbus.ladder](ld/vfd-modbus.ladder) e [vfd-modbus.xml](ld/vfd-modbus.xml) | `22` rungs nativos em `NETWORK OB_MAIN` (emergência, *watchdog*, intertravamento, lâmpadas e FIFO TX), PLCopen TC6 `<LD>`, roundtrip e projeção `LD → ST` |
| FBD | [vfd-modbus.xml](fbd/vfd-modbus.xml) | PLCopen TC6 (`tc6_xml_v201.xsd`) e execução da rede (`239` varrimentos) |
| SFC | [vfd-modbus.sfc](sfc/vfd-modbus.sfc) | `SFC_CHART OB_MAIN` (`Standby`, `Running`, `Faulted`), roundtrip e `BoardVm` |
| CFC | [vfd-modbus.drawio](cfc/vfd-modbus.drawio) | Diagrama editável e ordem de execução |
| GRAFCET | [vfd-modbus.drawio](grafcet/vfd-modbus.drawio) | Situações estáveis e transições de marcha/falha |

```sh
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_016.py --compose
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_016.py --tc6-schema /tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd
```
