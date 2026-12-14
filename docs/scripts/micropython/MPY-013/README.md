# MPY-013 · Rega por relógio e temporizador

| Ficheiro | Perfil |
|---|---|
| [greenhouse_core.py](greenhouse_core.py) | MCU-agnostic. Ciclos `for..in range(...)`, `while`, `break`, `continue`, *wrap* de meia-noite e fim de mês, e hierarquia estrita `P1 > P2 > P3a > P3b > P4` |
| [mpy-013-greenhouse-irrigation.py](mpy-013-greenhouse-irrigation.py) | Adaptador de placa (`machine.RTC`, entradas `PULL_UP` `GP2..GP10`, bomba `GP11`, 4 válvulas `GP12..GP15` e sinalização `GP16..GP17`) |

## Prioridades e *wrap* de calendário

- **Perfis sazonais:** Inverno (`12:00`, `10 min/zona`), Primavera (`06:30`, `20 min/zona`), Verão (`23:40`, `15 min/zona` com cruzamento da meia-noite) e Outono (`07:00`, `15 min/zona`).
- **Hierarquia estrita (`P1 > P2 > P3a > P3b > P4`):** falha crítica (`P1`, `break` com `Alarm_Light = True` e `Blocked_Light = False`), cancelamento retido na janela (`P2`, `break` com `Blocked_Light = True`), geada (`P3a`, `break`), chuva apenas nas zonas exteriores `2` e `3` (`P3b`, `continue`) e manutenção por zona (`P4`, `continue`).
- Uma janela que atravessa a meia-noite mantém o perfil e o cancelamento da data em que começou, inclusive na transição do verão para o outono. O adaptador usa o ano do RTC para calcular fevereiro em anos bissextos.
- Na mudança de zona, o adaptador para a bomba, fecha a válvula anterior, abre a próxima e só então volta a ligar a bomba.

## Verificação

O [oráculo de host](../oracles/mpy-013.py) confirma `for`, `while`, `break` e `continue` em AST e executa os 10 cenários de verificação equivalentes a `CPP-013` sobre `machine.RTC` e GPIO simulados (fora da janela, progressão de slots, *wrap* de meia-noite, *wrap* de fim de mês/ano, manutenção, chuva seletiva, geada, cancelamento retido, falha crítica, hierarquia combinada e zero `sleep*`). Para executar, siga o [procedimento do banco](../README.md#execução-dos-casos).

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
