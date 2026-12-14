# CPP-003 · Calibração de ADC com PWM

Controlador de calibração linear em dois pontos (`250..2750 mV` para
`0.0..3.3 V`) com saturação de faixa e quantização para ciclo útil PWM.

| Ficheiro | Perfil |
|---|---|
| [cpp-003-adc-pwm-calibration.cpp](cpp-003-adc-pwm-calibration.cpp) | MCU-agnostic, com HAL para ADC e PWM |
| [cpp-003-arduino-adc-pwm-calibration.cpp](cpp-003-arduino-adc-pwm-calibration.cpp) | Arduino Uno (`10-bit` ADC / `8-bit` PWM), com ramos para SAMD/RP2040 e ESP32 |

## Perfis de hardware

| Perfil | Pino ADC | Pino PWM | Resolução ADC / Referência | Resolução PWM |
|---|---|---|---|---|
| Host portátil | Canal `0` | Canal `1` | 12 bits (`4095`) / `5000 mV` | 10 bits (`1023`) |
| Arduino Uno (AVR) | `A0` | `D9` | 10 bits (`1023`) / `5000 mV` | 8 bits (`255`) |
| SAMD / RP2040 | `A0` | `D9` | 12 bits (`4095`) / `3300 mV` | 10 bits (`1023`) |
| ESP32 (core ≥ 3.x) | `36` (`ADC1`) | `25` | 12 bits (`analogReadResolution(12)`) | 10 bits (`analogWriteResolution(pin, 10)`) |

## Cobertura léxica

Tipos em ponto flutuante (`float`, `double`, `long double`), notação científica
(`1.0e-9L`, `5.0e-1f`, `1.0E+2f`), `static_cast` explícito, flags booleanas
(`under_range`, `over_range`, `output_enabled`) e arredondamento *half-up*.

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

O [oráculo de host](../oracles/cpp-003.cc) valida todas as **4096 amostras ADC**
contra a referência inteira independente e verifica as flags de fora de escala.
O [executor Uno](../oracles/check_uno.py) aplica 1,5 V em `A0` e confirma a
leitura ADC (`305..308/1023`) e o registo `OCR1A` (`127..128/255`) em `simavr`.

A importação para ASL no dendriForge falha no parser C++ com `ERR_TOML_SYNTAX`
na lista de inicialização de `g_cal`. [Resultados da importação](../resultados-4.2.md)
