# MPY-007 · Semáforo de duas vias com pedido de peões

| Ficheiro | Perfil |
|---|---|
| [traffic_core.py](traffic_core.py) | MCU-agnostic. Máquina de estados de 6 fases, retenção de pedidos por flanco, comparadores encadeados vs. explícitos, curto-circuito em `modulated_on()`, intertravamento `has_conflict()` e *break-before-make* |
| [mpy-007-traffic-light-pedestrian.py](mpy-007-traffic-light-pedestrian.py) | Adaptador de placa (Raspberry Pi Pico): 10 LEDs (`GP2..GP11`), 2 botões `PULL_UP` (`GP14`/`GP15`), 3 ADCs (`GP26..GP28`) e 2 buzzers `PWM` (`GP16` a `1000 Hz`, `GP17` a `1200 Hz`) |

## Lógica booleana, tempos e intertravamento

- **Comparações encadeadas vs. explícitas:** `in_shortenable_window_chained()` (`MIN_GREEN_MS <= elapsed_ms < duration_ms`) e `scale_u16()` (`0 <= raw <= ADC_MAX_U16`) exercitam comparações encadeadas do Python, enquanto `in_shortenable_window_explicit()` usa `(elapsed_ms >= MIN_GREEN_MS) and (elapsed_ms < duration_ms)` para portabilidade no subconjunto ASL (o frontend rejeita comparações encadeadas com `ERR_TOML_SYNTAX` em [micropython.md](../../../lbc/micropython.md#L109)).
- **Curto-circuito:** `modulated_on()` avalia `count == 0 or (duration_ms > 0 and ...)`, protegendo a divisão inteira `// duration_ms` quando `count == 0` ou `duration_ms == 0`.
- **Ciclo e retenção de pedidos:** alterna `AllRedToR1` (`250 ms`) -> `R1Green` (`1000..5000 ms`) -> `R1Yellow` (`green // 2`) -> `AllRedToR2` -> `R2Green` -> `R2Yellow`. Pedidos em `Ped1`/`Ped2` são retidos por flanco ascendente (botão mantido não re-regista pedido durante a própria travessia) e encurtam o verde opositor aos `1000 ms` apenas quando não há passadeira ativa na fase corrente.
- **Segurança (*break-before-make*):** `_apply_outputs()` aplica todas as transições descendentes (`falling`) antes das ascendentes (`rising`). Qualquer máscara conflitante detetada por `has_conflict()` retém `fault = True`, força `M_ALL_RED` e silencia ambos os buzzers até novo `setup()`.

## Verificação

O [oráculo de host](../oracles/mpy-007.py) valida via AST `and`, `or`, `not`, `True`/`False`, comparações encadeadas e explícitas, equivalência das janelas de encurtamento, proteção contra divisão por zero por curto-circuito, ciclo nominal, retenção de pedidos de peões, modulação de amarelo e buzzer PWM, ausência absoluta de estados conflitantes ao longo de **cada evento individual de pino**, retenção de falha por conflito e *rollover* de 30 bits em `ticks_ms()`. Para executar, siga o [procedimento do banco](../README.md#execução-dos-casos).

A validação via ASL e o *round-trip* no dendriForge ficam pendentes (as comparações encadeadas em `traffic_core.py` testam o limite documentado de `ERR_TOML_SYNTAX`).

[Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
