# MPY-014 · Assistente de bancada (*Desk Companion*) e *Deep Sleep*

| Ficheiro | Perfil |
|---|---|
| [companion_core.py](companion_core.py) | MCU-agnostic. Quadros 5×5 em `list[list[int]]`, listas 1D de animação e `event_log: list[str]`, ciclos `for` aninhados, índices negativos (`[-1]`, `[-2]`, `frame[-1][-1]`) e máquina de estados `IDLE`/`REACT`/`WARN`/`DEEP_SLEEP` |
| [mpy-014-desk-companion.py](mpy-014-desk-companion.py) | Adaptador de placa (`Pin.PULL_UP` em `GP14`, buzzer em `GP15`, `machine.deepsleep()` opcional) com constantes de temporização ajustáveis no topo |

## Estados, listas 2D e fiscalização de presença

- **Matrizes e iteração:** cada quadro é uma lista 2D `list[list[int]]` (5×5); `count_lit_pixels()` e `render_frame_ascii()` percorrem cada célula com ciclos `for row in frame:` / `for pixel in row:`.
- **Índices negativos funcionais:** `REACT_FRAMES[-1]` marca o fim da confirmação, `frame[-1][-1]` sinaliza estado de alerta/bloqueio no canto inferior direito e `event_log[-1]` / `event_log[-2]` expõem as duas últimas transições.
- **Temporização e bloqueio:** ao fim de `CHECKIN_INTERVAL_MS = 3_600_000` (1 h) entra em `WARN` com aviso sonoro intermitente (`300 ms`); após 3 avisos de `WARN_TIMEOUT_MS = 30_000` sem botão entra em `DEEP_SLEEP`, ignora o botão normal, pausa a contagem e só regressa a `IDLE` via `unlock("TECH-2026")`.

## Verificação

O perfil de bancada mantém `DEEP_SLEEP` como estado lógico e permite exercer `unlock()`. A opção `enable_hw_deepsleep` pede ao firmware que coloque a placa em suspensão. O exemplo de bancada conserva o estado em RAM.

O [oráculo de host](../oracles/mpy-014.py) confirma ciclos `for` aninhados, índices negativos `-1`/`-2` e `list[list[int]]` em AST, testa cadência cíclica `400 ms` em `IDLE`, confirmação sem re-disparo em botão mantido (`250 ms`), disparo de aviso após `3_600_000 ms`, escalonamento dos 3 avisos de `30_000 ms` até `DEEP_SLEEP`, rejeição/aceitação de palavra-passe em `unlock()`, chamada opcional a `machine.deepsleep()`, *rollover* de 30 bits e zero `sleep*`. Para executar, siga o [procedimento do banco](../README.md#execução-dos-casos).

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
