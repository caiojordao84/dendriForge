# MPY-008 · Painel Andon com matriz LED 8×8 em SPI

| Ficheiro | Perfil |
|---|---|
| [led_matrix_core.py](led_matrix_core.py) | MCU-agnostic. Compressão de linha com `<<=` e `\|=`, glifos imutáveis `0..9` em `bytes`, *framebuffer* e *buffer* de transmissão pré-alocados em `bytearray` |
| [mpy-008-spi-led-matrix.py](mpy-008-spi-led-matrix.py) | Adaptador de placa (`SPI0` modo 0 a `1_000_000 Hz`, `CS = GP17` *Active-Low*) enviando exatamente `[linha, máscara]` a cada `100 ms` |

## Protocolo MAX7219 e compressão sem realocações

- **Configuração SPI e pinos:** `SPI(0, baudrate=1_000_000, polarity=0, phase=0, bits=8, firstbit=SPI.MSB)` com `SCK = GP18`, `MOSI = GP19` e `CS = GP17` (arranca em `1`).
- **Sequência de inicialização:** envia 5 pares de 2 bytes `[0x0F, 0x00]`, `[0x09, 0x00]`, `[0x0B, 0x07]`, `[0x0A, 0x04]` e `[0x0C, 0x01]`.
- **Compressão `bytes` / `bytearray`:** `compress_row()` empacota 8 píxeis (MSB primeiro) num byte usando `mask <<= 1` e `mask |= (pixel & 0x01)`. Os 10 dígitos ficam em `FONT_GLYPHS` (`bytes`), enquanto `fb = bytearray(8)` e `tx_buf = bytearray(2)` são reutilizados *in-place*.
- **Cadência:** `loop()` verifica `time.ticks_diff()` para emitir `[0x01, fb[0]]`..`[0x08, fb[7]]` apenas a cada `100 ms` (`10 Hz`); dígitos fora de `0..9` são rejeitados mantendo o glifo anterior.

## Verificação

O [oráculo de host](../oracles/mpy-008.py) confirma em AST `<<=`/`|=` dentro de `compress_row()`, valida os 10 glifos em `bytes`, verifica modo SPI `0`/`1 MHz`/`MSB` e estado de `CS = 0` durante cada `spi.write()`, confirma ausência de tráfego fora da janela de `100 ms`, testa todos os dígitos `0..9` através do *wrap-around* de 30 bits, rejeição de dígitos inválidos, invariância de `id(fb)`/`id(tx_buf)` e zero `sleep*`. Para executar, siga o [procedimento do banco](../README.md#execução-dos-casos).

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
