# CPP-017 · Controlo de nível com histerese em reservatório industrial

Controlador de nível para reservatório pulmão com banda de histerese
seleccionável por perfil, válvula de descarte contra transbordo, detecção de
sensores inconsistentes, intertravamento entre válvulas e silenciamento do
aviso sonoro.

| Ficheiro | Perfil |
|---|---|
| [cpp-017-reservoir-hysteresis.cpp](cpp-017-reservoir-hysteresis.cpp) | MCU-agnostic, com HAL para GPIO e transmissor analógico de nível |
| [cpp-017-arduino-reservoir-hysteresis.cpp](cpp-017-arduino-reservoir-hysteresis.cpp) | Arduino Uno, com `INPUT_PULLUP`, `analogRead(A0)` e saídas digitais |

## Perfis de histerese e comportamento

| Perfil (`Mode_High_Capacity`) | Mínimo (`Low_Th`) | Alto (`High_Th`) | Máximo (`Max_Th`) | Forma da chamada |
|---|---|---|---|---|
| Padrão (`FALSE`) | `25 %` | `75 %` | `90 %` | Argumentos por defeito |
| Alta capacidade (`TRUE`) | `35 %` | `85 %` | `92 %` | Argumentos explícitos (`35U, 85U, 92U`) |

- **`Filling`:** abaixo de `Low_Th` abre `Inlet_Valve` e acende `Fill_Light`; na
  banda `[Low_Th, High_Th)` mantém o estado anterior de enchimento ou retenção.
- **`Holding`:** entre `High_Th` e `Max_Th` fecha as válvulas e acende
  `Level_OK_Light`.
- **`Discarding`:** com `Level_Percent >= Max_Th` ou `Sensor_Overflow = TRUE`,
  abre `Discard_Valve` (com intertravamento *break-before-make* em relação a
  `Inlet_Valve`), acende `Alarm_Light` e activa `Buzzer` até regressar a
  `<= High_Th` (e `!Sensor_Overflow`).
- **`FaultSensor`:** dispara imediatamente se `Sensor_High && !Sensor_Low`, se
  `Sensor_Overflow && (!Sensor_High || !Sensor_Low)` ou se `Level_Percent > 100`.
  Fecha ambas as válvulas e retém a falha até normalização dos sensores e
  nova pressão de `Reset_PB`.
- **`FaultEmergency`:** prioridade máxima quando `Emergency_Stop` (NF) abre;
  fecha ambas as válvulas e só sai com `Emergency_Stop` fechado e nova pressão
  de `Reset_PB`.
- **Silenciamento (`Silence_PB`):** desliga o `Buzzer` mantendo `Alarm_Light`
  enquanto durar a condição actual; qualquer nova entrada em `Discarding`,
  `FaultSensor` ou `FaultEmergency` reactiva o `Buzzer`.

## Cobertura C++

Funções dedicadas com retorno tipado (`Inputs`, `bool`, `TankState`, `Outputs`),
argumentos por defeito em `evaluate_hysteresis(...)` e sobrecarga de funções em
`check_sensors(bool, bool, bool)` vs `check_sensors(uint8_t, bool, bool, bool)`.

## Mapeamento de pinos

As entradas digitais usam `INPUT_PULLUP` ligadas ao GND (`LOW` = contacto
fechado). Em `Stop_PB` e `Emergency_Stop` (NF), `LOW` representa operação normal.
No Uno, `A0` mapeia `0..1000` contagens para `0..100 %` (`(raw + 5) / 10`);
leituras `> 1000` produzem `101 %` para exercitar a falha fora de escala.

| Sinal | HAL portátil | Arduino Uno | Interpretação |
|---|---|---|---|
| `Start_PB` | `0` | `D2` (`PD2`) | NA (`LOW` = premido) |
| `Stop_PB` | `1` | `D3` (`PD3`) | NF (`HIGH` = paragem) |
| `Emergency_Stop` | `2` | `D4` (`PD4`) | NF (`HIGH` = emergência) |
| `Reset_PB` | `3` | `D5` (`PD5`) | NA (`LOW` = premido) |
| `Silence_PB` | `4` | `D6` (`PD6`) | NA (`LOW` = premido) |
| `Mode_High_Capacity` | `5` | `D7` (`PD7`) | `LOW` = perfil `35 / 85 / 92 %` |
| `Sensor_Low` / `High` / `Overflow` | `6` / `7` / `8` | `D8` / `D9` / `D10` | Boias `>= 20 %`, `>= 75 %`, `>= 90 %` (`LOW` = submersa) |
| `Level_Percent` | HAL `read_level_percent()` | `A0` | `0..100 %` (`> 1000` contagens = fora de escala) |
| `Inlet_Valve` / `Discard_Valve` | `9` / `10` | `D11` / `D12` | Activas em `HIGH`, mutuamente exclusivas |
| `Fill_Light` / `Level_OK_Light` | `11` / `12` | `A1` / `A2` | Indicadores de enchimento e banda estável |
| `Alarm_Light` / `Buzzer` | `13` / `14` | `A3` / `A4` | Alarme visual e sonoro silenciável |

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

O [oráculo de host](../oracles/cpp-017.cc) valida ambas as sobrecargas de
`check_sensors`, `evaluate_hysteresis` com argumentos por defeito e explícitos,
a retenção na banda de histerese, o descarte por nível e boia, os três critérios
de sensor inconsistente, `Stop_PB`, `Emergency_Stop`, o intertravamento a cada
escrita GPIO e a reactivação do `Buzzer` em nova falha. O
[executor Uno](../oracles/check_uno.py) compila a variante Arduino em `gnu++11`
padrão e verifica em `simavr` os dois perfis de histerese, a purga, o
silenciamento, a falha por ADC fora de escala (`5000 mV`) e a emergência.

A validação via ASL e o round-trip no dendriForge ficam pendentes.
