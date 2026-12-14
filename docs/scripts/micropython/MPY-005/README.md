# MPY-005 · Contador de inspeção manual com *debounce* e contagem sem sinal

| Ficheiro | Perfil |
|---|---|
| [debounce_core.py](debounce_core.py) | MCU-agnostic. Classes `ButtonState` e `CounterState` mutadas por referência, filtro `debounce_update()` com janela de `50 ms` imune ao *rollover* de 30 bits e `update_counter()` com máscara `0xFFFF` |
| [mpy-005-button-debounce.py](mpy-005-button-debounce.py) | Adaptador de placa (`GP14`/`GP15` em `Pin.PULL_UP` ativo a `LOW`) sem nenhuma declaração `global` |

## Regras de *debounce* e contagem `uint16`

- **Lógica elétrica (`Pin.PULL_UP`):** `1` (`HIGH`) em repouso (`pressed = False`); `0` (`LOW`) premido ao GND (`pressed = True`).
- **Filtragem não bloqueante (`DEBOUNCE_MS = 50`):** oscilações mais curtas que `50 ms` reiniciam `btn_ref.last_change_ms`; só após `50 ms` contínuos de mudança em relação a `btn_ref.stable_state` o estado comuta, emitindo `True` exclusivamente na subida estável `False -> True`.
- **Contagem sem sinal e mutação por referência:** `update_counter()` usa atribuições aumentadas `+=`, `-=` e `&= 0xFFFF`, protegendo contra *underflow* negativo em `UNDO` (`count == 0` permanece `0`) e mantendo `count` em `[0..65535]`.

## Verificação

O [oráculo de host](../oracles/mpy-005.py) verifica via AST a ausência total de `global`, o uso de `+=`/`-=`/`&=` e `Pin.PULL_UP`, rejeição de ressaltos de `5..30 ms`, retenção contínua sem re-disparo acima de `TICKS_HALF`, *underflow*/`0xFFFF` *wrap*, *rollover* de 30 bits (`0x3FFF_FFFF -> 0`) e zero chamadas `sleep*`. Para executar, siga o [procedimento do banco](../README.md#execução-dos-casos).

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
