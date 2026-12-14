# ST-025 — Célula de inspeção por visão artificial

## Objetivo

Controlar uma célula dual-MCU de inspeção visual e tração diferencial com continuidade direta com **CPP-025** e **MPY-025**:

- **Descodificação UART (`9600 8N1`, 6 bytes):** sincronismo `0xA5`, sequência `0..127` com avanço modular `(seq + 128 - last) MOD 128` válido em `1..63`, validade `0..1`, desvio codificado `offset + 63` em `[-63, +63]` (`left = -34`, `center = 0`, `right = +34`, quadros `blank`/`dark` com `valid = 0`) e dois *nibbles* CRC-8 (polinómio `0x07`, inicial `0x00`), incluindo o vetor de referência `A5 7F 01 61 01 05` (`seq = 127`, `valid = 1`, `offset = +34`). Tramas truncadas resincronizam no próximo `0xA5`; CRC inválido e sequências repetidas ou antigas não renovam o prazo de `300 ms`.
- **Filtro EMA e segurança:** média móvel exponencial em Q8 (`(3 * ema + sample) / 4`), exigência de `2` observações válidas e distância bruta `> 250 mm` para mover, redução para base PWM `64` (`<= 450 mm` bruta ou filtrada) versus `120` em cruzeiro e corte imediato em expiração de distância (`150 ms`), expiração UART (`300 ms`), leitura inválida ou distância `<= 250 mm`.

## Sondas e Vistas

- [st/vision-inspection.decl.st.inc](st/vision-inspection.decl.st.inc) e [st/vision-inspection.body.st.inc](st/vision-inspection.body.st.inc) -> [st/vision-inspection.st](st/vision-inspection.st)
- [st/probe_ref_null.st](st/probe_ref_null.st): sonda isolada de fronteira para `REF_TO`, `REF()`, `^` e `NULL` (preservada como `Foreign` no DendriForge)
- [ld/vision-inspection.ladder](ld/vision-inspection.ladder) e [ld/vision-inspection.xml](ld/vision-inspection.xml) (15 rungs em `NETWORK OB_MAIN`, validado contra `tc6_xml_v201.xsd`)
- [fbd/vision-inspection.xml](fbd/vision-inspection.xml), [cfc/vision-inspection.drawio](cfc/vision-inspection.drawio), [sfc/vision-inspection.sfc](sfc/vision-inspection.sfc), [grafcet/vision-inspection.drawio](grafcet/vision-inspection.drawio)
- [trace.csv](trace.csv) e oráculo [oracles/run_025.py](../oracles/run_025.py)

```bash
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_025.py
```
