# MPY-004 · Temporizadores cíclicos IEC (`TON` / `TOF` / `TP`) em cabine de pintura

| Ficheiro | Perfil |
|---|---|
| [timers_core.py](timers_core.py) | MCU-agnostic. Funções de aritmética de 30 bits (`ticks_diff`, `ticks_add`), classes IEC (`TP`, `TON`, `TOF` derivadas de `IecTimer`) e `PaintBoothController` |
| [mpy-004-paint-booth-timers.py](mpy-004-paint-booth-timers.py) | Adaptador de placa (`GP14`–`GP18`) com leitura não bloqueante em `time.ticks_ms()` e saída segura em `0` |

## Encadeamento e regras IEC 61131-3

| Temporizador / Tag | `PT` (ms) | Subida de `Q` | Descida / Cancelamento | Saturação de `ET` |
|---|---|---|---|---|
| `TP` (`Warning_Horn`) | `2_000` | Flanco ascendente de `IN` | Após `2_000 ms`; não cancela nem re-dispara durante o pulso | `2_000 ms` com `IN = True` |
| `TON` (`Spray_Pump`) | `3_000` | Após `3_000 ms` contínuos | Imediata se `IN = False` (`ET = 0`) | `3_000 ms` com `IN = True` |
| `TOF` (`Exhaust_Fan`) | `5_000` | Imediata quando bomba liga | Após `5_000 ms` contínuos de bomba desligada (cancela se religar) | `5_000 ms` com `IN = False` |

- **Precedência de segurança:** `Emergency_Stop` (contacto físico **NC**, `LOW` = fechado/normal em `GP15` com `PULL_UP`) corta imediatamente `Warning_Horn` e `Spray_Pump` quando aberto, mantendo apenas o pós-ciclo de `5_000 ms` no extrator (`TOF`).
- **Aritmética modular de 30 bits:** `ticks_diff` aplica explicitamente `((now_ms - start_ms + TICKS_HALF) & TICKS_MAX) - TICKS_HALF` (`TICKS_MAX = 0x3FFF_FFFF`), e os temporizadores param a contagem ao atingir `PT` para evitar novo *wrap* após 12,4 dias contínuos.

## Pinagem

| Sinal | Pino | Direção / Polaridade |
|---|---|---|
| `Start_Cmd` | `GP14` | `Pin.IN, Pin.PULL_UP` (`LOW` = ativo) |
| `Emergency_Stop` (NC) | `GP15` | `Pin.IN, Pin.PULL_UP` (`LOW` = normal, `HIGH` = emergência) |
| `Warning_Horn` | `GP16` | `Pin.OUT, value=0` |
| `Spray_Pump` | `GP17` | `Pin.OUT, value=0` |
| `Exhaust_Fan` | `GP18` | `Pin.OUT, value=0` |

## Verificação

O [oráculo de host](../oracles/mpy-004.py) valida as três classes (`TP`, `TON`, `TOF`) em fronteiras exatas de sub-milissegundo, cancelamento antes de `PT`, não re-disparo em `TP`, saturação de `ET` acima de `TICKS_HALF` (`+600_000_000 ms`), precedência de `Emergency_Stop` e sequência completa encadeada através do *rollover* de 30 bits (`0x3FFF_FFFF -> 0`). Para executar, siga o [procedimento do banco](../README.md#execução-dos-casos).

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
