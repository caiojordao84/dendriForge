# CPP-018 · Célula híbrida PLC–MCU por Modbus TCP

Supervisão de uma célula de embalamento farmacêutico onde o MCU actua como
Cliente Modbus TCP (`192.168.1.10:502`, `UNIT_ID = 1`) ligado a um PLC
Servidor, com gestão determinística de *Transaction ID*, detecção de perda
de ligação, modo seguro local e leitura obrigatória de sincronização após
reconexão.

| Ficheiro | Papel |
|---|---|
| [config.hpp](core/config.hpp) | Rede, limites de receita e temporizações (`namespace cell::config`) |
| [register_map.hpp](core/register_map.hpp) | Mapa de registos Modbus TCP e máscaras de bits (`namespace modbus::regs`) |
| [modbus_tcp.hpp](core/modbus_tcp.hpp) / [modbus_tcp.cpp](core/modbus_tcp.cpp) | Cabeçalho MBAP, `Transaction ID` e PDUs `0x03`/`0x10` (`namespace modbus::tcp`) |
| [cell_controller.hpp](core/cell_controller.hpp) / [cell_controller.cpp](core/cell_controller.cpp) | Máquina de estados de ligação e supervisão (`namespace cell::ctrl`) |
| [cpp-018-modbus-tcp-cell.cpp](cpp-018-modbus-tcp-cell.cpp) | Entrada MCU-agnostic com HAL para transporte TCP, GPIO e relógio |
| [cpp-018-arduino-modbus-tcp-cell.cpp](cpp-018-arduino-modbus-tcp-cell.cpp) | Entrada Arduino Uno sobre `Serial` (`9600 bps`, `8N1`) e GPIO (`D2`–`D4`, `D8`–`D11`) |

## Mapa de registos (*Holding Registers*)

| Endereço | Registo | Direção | Bits / Gama |
|---|---|---|---|
| `0x0000` | `REG_CMD_WORD` | MCU → PLC | Bit 0 `Run_Cmd`, Bit 1 `Reset_Fault`, Bit 2 `Heartbeat_Toggle` |
| `0x0001` | `REG_DOSE_SETPOINT` | MCU → PLC | Dosagem alvo em mg (`100..5000`) |
| `0x0002` | `REG_BATCH_TARGET` | MCU → PLC | Tamanho do lote (`1..1000`) |
| `0x0010` | `REG_STATUS_WORD` | PLC → MCU | Bit 0 `PLC_Running`, Bit 1 `Emergency_Active`, Bit 2 `Batch_Done`, Bit 3 `PLC_Fault` |
| `0x0011` | `REG_ACTUAL_DOSE` | PLC → MCU | Última dosagem medida pelo PLC (mg) |
| `0x0012` | `REG_BOTTLE_COUNT` | PLC → MCU | Contador actual de frascos no lote |
| `0x0013` | `REG_PLC_HEARTBEAT` | PLC → MCU | Contador incremental do PLC |

## Protocolo, `Transaction ID` e reconexão

- **MBAP e `Transaction ID`:** cada pedido incrementa `tx_id` com *wrap*
  `65535 -> 1` (evitando `0`). As respostas exigem `Protocol ID == 0x0000`,
  `Unit ID == 1` e `Transaction ID` igual ao pedido pendente. Respostas com
  outro `Transaction ID` são descartadas e incrementam `stale_frames`.
- **Perda de ligação (`LinkState::Disconnected`):** dispara se a resposta
  exceder `RESPONSE_TIMEOUT_MS` (`1000 ms`) ou após `MAX_CONSECUTIVE_FAILS`
  (`3`) falhas consecutivas de envio/recepção/excepção. Em `Disconnected`, o
  controlador limpa a telemetria, activa `Link_Loss_Alarm = true` e bloqueia
  novos comandos de receita.
- **Reconexão e sincronização (`Syncing -> Online`):** após aguardar
  `RECONNECT_INTERVAL_MS` (`2000 ms`) sem bloquear, o controlador restabelece
  a ligação e executa primeiro uma leitura `0x03` (`0x0010..0x0013`) antes de
  voltar a enviar escritas `0x10`. Se `Emergency_Active` estiver activo no PLC,
  `Run_Cmd` é inibido na escrita.

## Cobertura C++

*Namespaces* aninhados C++17 (`cell::config`, `modbus::regs`, `modbus::tcp`,
`cell::ctrl`, `cell::app`), qualificação explícita com `::`, declarações
`using` selectivas apenas dentro das implementações `.cpp`/funções (zero
`using namespace` em `.hpp`), *include guards* (`#ifndef`/`#define`/`#endif`)
e separação entre cabeçalhos `.hpp` e unidades `.cpp`.

## Mapeamento de pinos

| Sinal | HAL portátil | Arduino Uno | Interpretação |
|---|---|---|---|
| Transporte MBAP+PDU | HAL TCP | `D0` / `D1` (`Serial`) | `9600 bps`, `8N1` |
| `Link_Carrier` | `0` | `D2` (`PD2`) | `INPUT_PULLUP` (`LOW` = portadora ligada) |
| `Run_Switch` | `1` | `D3` (`PD3`) | `INPUT_PULLUP` (`LOW` = marcha pedida) |
| `Reset_PB` | `2` | `D4` (`PD4`) | `INPUT_PULLUP` (`LOW` = pedido de reset) |
| `Cell_Run_Light` | `3` | `D8` (`PB0`) | Activo em `HIGH` com `Online` e `PLC_Running` |
| `Link_Loss_Alarm` | `4` | `D9` (`PB1`) | Activo em `HIGH` fora de `Online` |
| `Sync_OK_Light` | `5` | `D10` (`PB2`) | Activo em `HIGH` após leitura de sincronização (`Online`) |
| `PLC_Fault_Light` | `6` | `D11` (`PB3`) | Activo em `HIGH` com `Emergency_Active` ou `PLC_Fault` |

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

O [oráculo de host](../oracles/cpp-018.cc) valida o *wrap* de `Transaction ID`,
a construção e validação MBAP+PDU (`0x03`/`0x10`/excepções/`stale`), a
sequência `Disconnected -> Syncing -> Online`, o descarte de tramas atrasadas,
o *timeout* de `1000 ms` com *rollover*, as 3 falhas consecutivas e a
reconexão após `2000 ms`. O [executor Uno](../oracles/check_uno.py) compila os
módulos em `-std=gnu++17` e valida em `simavr` a sincronização inicial, o
descarte do `TxID = 99`, a escrita `0x10` pós-sincronização, a perda por
*timeout* e a nova leitura de sincronização após reconexão.

A validação via ASL e o round-trip no dendriForge ficam pendentes.
