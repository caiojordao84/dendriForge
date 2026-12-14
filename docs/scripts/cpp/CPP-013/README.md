# CPP-013 · Rega por relógio e temporizador

Sistema de rega de estufa baseado em calendário e temporizador, com quatro
zonas, limiares de segurança e prioridades de bloqueio estritas.

| Ficheiro | Perfil |
|---|---|
| [cpp-013-greenhouse-irrigation.cpp](cpp-013-greenhouse-irrigation.cpp) | MCU-agnostic, com HAL para calendário, sensores e saídas |
| [cpp-013-arduino-greenhouse-irrigation.cpp](cpp-013-arduino-greenhouse-irrigation.cpp) | Arduino Uno, com `digitalRead`/`digitalWrite` e calendário simulado |

## Cobertura léxica

| Recurso | Uso no código |
|---|---|
| **`for`** | Reset de todas as válvulas antes de avaliar prioridades |
| **`while`** | Determinação do slot de zona ativa com base no tempo decorrido |
| **`do..while`** | Verificação de segurança pré-execução (REPEAT..UNTIL do ST) |
| **`break`** | Aborto imediato da janela (P1 falha crítica, P2 cancelamento, P3a geada) |
| **`continue`** | Salto de zona individual (P3b chuva em zonas exteriores, P4 manutenção) |
| **Agrupamento de casos** | `switch` do perfil de calendário agrupa meses de inverno/primavera/verão/outono |
| **Calendário e wrap** | Wrap de meia-noite (23:59→00:00) e wrap de fim de mês (30/31 dias) |

## Prioridades de bloqueio (P1 > P2 > P3 > P4)

| Prioridade | Condição | Ação | Saída |
|---|---|---|---|
| P1 | Falha crítica (Emergency_Stop ou Tanque vazio) | `break` — aborta janela | `Alarm_Light=true`, `Blocked_Light=false` |
| P2 | Cancelamento do operador | `break` + `Blocked_Light=true` | `Blocked_Light=true` |
| P3a | Geada (temperatura < 2 °C) | `break` + `Blocked_Light=true` | `Blocked_Light=true` |
| P3b | Chuva (zonas exteriores 2 e 3) | `continue` — salta zona | `Blocked_Light=true` |
| P4 | Manutenção de zona individual | `continue` — salta zona | (sem luz adicional) |

## Comportamento da janela

- **Perfil por mês**: Inverno (12:00, 10 min/zona), Primavera (06:30, 20 min), Verão (23:40, 15 min com wrap de meia-noite), Outono (07:00, 15 min)
- **Wrap de meia-noite**: quando `End_Min_Raw > 1440`, a janela usa `||` (agora ≥ início OU agora < fim_wrap)
- **Wrap de fim de mês**: dia/mês do fim da janela avançam corretamente para meses de 30 e 31 dias
- **Slot de zona**: `while` avança `Slot_Index` enquanto `Remaining_Min >= Zone_Duration`

## Compilar e testar

Execute na raiz do repositório.

```sh
g++ -std=c++17 -pedantic-errors -Wall -Wextra -o /tmp/cpp-013 docs/scripts/cpp/oracles/cpp-013.cc
/tmp/cpp-013
mkdir -p /tmp/cpp-013-sketch && : > /tmp/cpp-013-sketch/cpp-013-sketch.ino && cp docs/scripts/cpp/CPP-013/cpp-013-arduino-*.cpp /tmp/cpp-013-sketch/
arduino-cli compile -b arduino:avr:uno /tmp/cpp-013-sketch
```

O oráculo de host executa 10 cenários de verificação:
fora da janela, avanço de zonas, wrap de meia-noite, wrap de fim de mês,
manutenção, chuva seletiva, geada, cancelamento, segurança crítica e
hierarquia combinada.

[Oráculo de host](../oracles/cpp-013.cc)

## Estado

Compilação nativa e para Uno passam. Validação via ASL e round-trip no
dendriForge ficam pendentes.
