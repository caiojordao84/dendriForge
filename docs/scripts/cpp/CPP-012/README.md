# CPP-012 · Tapete rolante com contagem de peças

Sistema de esteira rolante com contagem de peças por sensores fotoelétricos, máquina
de estados com limiar de lote e paragem segura.

| Ficheiro | Perfil |
|---|---|
| [cpp-012-conveyor-belt.cpp](cpp-012-conveyor-belt.cpp) | MCU-agnostic, com HAL para GPIO e relógio |
| [cpp-012-arduino-conveyor-belt.cpp](cpp-012-arduino-conveyor-belt.cpp) | Arduino Uno, com `digitalRead` / `digitalWrite` / `millis` |

## Cobertura léxica

| Recurso | Uso no código |
|---|---|
| **`if`** | Transições de estado e deteção de falha |
| **`switch` / `case`** | Máquina de estados (Idle, Running, BatchFull, Fault) e controlo de saídas |
| **`default`** | Fallback seguro para estados inesperados |
| **`break`** | Saída de cada caso do switch |
| **Agrupamento de casos** | `case State::Idle: case State::Fault:` partilha as mesmas saídas |
| **Borda (rising edge)** | `rising_edge()` deteta uma transição por pulso, mesmo prolongado |
| **Agrupamento de saídas** | Estados Idle e Fault desligam ambos os motores |

## Comportamento

- **Idle**: aguarda Start pressionado + Stop não pressionado + Emergency OK.
  - Se o lote estiver cheio (`>= STORAGE_MAX`), vai para `BatchFull`.
  - Caso contrário, vai para `Running`.
- **Running**: conta peças na borda de subida do sensor de entrada
  (máx. `STORAGE_MAX`), decrementa na saída. Para ao atingir o lote ou
  quando Stop é pressionado.
- **BatchFull**: motor 1 parado; apenas a saída conta peças. Retorna a
  `Running` quando o lote deixa de estar cheio ou a `Idle` via Stop.
- **Fault**: Emergency Stop acionado. Requer Emergency liberado + Reset para
  voltar a `Idle`.
- **default**: qualquer estado inesperado vai para `Fault`.

### Nota de montagem elétrica

Todos os inputs são lidos com `INPUT_PULLUP` e ligados ao GND:
um input afirmado lê **LOW**. `Stop_PB` e `Emergency_Stop` são
normalmente-fechados (NF), lêem **LOW** no estado seguro.

| Sinal | Tipo | Repouso (não ativado) | Ativado |
|-------|------|----------------------|---------|
| Sensores, Start, Reset | NA | HIGH | LOW |
| Stop, Emergency | NF | LOW | HIGH |

## Saídas

| Estado | Motor 1 | Motor 2 | Verde | Vermelho | Alarme |
|--------|---------|---------|-------|----------|--------|
| Idle | OFF | OFF | OFF | ON | OFF |
| Running | ON | se não vazio | ON | OFF | OFF |
| BatchFull | OFF | se não vazio | ON | OFF | ON |
| Fault | OFF | OFF | OFF | ON | ON |

## Compilar e testar

Execute na raiz do repositório.

```sh
g++ -std=c++17 -pedantic-errors -Wall -Wextra -o /tmp/cpp-012 docs/scripts/cpp/oracles/cpp-012.cc
/tmp/cpp-012
mkdir -p /tmp/cpp-012-sketch && : > /tmp/cpp-012-sketch/cpp-012-sketch.ino && cp docs/scripts/cpp/CPP-012/cpp-012-arduino-*.cpp /tmp/cpp-012-sketch/
arduino-cli compile -b arduino:avr:uno /tmp/cpp-012-sketch
```

O oráculo de host verifica estado inicial, transição Idle→Running, uma
contagem por borda (mesmo com pulso prolongado), decremento na saída,
limiar de lote (15), BatchFull, parada por Stop, Emergency Stop→Fault e
reset de falha.

[Oráculo de host](../oracles/cpp-012.cc)

## Estado

Compilação nativa e para Uno passam. Validação via ASL e round-trip no
dendriForge ficam pendentes.
