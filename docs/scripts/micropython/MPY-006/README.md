# MPY-006 · Display de sete segmentos multiplexado

| Ficheiro | Perfil |
|---|---|
| [seven_seg_core.py](seven_seg_core.py) | MCU-agnostic. Tabela em tuplo de máscaras binárias `0..9`, operadores bit-a-bit (`<<`, `>>`, `&`, `\|`, `^`, `~`), divisão em 4 dígitos e agendador de varrimento + *heartbeat* |
| [mpy-006-multiplexed-7seg.py](mpy-006-multiplexed-7seg.py) | Adaptador de placa (`GP2`–`GP9` segmentos em tuplo, `GP10`–`GP13` seletores de dígito), sequência anti-*ghosting* e temporização não bloqueante via `time.ticks_diff()` |

## Máscaras, pinos e sequência anti-*ghosting*

- **Segmentos (`SEG_PIN_NUMS`):** tuplo `(2, 3, 4, 5, 6, 7, 8, 9)` para `(a, b, c, d, e, f, g, dp)`.
- **Dígitos (`DIGIT_PIN_NUMS`):** tuplo `(10, 11, 12, 13)` para `(D0..D3)`, varridos circularmente com `(idx + 1) & 0x03` a cada `SCAN_PERIOD_MS = 4` (~`62,5 Hz` por quadro completo).
- **Operações bit-a-bit:** `DP_MASK = 1 << 7` (`|`), *heartbeat* de `500 ms` no ponto decimal (`^`), inversão em cátodo/ânodo comum (`(~pattern) & 0xFF`) e extração bit a bit para GPIO via `(mask >> i) & 0x01` e `1 << digit_index`.
- **Proteção anti-*ghosting*:** antes de atualizar os segmentos do dígito seguinte, todas as linhas de seleção em `digit_pins` são levadas ao estado desligado (`_blank_all_digits() -> _write_segments() -> _enable_single_digit()`).

## Verificação

O [oráculo de host](../oracles/mpy-006.py) verifica em AST o uso de todos os operadores bit-a-bit (`<<`, `>>`, `&`, `|`, `^`, `~`) e tuplos, valida *clamping* (`[0..9999]`), todos os dígitos `0..9` nos perfis **cátodo comum** e **ânodo comum**, o ponto decimal fixo e *heartbeat* a `500 ms`/`1000 ms`, a sequência exata `0 -> 1 -> 2 -> 3 -> 0` através do *wrap-around* de 30 bits e o invariante estrito anti-*ghosting* em cada transição de GPIO com zero `sleep*`. Para executar, siga o [procedimento do banco](../README.md#execução-dos-casos).

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
