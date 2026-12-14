# MPY-011 · Rega por sensor capacitivo

| Ficheiro | Perfil |
|---|---|
| [irrigation_core.py](irrigation_core.py) | MCU-agnostic. Constantes `Final[int]`, calibração invertida de dois pontos para `[0..100]%`, banda morta `[50..79]%` com histerese, temporizadores de bomba e bloqueio por avaria |
| [mpy-011-capacitive-irrigation.py](mpy-011-capacitive-irrigation.py) | Adaptador de placa (`ADC0 = GP26`, bomba `GP15`, falha `GP16`) com redução de 16 para 10 bits |

## Calibração, banda morta e proteção

- **Calibração invertida:** `200` contagens correspondem a `100 %` (húmido) e `900` a `0 %` (seco), saturado em `[0..100] %`.
- **Histerese e banda morta:** liga a bomba abaixo de `50 %`, mantém o estado atual na banda `[50..79] %` e desliga aos `>= 80 %` após `PUMP_MIN_ON_MS` (`2000 ms`).
- O adaptador lê o ADC uma vez por janela de `1000 ms`. Uma amostra fora de `[10..1010]` corta a bomba no ciclo em que é detetada e incrementa `consecutive_faults`. A bomba fica bloqueada depois de `30000 ms` de funcionamento contínuo até nova leitura húmida.

## Verificação

O [oráculo de host](../oracles/mpy-011.py) valida anotações `Final[int]` em AST, calibração e limites, banda morta sem oscilação, janela de `1000 ms` sobre *rollover* de 30 bits, tempo mínimo e máximo de bomba, corte imediato por falha e zero `sleep*`. Para executar, siga o [procedimento do banco](../README.md#execução-dos-casos).

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
