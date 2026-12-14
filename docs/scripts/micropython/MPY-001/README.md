# MPY-001 · Baliza de sinalização industrial com blink configurável

| Ficheiro | Perfil |
|---|---|
| [beacon_core.py](beacon_core.py) | MCU-agnostic. Recebe o relógio por parâmetros e calcula o nível da saída |
| [mpy-001-configurable-blink.py](mpy-001-configurable-blink.py) | ESP32, GPIO2, LF. Perfil A por omissão, perfil B via `setup(PROFILE_B)` |
| [mpy-001-pico-beacon-profile-b.py](mpy-001-pico-beacon-profile-b.py) | Raspberry Pi Pico, GP15, CRLF. Perfil B fixo |

## Perfis e transições GPIO

| Perfil | Polaridade | Período | Nível inicial | Transições nominais |
|---|---|---|---|---|
| A | Ativo em nível alto | 1000 ms | 0 | 1 aos 500 ms, 0 aos 1000 ms, 1 aos 1500 ms |
| B | Ativo em nível baixo | 400 ms | 1 | 0 aos 200 ms, 1 aos 400 ms, 0 aos 600 ms |

Os adaptadores configuram a saída no nível inativo em `Pin(..., value=...)`.
O módulo portátil mantém a referência temporal original se o ciclo for
chamado tarde. Quando passam vários semiperíodos entre leituras, aplica
apenas o nível correspondente ao instante observado. Os adaptadores usam
`time.ticks_ms()`, `ticks_diff()` e `ticks_add()` para manter o comportamento
ao atravessar o limite do relógio. A diferença entre o instante lido e a
referência do semiperíodo deve ficar abaixo de metade do período do
contador. [Relógio do MicroPython 1.29.0](https://docs.micropython.org/en/v1.29.0/library/time.html#time.ticks_diff)

## Verificação

O [oráculo de host](../oracles/mpy-001.py) verifica os níveis de arranque,
os traços dos dois perfis, atrasos de leitura, voltas do contador, rejeição de
perfil inválido, comentários e formatos LF e CRLF. Para executar os testes
ou carregar o caso numa placa, siga o [procedimento do banco](../README.md#execução-dos-casos).

O `mpy-cross` 1.29.0 compila os três ficheiros. Na importação modular para ASL,
o dendriForge ainda não resolve as chamadas a `Beacon` e `Pin` usadas
na configuração. O módulo portátil isolado também falha a comparação
`LOSSLESS_ASL`.

[Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
