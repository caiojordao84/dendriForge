# MPY-003 · Controlo proporcional de exaustão por calibração ADC e saída PWM

| Ficheiro | Perfil |
|---|---|
| [calibration_core.py](calibration_core.py) | MCU-agnostic. Calibração linear de 2 pontos (`.5 V` → `0.0`, `3.0 V` → `1.`), *clamping*, conversão para `duty_u16` e simplificação por Euclides (`reduce_ratio`) |
| [mpy-003-pico-adc-pwm.py](mpy-003-pico-adc-pwm.py) | Raspberry Pi Pico (`GP26` via `adc.read_u16()`, `GP15` via `pwm.duty_u16()`) |
| [mpy-003-esp32-adc-pwm.py](mpy-003-esp32-adc-pwm.py) | ESP32 (`GPIO34` via `adc.read()` a 12 bits e `ATTN_11DB`, `GPIO18` via `pwm.duty_u16()`) |

## Calibração, *clamping* e racional reduzido

O transmissor opera com *live-zero* de `.5 V` (`0%`) a `3.0 V` (`100%`) numa referência `V_REF = 3.3e0 V`. Leituras abaixo de `.5 V` ativam `RANGE_UNDER` com `norm = 0.0` e `duty_u16 = 0`; leituras acima de `3.0 V` ativam `RANGE_OVER` com `norm = 1.` e `duty_u16 = 65535`. A razão de trabalho `duty_u16 / 65535` é reduzida por `reduce_ratio()` através do algoritmo de Euclides.

| Placa | Leitura ADC | `ADC_MAX` | Saída PWM | Frequência PWM | Pinos (`ADC` / `PWM`) |
|---|---|---|---|---|---|
| **Raspberry Pi Pico** | `adc.read_u16()` | `6.5535E4` (`65535`) | `pwm.duty_u16()` | `2.5e3` Hz (`2500` Hz) | `GP26` / `GP15` |
| **ESP32** | `adc.read()` (12 bits) | `4.095e3` (`4095`) | `pwm.duty_u16()` | `2.5e3` Hz (`2500` Hz) | `GPIO34` / `GPIO18` |

Os literais cobrem explicitamente as três grafias de vírgula flutuante pedidas: sem dígito inicial (`.5`), sem dígitos finais (`1.`) e notação científica em minúscula e maiúscula (`3.3e0`, `2.5e3`, `4.095e3`, `6.5535E4`).

## Verificação

O [oráculo de host](../oracles/mpy-003.py) valida compilação estrita, presença dos literais e APIs por placa, simplificação de frações em `reduce_ratio()`, limites `RANGE_UNDER`/`RANGE_OK`/`RANGE_OVER`, paridade física entre Pico (`read_u16()`) e ESP32 (`read()`), configuração `ATTN_11DB`/`WIDTH_12BIT`/`2500 Hz`, e temporização não bloqueante através de *wrap-around* de 30 bits. Para correr a suíte, siga o [procedimento do banco](../README.md#execução-dos-casos).

Veja o primeiro bloqueio registado para este caso. [Diagnósticos de importação para ASL](../README.md#importação-asl-dos-casos-mpy-001-a-mpy-018)
