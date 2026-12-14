# CPP-023 · Consola de diagnóstico UART

Consola série de diagnóstico industrial concebida para validar sistematicamente literais de carácter e texto em C++17 (escapes simples, octais, hexadecimais e universais, *raw strings*, concatenação adjacente, prefixos `u8`/`u`/`U`/`L` e *payloads* binários com `NUL` embebido), identificadores Unicode (UTF-8 literal e *universal character names* `\u`/`\U`), literal de texto definido pelo utilizador (`_bytes`) e interpretação determinística de comandos e terminadores UART (`\n`, `\r\n`, `\r`, `\b`, `0x7F`).

| Ficheiro | Perfil |
|---|---|
| [cpp-023-uart-diag-console.cpp](cpp-023-uart-diag-console.cpp) | MCU-agnostic (`-std=c++17`), com HAL de GPIO e UART e identificadores UTF-8 + UCN |
| [cpp-023-arduino-uart-diag-console.cpp](cpp-023-arduino-uart-diag-console.cpp) | Arduino Uno (`-std=gnu++17`), com `Serial` (`9600 8N1`), `D8`–`D9` e identificadores em forma UCN (`avr-g++ 7.3.0`) |

> **Nota sobre compiladores:** o `avr-g++ 7.3.0` (`arduino:avr@1.8.8`) rejeita identificadores UTF-8 crus fora de strings/comentários, exigindo a grafia normalizada em UCN (`tens\u00E3o_mV`, `c\u00F3digo_erro`, `padr\U000000E3o`, `\u03B1_offset`). A variante portátil exercita ambas as formas e a equivalência entre declaração UTF-8 (`tensão_mV`) e referência UCN (`tens\u00E3o_mV`).

## Cobertura C++17

- **Escapes (`ESC`):** octal (`\033`), hexadecimal (`\x1B`), escapes simples (`\a`, `\b`, `\f`, `\v`, `\t`, `\?`, `\\`, `\"`, `\'`, `\r`, `\n`).
- **Literais *raw* e concatenação (`HELP`, `RAW`):** delimitador vazio `R"(...)"`, delimitador curto `R"msg(...)msg"`, delimitador máximo de 16 caracteres `R"DIAG_CONSOLE_016(...)DIAG_CONSOLE_016"` e junção adjacente de literais ordinários, *raw* e `u8`.
- **Codificações e *payload* binário (`UTF8`, `ENC`, `BIN`):** `u8'A'`, `u8"caf\xC3\xA9" " " u8"25\u00B0C" " " u8R"lbl(10Ω)lbl"`, `u"\u00B0"`, `U"\U000003A9"`, `L'Z'`, `uR"(°)"`, `UR"(Ω)"`, `LR"(Z)"`, e trama binária com octetos não-UTF-8 e `NUL` embebidos (`"\xAA\x00\xFF\x80\x00\x55"` com tamanho obtido por `operator"" _bytes`).
- **Identificadores Unicode e linhas lógicas (`INFO`, `SET`, `CLR`):** UTF-8 literal e UCNs `\u`/`\U`, mais continuação de linha (`\` + nova linha) fora de diretiva e string.

## Comandos, terminadores e pinos

| Comando / Entrada | Resposta exacta em bytes | Efeito de estado / LEDs |
|---|---|---|
| Linha vazia (`\r\n`, `\n`, `\r`) | `"> "` (apenas 1 prompt para `\r\n`) | Mantém `código_erro` |
| `HELP` | Banner concatenado + tabulação + *raw path* (`92` bytes) | — |
| `RAW` | `A\nB\|C\tD\|E\"F\r\n` (`16` bytes literais) | — |
| `UTF8` | `café 25°C 10Ω\r\n` (`18` bytes UTF-8) | — |
| `ESC` | `\x1B[0m\a\b\f\v\t?\\"' \x1B\r\n` (`16` bytes) | — |
| `ENC` | `ENC:41,00B0,000003A9,005A\r\n` | — |
| `BIN` | `AA 00 FF 80 00 55` (`6` bytes brutos) | — |
| `INFO` | `V=<tensão>mV ERR=<erro> MODE=<padrão> OFF=<α>\r\n` | — |
| `SET <0..5000>` | `OK:V=<val>mV\r\n` (ou `ERR:ARG\r\n` se inválido) | Atualiza `tensão_mV` e limpa/ativa `D9` (`ERR`) |
| `CLR` | `OK:CLR\r\n` | Limpa `código_erro` e apaga `D9` (`PB1`) |
| Desconhecido / > 32 bytes | `ERR:UNKNOWN\r\n` / `ERR:OVERFLOW\r\n` | `código_erro = 1` ou `2`, acende `D9` (`PB1`) |

- **`D8` (`PB0`):** `PIN_STATUS_LED`, ligado após `setup()`.
- **`D9` (`PB1`):** `PIN_ERR_LED`, ativo sempre que `código_erro != 0`.
- **Edição e terminadores:** `\b` (`0x08`) e `DEL` (`0x7F`) apagam o carácter anterior do *buffer* (sem efeitos quando o *buffer* está em *overflow*); `\r\n` conta como um único terminador de fim de linha, enquanto `\r` seguido de novo byte despacha a linha e preserva o byte seguinte.

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

O [oráculo de host](../oracles/cpp-023.cc) valida os *bytes* exatos de todos os comandos, terminadores (`\r\n`, `\r\r`, `\n\n`, `RAW\rUTF8\n`), edição por `\b`/`0x7F`, *overflow* acima de 32 caracteres e preservação de `tensão_mV` em argumentos inválidos. O [executor Uno](../oracles/check_uno.py) compila a variante Arduino em `-std=gnu++17` e confirma em `simavr` a sequência completa de respostas UART byte-a-byte e os estados de `PB0` e `PB1`.

A validação via ASL e o round-trip no dendriForge ficam pendentes.
