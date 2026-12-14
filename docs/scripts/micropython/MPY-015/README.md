# MPY-015 · Estação Pneumática Multi-Sequência (`A+ B+ A− B−` e Variantes)

| Ficheiro | Perfil |
|---|---|
| [pneumatic_core.py](pneumatic_core.py) | MCU-agnostic. `IntEnum` (`SequenceMode`, `FaultCode`), `@dataclass` (`ValveCmd`, `StepSpec`, `StationState`), avanço por varrimento e intertravamento centralizado em `write_valves()` |
| [mpy-015-pneumatic-station.py](mpy-015-pneumatic-station.py) | Adaptador de placa (`GP2..GP11` entradas `PULL_UP` para fins de curso/botões/seletor e `GP12..GP18` para bobinas 5/2 e sinalização) |

## As 4 sequências, intertravamento e falhas

- **Variantes (`SequenceMode`):** `0 (CROSS: A+ B+ A- B-)`, `1 (CLAMP_PRESS: A+ B+ B- A-)`, `2 (DUAL_CLAMP: (A+ B+) A- B-)` e `3 (OVERLAP: A+ (B+ A-) B-)`.
- **Arranque em *Home* e intertravamento centralizado:** o ciclo só arranca com `A0 = B0 = True` e `A1 = B1 = False`. Todas as escritas passam exclusivamente por `write_valves()` (`_hw_write_coils()` no adaptador), que desenergiza bobinas opostas antes de ligar novas saídas e retém `FaultCode.INTERLOCK_ERROR` caso ambos os sentidos do mesmo cilindro sejam pedidos.
- Cada `loop()` verifica `Emergency_Stop`, conflito de fins de curso, `Stop_PB` e o prazo de `3000 ms` para alcançar a posição de cada passo. `Start` e `Reset` reagem à pressão do botão. A função `run_cycle()` executa os mesmos varrimentos de forma síncrona para o oráculo de bancada.
- Os construtores das receitas e dos comandos de válvula inicializam os campos também no MicroPython sem o módulo `dataclasses`.

## Verificação

O oráculo executa as quatro sequências completas através de `loop()`, verifica as transições individuais das bobinas e cobre a guarda de *Home*, conflito, emergência, reposição e timeout através do rollover. As quatro receitas também executaram diretamente no port Unix 1.29.0. [Oráculo de host](../oracles/mpy-015.py) · [Procedimento do banco](../README.md#execução-dos-casos)

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
