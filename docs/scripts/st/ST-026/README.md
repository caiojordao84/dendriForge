# ST-026 — Estação de dosagem química assíncrona

## Objetivo

Controlar uma estação assíncrona de dosagem/rega com protocolo I²C SHT3x (`0x44`, espera não bloqueante de `15 ms` entre comando `0x2400` e leitura), dupla validação **CRC-8** (polinómio `0x31`, inicial `0xFF`), calibração analógica `[100..4000]` (`3200 = 0%`, `1200 = 100%`), histerese de concentração/humidade (`< 30%` abre, `[30%, 55%)` retém, `>= 55%` fecha), bloqueio térmico por geada (`<= 4,0 °C` liga / `>= 6,0 °C` limpa), corte imediato por reservatório vazio (`TankLow`), rejeição de comando manual sob alarme (`ManualRejected`), *debounce* de falha de sensor (`1.º` erro fecha válvula, `2.º` consecutivo ativa `SensorFault`), limite contínuo de abertura (`30 000 ms`) e supervisão por *watchdog* (`2000 ms` com suspensão de `WdtFeed`), mantendo continuidade direta com **CPP-026** e **MPY-026**.

## Sondas e Vistas

- [st/chemical-dosing.decl.st.inc](st/chemical-dosing.decl.st.inc) e [st/chemical-dosing.body.st.inc](st/chemical-dosing.body.st.inc) -> [st/chemical-dosing.st](st/chemical-dosing.st)
- [st/probe_var_external.st](st/probe_var_external.st): sonda isolada de fronteira para `VAR_EXTERNAL` (`ERR_TOML_SYNTAX` no DendriForge, aceite no RuSTy)
- [ld/chemical-dosing.ladder](ld/chemical-dosing.ladder) e [ld/chemical-dosing.xml](ld/chemical-dosing.xml) (30 rungs em `NETWORK OB_MAIN`, validado contra `tc6_xml_v201.xsd`)
- [fbd/chemical-dosing.xml](fbd/chemical-dosing.xml), [cfc/chemical-dosing.drawio](cfc/chemical-dosing.drawio), [sfc/chemical-dosing.sfc](sfc/chemical-dosing.sfc), [grafcet/chemical-dosing.drawio](grafcet/chemical-dosing.drawio)
- [trace.csv](trace.csv) e oráculo [oracles/run_026.py](../oracles/run_026.py)

```bash
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_026.py
```
