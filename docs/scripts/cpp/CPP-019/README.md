# CPP-019 · Elevador industrial de carga com intertravamento de porta

Controlador de elevador de carga de 6 pisos (`Piso 0` a `Piso 5`) com buffer
FIFO real de chamadas, acesso restrito ao `Piso 0` por dupla chave na cabina,
intertravamento estrito de porta/trinco/travão, reabertura imediata por
obstrução, alarme de abertura forçada e travagem *fail-safe* por falha de rede.

| Ficheiro | Perfil |
|---|---|
| [cpp-019-elevator-interlock.cpp](cpp-019-elevator-interlock.cpp) | MCU-agnostic, com HAL para entradas, GPIO e relógio |
| [cpp-019-arduino-elevator-interlock.cpp](cpp-019-arduino-elevator-interlock.cpp) | Arduino Uno, com entradas de segurança/porta físicas (`D2`–`D7`, `A0`, `A4`), 9 saídas (`D8`–`D13`, `A1`–`A3`) e painel/poço via `Serial` (`9600 bps`) |

## Arquitectura C++ e regras de segurança

- **Hierarquia e despacho polimórfico:** interface abstracta
  `IElevatorController` (métodos virtuais puros `= 0`), classe concreta
  `IndustrialElevator final : public IElevatorController` com estado `private`
  e construtor que inicializa a cabina no `Piso 5` (nível principal), fila
  vazia e travão aplicado (`Safety_Brake = true`), além de `override` e `final`
  nos métodos críticos de segurança (`compute_outputs`, `apply_outputs`).
- **Fila FIFO (`CallQueue`):** buffer circular de capacidade `8` armazenando
  números de piso (`int8_t`). Pedidos fora de `[0..5]` são rejeitados com
  `InvalidFloor` e ligam `Fault_Light`; duplicados na fila ou iguais ao piso
  actual parado são ignorados.
- **Acesso restrito ao `Piso 0`:** só entra na fila e só arranca quando
  `Call_From_Cabin && Cabin_Key_1 && Cabin_Key_2`. A retirada de uma chave
  antes de o movimento começar cancela o destino para o `Piso 0`.
- **Intertravamento e falhas:**
  - `Motor_Up` e `Motor_Down` exigem `Door_Closed && Door_Locked && !Door_Obstruction && !Safety_Brake && Mains_Power_OK && Emergency_Stop` e exclusão mútua (*break-before-make*).
  - `Door_Obstruction` durante `DoorClosing` interrompe o fecho e reabre a porta (`DoorOpening`).
  - Abertura/destrancamento sem comando de porta activo dispara `Forced_Door_Alarm`, aplica `Safety_Brake` e entra em `Fault` até fechar/trancar e premir `Reset_PB`.
  - `Mains_Power_OK = false` corta tração e comandos de porta, aplica `Safety_Brake`, liga `Power_Fail_Light` e retém `PowerLoss` até `Reset_PB` mesmo após o retorno da rede.

## Mapeamento de pinos e protocolo Serial (Uno)

| Sinal | HAL portátil | Arduino Uno | Interpretação |
|---|---|---|---|
| `Emergency_Stop` / `Mains_Power_OK` | HAL `read_inputs()` | `D2` / `D3` | NF com `INPUT_PULLUP` (`LOW` = OK) |
| `Reset_PB` / `Floor_Aligned` | HAL `read_inputs()` | `D4` / `A4` | `INPUT_PULLUP` (`LOW` = activo) |
| `Door_Closed` / `Locked` / `Open` / `Obstruct` | HAL `read_inputs()` | `D5` / `D6` / `D7` / `A0` | `INPUT_PULLUP` (`LOW` = activo) |
| Painel de chamadas e piso actual | HAL `read_inputs()` | `Serial` (`9600`, `8N1`) | `0xF0..0xF5` piso; `0xA0..0xA3` chaves; `0xC0..0xC7` + `int8_t` chamada |
| `Motor_Up` / `Motor_Down` / `Safety_Brake` | `0` / `1` / `2` | `D8` / `D9` / `D10` | Activos em `HIGH` (`Safety_Brake = HIGH` travado) |
| `Door_Open_Cmd` / `Close_Cmd` / `Lock_Cmd` | `3` / `4` / `5` | `D11` / `D12` / `D13` | Activos em `HIGH` |
| `Forced_Door_Alarm` / `Power_Fail_Light` / `Fault_Light` | `6` / `7` / `8` | `A1` / `A2` / `A3` | Indicadores e alarme activos em `HIGH` |

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

O [oráculo de host](../oracles/cpp-019.cc) testa o construtor no `Piso 5`, o
buffer FIFO `CallQueue` (incluindo rejeição de `-2`, `6`, `99`, duplicados e
capacidade `8`), o acesso restrito ao `Piso 0` e cancelamento por retirada de
chave, o ciclo de porta com obstrução e *rollover* de 32 bits, a abertura
forçada, a falha de energia e a paragem de emergência, validando os invariantes
de tração a cada escrita GPIO. O [executor Uno](../oracles/check_uno.py)
compila a variante Arduino em `gnu++11` padrão e verifica o mesmo conjunto de
cenários e invariantes em `simavr`.

A validação via ASL e o round-trip no dendriForge ficam pendentes.
