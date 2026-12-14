# MPY-012 · Tapete rolante com contagem de peças

| Ficheiro | Perfil |
|---|---|
| [conveyor_core.py](conveyor_core.py) | MCU-agnostic. Máquina de estados com despacho em dicionário `STATE_HANDLERS`, `if`/`elif`/`else`, deteção de flanco ascendente `rising_edge()` e paragem no limite de lote `STORAGE_MAX = 15` |
| [mpy-012-conveyor-belt.py](mpy-012-conveyor-belt.py) | Adaptador de placa (`GP2..GP7` `Pin.PULL_UP`, `GP8..GP12` motores e indicadores luminosos) com varrimento não bloqueante a cada `20 ms` |

## Máquina de estados e polaridade elétrica

- **Despacho por estado:** `STATE_HANDLERS` mapeia `STATE_IDLE`, `STATE_RUNNING`, `STATE_BATCH_FULL` e `STATE_FAULT`, com *fallback* seguro `_handle_unknown` para `STATE_FAULT`.
- **Contagem por flanco:** `rising_edge()` garante exatamente `+1` por passagem no sensor de entrada mesmo que o feixe permaneça interrompido durante múltiplos varrimentos de `20 ms`.
- **Montagem NF/NA (`Pin.PULL_UP`):** `Stop` e `Emergency` são normalmente fechados (`LOW` em repouso seguro, `HIGH` quando acionados); sensores, `Start` e `Reset` são normalmente abertos (`LOW` quando ativos).
- O controlador trata `Stop` e `Emergency` em cada chamada a `loop()`, entre os varrimentos de contagem. `Start` e `Reset` exigem uma nova pressão. Após uma emergência, a reposição fica disponível quando a entrada volta ao estado normal.

## Verificação

O [oráculo de host](../oracles/mpy-012.py) confirma `if`/`elif`/`else` e despacho em dicionário em AST, valida o arranque `Idle -> Running`, contagem única em pulso prolongado, decremento na saída, bloqueio em `BatchFull` (`15` peças), paragem por `Stop`, falha global por `Emergency`, reposição por `Reset`, *fallback* de estado desconhecido, *rollover* de 30 bits e zero `sleep*`. Para executar, siga o [procedimento do banco](../README.md#execução-dos-casos).

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
