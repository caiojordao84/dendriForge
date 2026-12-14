# CPP-004 · Temporizadores cíclicos e de hardware

Base de tempo de 1 ms por interrupção de temporizador de hardware combinada com
blocos funcionais IEC 61131-3 (`TON`, `TOF`, `TP`), detecção de *overrun* na
ISR e leitura atómica do relógio.

| Ficheiro | Perfil |
|---|---|
| [cpp-004-cyclic-hardware-timers.cpp](cpp-004-cyclic-hardware-timers.cpp) | MCU-agnostic, com HAL para timer, secção crítica e GPIO |
| [cpp-004-arduino-cyclic-hardware-timers.cpp](cpp-004-arduino-cyclic-hardware-timers.cpp) | Arduino Uno (AVR Timer1 CTC + `ATOMIC_BLOCK`) com fallback para não-AVR |

## Parâmetros e mapeamento de pinos

- **Base de tempo:** `SYS_CLK_HZ = 16'000'000UL`, `TIMER_PRESCALER = 64UL`,
  `TICK_FREQ_HZ = 1000UL` (`TIMER_RELOAD_VAL = 249`).
- **Presets dos temporizadores:** `PT_TON_MS = 300 ms`, `PT_TOF_MS = 400 ms`,
  `PT_TP_MS = 250 ms`.
- **Pinos:** entrada `PIN_IN_CMD = D4` (activa em nível baixo no Uno com
  `INPUT_PULLUP`); saídas `PIN_OUT_TON = D10`, `PIN_OUT_TOF = D11`,
  `PIN_OUT_TP = D12`.

## Cobertura léxica

Expressões aritméticas com precedência explícita, conversões de unidades,
variáveis `volatile` partilhadas com `ISR(TIMER1_COMPA_vect)`, `extern "C"`,
leitura atómica com restauro de interrupções e `struct` com métodos (`TON`,
`TOF`, `TP`).

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

O [oráculo de host](../oracles/cpp-004.cc) verifica *ticks* agrupados, limites
de `ET` e `Q`, retenção de `PT` no `TON`, limpeza de `ET` na expiração do `TP`,
cancelamento e *wraparound* de 32 bits. O [executor Uno](../oracles/check_uno.py)
confirma as janelas de saída em `D10` (`320–520 ms`), `D11` (`20–920 ms`) e
`D12` (`20–270 ms`) em `simavr`.

A importação para ASL no dendriForge falha no parser C++ com `ERR_TOML_SYNTAX`
(tipo qualificado `plc::TON` na variante portátil e lista de inicialização de
`g_ton` na variante Arduino). [Resultados da importação](../resultados-4.2.md)
