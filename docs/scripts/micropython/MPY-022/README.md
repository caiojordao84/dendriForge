# MPY-022 · Inferência TinyML quantizada no *Desk Companion*

| Ficheiro | Perfil |
|---|---|
| [tinyml_core.py](tinyml_core.py) | MCU-agnostic. Pesos `W1`/`B1`/`W2`/`B2` e 4 *Golden Vectors* em `tuple`, aritmética inteira com sinal sem `float` nem `/`, arredondamento simétrico *Round-Half-Away-From-Zero* e desempate determinístico em `classify()` |
| [mpy-022-tinyml-inference.py](mpy-022-tinyml-inference.py) | Adaptador de placa (`PIN_CLASS_BIT0 = GP8`, `PIN_CLASS_BIT1 = GP9`, `PIN_ALERT_LED = GP10`, `PIN_BUZZER = GP15`) e exportação `get_status_telemetry()` para o endpoint `/status` de [MPY-021](../MPY-021/README.md) |

## Aritmética inteira e paridade com `CPP-022`

- **Rede 8 → 6 → 4:** camada oculta densa + ReLU com saturação `[0, 127]` e camada de saída densa com saturação simétrica `[-128, 127]`, utilizando exatamente os mesmos pesos e *Golden Vectors* de [CPP-022](../../cpp/CPP-022/README.md).
- **Arredondamento simétrico:** `requantize_round()` trata explicitamente `acc < 0` (`-((-acc + half) // div)`), evitando a assimetria de `//` em Python para produzir `(+/-63 -> 0)` e `(+/-64 -> +/-1)` com `shift = 7`.
- **Desempate e alerta:** `classify()` usa comparação estrita `>` (vence o menor índice em empates) e `alert_active = (predicted in (1, 2))`.

## Verificação

O [oráculo de host](../oracles/mpy-022.py) garante em AST zero constantes `float`, zero chamadas `float()` e zero divisões `/`, valida `requantize_round()` positivo/negativo, verifica bit a bit os 4 *Golden Vectors* (`NORMAL`, `ANOMALY_1`, `ANOMALY_2`, `NOISE`), extremos `(-128..127)`, desempate determinístico, pinos GPIO de alerta e serialização JSON compatível com [MPY-021](../MPY-021/README.md). Para executar, siga o [procedimento do banco](../README.md#execução-dos-casos).

A validação via ASL e o *round-trip* no dendriForge ficam pendentes.
