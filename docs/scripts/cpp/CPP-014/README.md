# CPP-014 · Desk companion com animação e estados

Companheiro de mesa que cicla entre animações idle, happy e sleep, responde a
um botão e entra em sleep após um timeout de inatividade. Exercita arrays
1D/2D, range-for, inicialização por listas e índices.

| Ficheiro | Perfil |
|---|---|
| [cpp-014-desk-companion.cpp](cpp-014-desk-companion.cpp) | MCU-agnostic, com HAL para GPIO, relógio e consola |
| [cpp-014-arduino-desk-companion.cpp](cpp-014-arduino-desk-companion.cpp) | Arduino Uno, com `Serial`, `digitalRead` e `millis` |

## Cobertura léxica

| Recurso | Uso no código |
|---------|---------------|
| **Arrays 1D/2D** | `Frame = char[ROWS][COLS]` (2D); `ANIM_IDLE[FRAMES_PER_ANIM]` é um array 1D de frames 2D |
| **Range-for** | `for (const auto& row : frame)` e `for (char pixel : row)` no rendering |
| **Inicialização por listas** | `constexpr Frame ANIM_IDLE[...] = { { { ... } }, { { ... } } }` para cada animação |
| **Índices** | `comp.frame_index` avança ciclicamente com `% FRAMES_PER_ANIM`; `ANIM_IDLE[comp.frame_index]` seleciona o frame |
| **`switch` com `default`** | Seleciona a animação pelo estado; `default` volta para Idle |

## Comportamento

| Estado | Condição de entrada | Animação | Saída |
|--------|---------------------|----------|-------|
| **Idle** | Inicial, ou após HAPPY_TICKS no Happy | `ANIM_IDLE` (olhos piscando) | Quadro idle + "State: IDLE" |
| **Happy** | Botão pressionado (borda de subida) | `ANIM_HAPPY` (olhos sorridentes) | Quadro happy + "State: HAPPY" |
| **Sleep** | `SLEEP_TIMEOUT` ticks sem interação | `ANIM_SLEEP` (zzz) | Quadro sleep + "State: SLEEP" |

- **Botão**: ligado ao GND com `INPUT_PULLUP`; lê **LOW** quando pressionado.
- **Borda de subida**: um botão segurado conta como um único evento Happy.
- **Animação**: `frame_index` avança a cada `FRAME_PERIOD_MS` (500 ms), ciclando entre os 2 frames de cada animação.
- **Timeout**: após `SLEEP_TIMEOUT` (4) períodos sem botão, entra em Sleep.

## Compilar e testar

Execute na raiz do repositório.

```sh
g++ -std=c++17 -pedantic-errors -Wall -Wextra -o /tmp/cpp-014 docs/scripts/cpp/oracles/cpp-014.cc
/tmp/cpp-014
mkdir -p /tmp/cpp-014-sketch && : > /tmp/cpp-014-sketch/cpp-014-sketch.ino && cp docs/scripts/cpp/CPP-014/cpp-014-arduino-*.cpp /tmp/cpp-014-sketch/
arduino-cli compile -b arduino:avr:uno /tmp/cpp-014-sketch
```

O oráculo de host verifica: estado inicial Idle, transição para Happy ao
pressionar o botão, volta para Idle após HAPPY_TICKS, entrada em Sleep após
SLEEP_TIMEOUT ticks de inatividade, retorno para Happy a partir do Sleep, e
que os frames de animação são renderizados com bordas corretas.

[Oráculo de host](../oracles/cpp-014.cc)

## Estado

Compilação nativa e para Uno passam. Validação via ASL e round-trip no
dendriForge ficam pendentes.
