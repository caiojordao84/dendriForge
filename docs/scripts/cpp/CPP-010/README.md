# CPP-010 · OLED I²C/SPI em duas configurações

Driver OLED 128×64 (SSD1306-compatível) com suporte a dois backends:
I²C (padrão) e SPI. Exercita ponteiros, referências, acesso a membro,
`nullptr`, ponteiro-para-membro (`->*`) e framebuffer.

| Ficheiro | Perfil |
|---|---|
| [cpp-010-oled-i2c-spi.cpp](cpp-010-oled-i2c-spi.cpp) | MCU-agnostic, com HAL para I²C e SPI |
| [cpp-010-arduino-oled-i2c-spi.cpp](cpp-010-arduino-oled-i2c-spi.cpp) | Arduino Uno, com `Wire` e `SPI` |

## Seleção de backend

```cpp
#ifndef OLED_BACKEND_I2C
#define OLED_BACKEND_I2C 1
#endif
#ifndef OLED_BACKEND_SPI
#define OLED_BACKEND_SPI 0
#endif
```

Exatamente um dos dois deve ser 1. O pino de seleção é feito em tempo de
compilação via `#if`.

## Cobertura léxica

| Recurso | Uso no código |
|---|---|
| **Ponteiro** | `g_oled` aponta para o display ativo (`&oled_i2c` ou `&oled_spi`) |
| **Referência** | `OledDisplay&` passado por todas as funções; `uint8_t& byte` para modificar um byte do framebuffer |
| **Acesso a membro** | `disp.contrast`, `disp.powered_on`, `disp.framebuffer`, etc. |
| **`nullptr`** | `g_oled = nullptr`; guarda `if (!disp.powered_on)` e `if (app::g_oled != nullptr)` no `loop()` |
| **`->*` (ponteiro-para-membro)** | `PagePtr = uint8_t (OledDisplay::*)[1024]` usado em `page_region()` para selecionar uma página do framebuffer |
| **Buffer** | `framebuffer[1024]` (8 páginas × 128 colunas) com máscara de páginas sujas |

## Framebuffer

O display tem 8 páginas de 128 colunas cada (1024 bytes totais). A função
`page_region()` usa ponteiro-para-membro para obter o endereço do início de
qualquer página. A máscara `dirty_page_mask` controla quais páginas precisam
ser reenviadas ao display.

## Protocolo de comunicação

| Backend | Pinos | Comandos |
|---|---|---|
| I²C | SDA/SCL, endereço `0x3C` | `[RS|backlight, dado]` via `Wire` |
| SPI | CS=D10, DC=D9, MOSI=D11, SCK=D13 | D/C# baixo para comando, alto para dados |

Comandos SSD1306 usados: display off/on, memory mode, column/page range,
start line, contrast.

## Demo

Ao inicializar, desenha uma borda ao redor do ecrã e uma linha diagonal,
faz refresh e depois re-refresca a cada segundo se houver páginas sujas.

## Compilar e testar

Execute na raiz do repositório.

```sh
g++ -std=c++17 -pedantic-errors -Wall -Wextra -o /tmp/cpp-010 docs/scripts/cpp/oracles/cpp-010.cc
/tmp/cpp-010
g++ -std=c++17 -pedantic-errors -Wall -Wextra -DOLED_BACKEND_I2C=0 -DOLED_BACKEND_SPI=1 -o /tmp/cpp-010-spi docs/scripts/cpp/oracles/cpp-010.cc
/tmp/cpp-010-spi
mkdir -p /tmp/cpp-010-sketch && : > /tmp/cpp-010-sketch/cpp-010-sketch.ino && cp docs/scripts/cpp/CPP-010/cpp-010-arduino-*.cpp /tmp/cpp-010-sketch/
arduino-cli compile -b arduino:avr:uno --build-property compiler.cpp.extra_flags=-std=gnu++14 /tmp/cpp-010-sketch
arduino-cli compile -b arduino:avr:uno --build-property 'compiler.cpp.extra_flags=-std=gnu++14 -DOLED_BACKEND_I2C=0 -DOLED_BACKEND_SPI=1' /tmp/cpp-010-sketch
```

O oráculo de host verifica inicialização, border, diagonal, máscara de
páginas sujas, ponteiro-para-membro (`page_region`), referência para byte
do framebuffer, contraste e guarda de `nullptr` em `g_oled`.

[Oráculo de host](../oracles/cpp-010.cc)

## Estado

Compilação nativa e para Uno passam. Validação via ASL e round-trip no
dendriForge ficam pendentes.
