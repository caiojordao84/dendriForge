# CPP-016 · Variador de frequência (VFD) com Modbus RTU sobre UART

Escravo Modbus RTU (`Slave ID = 0x01`) para comando e telemetria de um
variador de frequência sobre UART (`9600 bps`, `8N1`), com paragem de
emergência física normalmente fechada, validação de CRC-16, silêncio de fim de
trama e *watchdog* do Mestre.

| Ficheiro | Perfil |
|---|---|
| [cpp-016-modbus-rtu-vfd.cpp](cpp-016-modbus-rtu-vfd.cpp) | MCU-agnostic, com HAL para UART, GPIO e relógio |
| [cpp-016-arduino-modbus-rtu-vfd.cpp](cpp-016-arduino-modbus-rtu-vfd.cpp) | Arduino Uno, com `Serial` (`9600`, `8N1`), `digitalRead`/`digitalWrite` e `millis` |

## Mapa de registos (*Holding Registers*)

| Endereço | Registo | Acesso | Descrição e gama |
|---|---|---|---|
| `0x0000` | `Control_Word` | R/W | `0` = parar; `1` = arrancar (ignorado se `Emergency_Stop` estiver aberto) |
| `0x0001` | `Freq_Setpoint` | R/W | Referência em décimos de Hz (`0` a `500`, isto é, `0.0` a `50.0 Hz`) |
| `0x0002` | `Actual_Freq` | R | Frequência actual em décimos de Hz (`Freq_Setpoint` em marcha, `0` parado) |
| `0x0003` | `Motor_Temp` | R | Temperatura em décimos de °C (`355 + Actual_Freq / 10`) |
| `0x0004` | `Fault_Status` | R | `0` = OK; `1` = emergência activa; `2` = *timeout* de comunicação |

## Protocolo, temporização e segurança

- **Funções suportadas:** `0x03` (*Read Holding Registers*) e `0x06` (*Write Single Register*).
  Palavras de 16 bits em **Big-Endian** e **CRC-16 Modbus** (`0xFFFF`, polinómio
  `0xA001`) em **Little-Endian** (`CRCLo`, `CRCHi`).
- **Descarte sem resposta:** tramas destinadas a outro `Slave ID`, com menos de
  4 bytes após o silêncio de fim de trama ou com CRC inválido são descartadas
  sem resposta; erro de CRC para `0x01` activa `CRC_Err_Light` até à próxima
  trama válida.
- **Exceções (`Func | 0x80`):** `0x01` (*Illegal Function*), `0x02` (*Illegal Data Address*,
  incluindo escrita em registos só de leitura) e `0x03` (*Illegal Data Value*,
  incluindo `Freq_Setpoint > 500`, `Control_Word > 1`, `qty = 0` ou comprimento inválido).
- **Temporização:** *T3.5* / silêncio de fim de trama de `10 ms`; pulso de
  `Comm_OK_Light` de `100 ms`; *watchdog* de `5000 ms` enquanto o motor está em
  marcha (`Control_Word = 1` e emergência fechada), parando o motor e activando
  `Timeout_Light` e `Fault_Status = 2`.
- **Emergência (`Emergency_Stop`):** contacto normalmente fechado (NF) ligado ao
  GND com `INPUT_PULLUP` (`LOW` = operação normal). Ao abrir, pára o motor de
  imediato, fixa `Fault_Status = 1` e impede o arranque por Modbus até o contacto
  voltar a fechar.

## Cobertura C++

*Tagged union* (`FrameKind` + `union FrameData` em `ModbusFrame`) com leitura
estrita do membro activo, deslocamentos `<<`/`>>` e máscara `& 0xFFU` na
codificação de palavras e no cálculo bit a bit do CRC-16, `enum class` e
temporização não bloqueante por subtração em `uint32_t`.

## Mapeamento de pinos

| Sinal | HAL portátil | Arduino Uno | Interpretação |
|---|---|---|---|
| UART RX / TX | HAL UART | `D0` / `D1` (`Serial`) | `9600 bps`, `8N1` |
| `Emergency_Stop` | `0` | `D2` (`PD2`) | NF com `INPUT_PULLUP` (`LOW` = normal, `HIGH` = emergência) |
| `Motor_Run_Light` | `1` | `D8` (`PB0`) | Activo em `HIGH` com motor em marcha |
| `Comm_OK_Light` | `2` | `D9` (`PB1`) | Pulso de `100 ms` a cada trama válida para `0x01` |
| `CRC_Err_Light` | `3` | `D10` (`PB2`) | Activo em `HIGH` após falha de CRC até nova trama válida |
| `Timeout_Light` | `4` | `D11` (`PB3`) | Activo em `HIGH` após *watchdog* de `5000 ms` |

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

O [oráculo de host](../oracles/cpp-016.cc) valida a *tagged union*, leituras `0x03`,
escritas `0x06`, descarte de outros IDs, erros de CRC, tramas curtas e *overflow*,
silêncio de `10 ms` com *rollover* de 32 bits, todas as exceções `0x01`/`0x02`/`0x03`,
`Emergency_Stop` e o *watchdog* de `5000 ms`. O
[executor Uno](../oracles/check_uno.py) compila a variante Arduino em `gnu++11`
padrão e valida em `simavr` as tramas UART (`0x03`, `0x06`, exceções e erro de CRC),
a paragem de emergência em `D2` e o *watchdog* em `D8`–`D11`.

A validação via ASL e o round-trip no dendriForge ficam pendentes.
