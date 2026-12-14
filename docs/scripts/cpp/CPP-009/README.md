# CPP-009 · LCD I²C de instrumentação

Modelo de display LCD 2×16 via I²C (HD44780-compatível) com alinhamento de
texto, truncagem e sequências de escrita de comando/dado.

| Ficheiro | Perfil |
|---|---|
| [cpp-009-lcd-i2c-instrumentation.cpp](cpp-009-lcd-i2c-instrumentation.cpp) | MCU-agnostic, com I²C e relógio fornecidos pelo HAL |
| [cpp-009-arduino-lcd-i2c-instrumentation.cpp](cpp-009-arduino-lcd-i2c-instrumentation.cpp) | Arduino Uno, com a biblioteca `Wire` e `millis` |

## Cobertura léxica

- **Operador condicional (ternário)** `?:` — seleção do rótulo de cabeçalho
  e da coluna base de alinhamento (`esquerda / centro / direita`).
- **Operador vírgula** `,` — sequenciamento de múltiplas escritas no mesmo
  ciclo e avanço de cursor com quebra de linha.
- **Argumentos de função** — ponteiros de string, comprimentos, enum de
  alinhamento, endereço I²C, byte de registo.
- **Strings e escapes** — literais `"VOLTAGE  mV"`, `"CURRENT  mA"`,
  `"CH1="`, `"CH2="`, preenchimento com espaços.
- **Alinhamento e truncagem** — `fit_text` limita a escrita à largura da
  linha; `align_column` calcula a coluna inicial conforme o modo.

## Protocolo I²C

Cada transação envia dois bytes: `[rs | backlight, dado]`, onde `rs=0` é
comando e `rs=1` é dados. O endereço do display é `0x27`.

| Byte | Significado |
|---|---|
| 0 | `RS | backlight` (0x00 = comando, 0x01 = dado, 0x08 = backlight) |
| 1 | Código de comando ou caractere ASCII |

Comandos usados: `0x28` (function set), `0x0C` (display on), `0x01` (clear),
`0x06` (entry mode).

## Comportamento de demonstração

O ecrã alterna a cada segundo entre "VOLTAGE  mV" e "CURRENT  mA" na
linha 0, e escreve `CH1=   1234  CH2=   5678` alinhado à direita na linha 1.
O cursor avança com o operador vírgula e faz wrap da linha 0 para a 1
quando a largura de 16 colunas é esgotada.

## Compilar e testar

Execute na raiz do repositório.

```sh
g++ -std=c++17 -pedantic-errors -Wall -Wextra -o /tmp/cpp-009 docs/scripts/cpp/oracles/cpp-009.cc
/tmp/cpp-009
mkdir -p /tmp/cpp-009-sketch && : > /tmp/cpp-009-sketch/cpp-009-sketch.ino && cp docs/scripts/cpp/CPP-009/cpp-009-arduino-*.cpp /tmp/cpp-009-sketch/
arduino-cli compile -b arduino:avr:uno --build-property compiler.cpp.extra_flags=-std=gnu++14 /tmp/cpp-009-sketch
```

O oráculo de host verifica a inicialização, o clear, o alinhamento
esquerdo/centro/direita, os frames de dados I²C, a truncagem a 16 colunas e o
wrap de linha. A variante Arduino compila com `-std=gnu++14` (por causa dos
separadores de dígitos) usando a biblioteca `Wire` e `millis`.

[Oráculo de host](../oracles/cpp-009.cc)

## Estado

A compilação nativa e a compilação para Uno passam. A validação via ASL e
o round-trip no dendriForge ficam pendentes.
