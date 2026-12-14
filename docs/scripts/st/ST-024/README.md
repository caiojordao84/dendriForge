# ST-024 — Anticolisão ultrassónica de AGV ou ponte rolante

## Objetivo

Controlar duas variantes industriais sobre medição ultrassónica por tempo de eco (`HC-SR04`, conversão inteira `EchoUs / 58` em cm, cadência mínima `65 ms` entre disparos, gama válida `1..400 cm` até `23 200 µs`):

- **`Variant = 0` (AGV com ponte H e servo de varrimento):** arranca parado sem eco válido; reduz para `35%` após perda pontual depois de eco válido; abaixo de `25 cm` ou após `3` ecos perdidos varre esquerda (`150°`, `2166 µs`) e direita (`30°`, `833 µs`) com `250 ms` de estabilização; roda `400 ms` a `60%` para o lado mais livre ou recua `300 ms` a `50%` quando ambos os lados estão abaixo de `30 cm` (paragem segura se ambos os ecos falharem).
- **`Variant = 1` (Ponte rolante linear):** desacelera para `35%` abaixo de `100 cm`, imobiliza abaixo de `25 cm` ou após `3` falhas e retoma automaticamente quando o corredor desimpede.

Ambas as variantes garantem exclusão mútua estrita em ponte H (`NOT (LeftFwd AND LeftRev)` e `NOT (RightFwd AND RightRev)`) e corte imediato por paragem de emergência (`EmergencyOk = FALSE`) com rearme apenas por flanco ascendente de `ResetCmd`.

## Sondas e Vistas

- [st/ultrasonic-anticollision.decl.st.inc](st/ultrasonic-anticollision.decl.st.inc) e [st/ultrasonic-anticollision.body.st.inc](st/ultrasonic-anticollision.body.st.inc) -> [st/ultrasonic-anticollision.st](st/ultrasonic-anticollision.st)
- [st/probe_ltime_expt.st](st/probe_ltime_expt.st): sonda isolada de fronteira para `LTIME` e operador `**` (`EXPT`)
- [ld/ultrasonic-anticollision.ladder](ld/ultrasonic-anticollision.ladder) e [ld/ultrasonic-anticollision.xml](ld/ultrasonic-anticollision.xml) (27 rungs em `NETWORK OB_MAIN`, validado contra `tc6_xml_v201.xsd`)
- [fbd/ultrasonic-anticollision.xml](fbd/ultrasonic-anticollision.xml), [cfc/ultrasonic-anticollision.drawio](cfc/ultrasonic-anticollision.drawio), [sfc/ultrasonic-anticollision.sfc](sfc/ultrasonic-anticollision.sfc), [grafcet/ultrasonic-anticollision.drawio](grafcet/ultrasonic-anticollision.drawio)
- [trace.csv](trace.csv) e oráculo [oracles/run_024.py](../oracles/run_024.py)

```bash
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_024.py
```
