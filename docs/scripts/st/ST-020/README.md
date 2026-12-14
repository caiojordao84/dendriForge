# ST-020 — Nó de sensores de central hidráulica

## Objetivo

Implementar o nó multi-canal de aquisição e filtragem para uma central hidráulica industrial (`OilTemp`, `LinePress`, `PumpCurrent`) com buffer circular deslizante de 4 amostras por canal, cadência não bloqueante de `20 ms`, escalas racionais por divisão inteira, retenção de estado sob falha de sensor e reposição determinística, mantendo paridade entre **ST**, **FBD**, **CFC**, **LD** (+ **PLCopen TC6 `<LD>` XML**), **SFC** e **GRAFCET** e continuidade direta com **CPP-020** e **MPY-020**.

## Mapa de Canais e Regras

| Canal | Grandeza | Faixa Bruta Válida | Alarme Baixo / Alto (inclusivos) | Escala Racional Inteiral |
| --- | --- | --- | --- | --- |
| `0` | Temperatura do óleo (`TempAvg` -> `TempC`) | `0..1200` (d°C) | `<= 150` / `>= 750` | `(avg * 1) / 10` (°C) |
| `1` | Pressão da linha (`PressAvg` -> `PressBar`) | `0..2500` (dbar) | `<= 500` / `>= 2000` | `(avg * 1) / 10` (bar) |
| `2` | Corrente da bomba (`CurrAvg` -> `CurrA`) | `0..2500` (cA) | `<= 100` / `>= 1500` | `(avg * 1) / 100` (A) |

- **Janela circular (`WINDOW = 4`):** enquanto o canal acumula as primeiras amostras (`1..3`), divide por `WinCount`; a partir da `4.ª` amostra substitui a entrada mais antiga em `O(1)` e divide por `4`.
- **Cadência de `20 ms`:** leituras intermédias (`NowMs - LastSampleMs < 20`) preservam amostras, médias e alarmes sem corromper o filtro.
- **Falha de sensor:** leituras fora de gama ativam `TempFault` / `PressFault` / `CurrFault` e `AnySensorFault`, preservando a média anterior até chegar uma leitura válida ou ocorrer `ResetCmd`.

## Sondas de Fronteira e Continuidade

- [hydraulic-node.st](st/hydraulic-node.st): núcleo executável com `VAR_IN_OUT` em `AdvanceSlidingWindow`, buffers circulares partilhados em `ARRAY` e escalas racionais inteiras.
- [probe_oop_extends.st](st/probe_oop_extends.st): sonda isolada de herança única (`FUNCTION_BLOCK ... EXTENDS ...`), chamadas `SUPER^.` / `THIS^.` e referência por `VAR_IN_OUT`.
- [exceptions/reference.st](../exceptions/reference.st): sonda lexical pré-existente para `REF_TO`.

## Ficheiros e Verificação

- [st/hydraulic-node.decl.st.inc](st/hydraulic-node.decl.st.inc) e [st/hydraulic-node.body.st.inc](st/hydraulic-node.body.st.inc) -> [st/hydraulic-node.st](st/hydraulic-node.st)
- [ld/hydraulic-node.ladder](ld/hydraulic-node.ladder) e [ld/hydraulic-node.xml](ld/hydraulic-node.xml) (28 rungs em `NETWORK OB_MAIN`, validado contra `tc6_xml_v201.xsd`)
- [fbd/hydraulic-node.xml](fbd/hydraulic-node.xml), [cfc/hydraulic-node.drawio](cfc/hydraulic-node.drawio), [sfc/hydraulic-node.sfc](sfc/hydraulic-node.sfc), [grafcet/hydraulic-node.drawio](grafcet/hydraulic-node.drawio)
- [trace.csv](trace.csv) e oráculo [oracles/run_020.py](../oracles/run_020.py)

```bash
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_020.py
```
