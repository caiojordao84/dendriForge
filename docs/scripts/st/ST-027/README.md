# ST-027 — Acionamento de motor ou válvula com múltiplos perfis

## Objetivo

Executar a mesma sequência lógica portátil entre os três alvos físicos de [CPP-027](../../cpp/CPP-027/README.md) e [MPY-027](../../micropython/MPY-027/README.md):

| `ProfileId` | Alvo | ADC | PWM (`50%` / `100%`) | Frequência PWM | Canais máx. |
| --- | --- | --- | --- | --- | --- |
| `0` | Arduino Uno | `0..1023` (10 bits) | `0..255` (`128` / `255`) | `490 Hz` | `6` (`0..5`) |
| `1` | ESP32 | `0..4095` (12 bits) | `0..1023` (`512` / `1023`) | `5000 Hz` | `16` (`0..15`) |
| `2` | RP2040 Pico | `0..4095` (12 bits) | `0..4095` (`2048` / `4095`) | `20 000 Hz` | `16` (`0..15`) |

- **Sequência lógica comum (`0..1000‰`):** zona morta `< 50‰`, rampa de `100‰` por *tick* de `10 ms`, inversão de sentido permitida **exclusivamente** com `CurrentPermille = 0` (desacelerando primeiro até zero enquanto `ReversingWait = TRUE`) e corte imediato por falha externa, ADC fora de gama ou canal `>= MaxChannels` (ex.: canal `6` rejeitado no Uno mas aceite em ESP32/Pico).

## Sondas e Vistas

- [st/multi-profile-drive.decl.st.inc](st/multi-profile-drive.decl.st.inc) e [st/multi-profile-drive.body.st.inc](st/multi-profile-drive.body.st.inc) -> [st/multi-profile-drive.st](st/multi-profile-drive.st)
- [st/probe_configuration_at.st](st/probe_configuration_at.st): sonda isolada para `CONFIGURATION`, `RESOURCE`, `TASK` e endereçamento direto `AT %IX0.0` / `AT %QX0.0` (`ERR_TOML_SYNTAX` no DendriForge, aceite no RuSTy)
- [ld/multi-profile-drive.ladder](ld/multi-profile-drive.ladder) e [ld/multi-profile-drive.xml](ld/multi-profile-drive.xml) (27 rungs em `NETWORK OB_MAIN`, validado contra `tc6_xml_v201.xsd`)
- [fbd/multi-profile-drive.xml](fbd/multi-profile-drive.xml), [cfc/multi-profile-drive.drawio](cfc/multi-profile-drive.drawio), [sfc/multi-profile-drive.sfc](sfc/multi-profile-drive.sfc), [grafcet/multi-profile-drive.drawio](grafcet/multi-profile-drive.drawio)
- [trace.csv](trace.csv) e oráculo [oracles/run_027.py](../oracles/run_027.py)

```bash
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_027.py
```
