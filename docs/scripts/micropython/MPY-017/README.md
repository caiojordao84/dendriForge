# MPY-017 · Controlo de nível com histerese em silo de grãos portuário

| Ficheiro | Perfil |
|---|---|
| [silo_core.py](silo_core.py) | MCU-agnostic. Funções totalmente tipadas (`bool`, `str`, `tuple[bool, bool, bool, bool]`), parâmetros por defeito (`mute_pb=False`, `reset_pb=False`, `enable_purge=True`), deteção exaustiva de bóias contraditórias, banda morta de histerese, purga e silenciamento |
| [mpy-017-silo-level-control.py](mpy-017-silo-level-control.py) | Adaptador de placa (`GP2..GP6` entradas `Pin.PULL_UP`, `GP10..GP13` elevador, comporta de purga, sirene e alarme luminoso) |

## Validação física, histerese e prioridades

- **Deteção de bóias contraditórias (`detect_sensor_fault`):** aceita apenas `(F, F, F)`, `(T, F, F)`, `(T, T, F)` e `(T, T, T)`. Qualquer outra combinação retém `SENSOR_FAULT` com prioridade máxima, corta `Feed_Conveyor` e `Purge_Gate`, e só limpa mediante sensores válidos + `Reset_PB = True`.
- **Histerese e purga:** inicia enchimento abaixo de `L_LOW`, retém o estado na banda intermédia `(T, F, F)`, pára em `L_HIGH` e abre `Purge_Gate` em `L_CRIT` (`SAFETY_PURGE`) até o nível cair abaixo de `L_HIGH`.
- **Silenciamento:** o flanco de `Mute_PB` desliga apenas `Alarm_Horn` mantendo `Alarm_Light`, limpando-se automaticamente ao normalizar o alarme.

## Verificação

O [oráculo de host](../oracles/mpy-017.py) verifica anotações e valores por defeito em AST, testa a tabela completa das 8 combinações de sensores, valida chamadas com argumentos por defeito e sobreposição (`enable_purge=False`), banda morta, purga com saída por histerese, silenciamento temporário, prioridade e retenção de `SENSOR_FAULT`, exclusão física entre enchimento e purga a cada evento GPIO e zero `sleep*`. Para executar, siga o [procedimento do banco](../README.md#execução-dos-casos).

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
