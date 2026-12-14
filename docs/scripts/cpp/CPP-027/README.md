# CPP-027 · Portabilidade de controlador entre Uno, ESP32 e Pico

Controlador portátil entre **Arduino Uno (`AVR`)**, **ESP32 (`LEDC`)** e **Raspberry Pi Pico (`RP2040`)**, exercitando macros de plataforma, sketch multi-aba `.ino`, diretivas condicionais (`defined`, `__has_include`, `#error`), `#`, `##`, macros variádicas, `#undef`, `_Pragma`, diretiva nula (`#`), ligações (`extern "C"`, `extern`, `static`) e API portátil de temporização não bloqueante (`PlatformTimer`).

| Ficheiro / Pasta | Papel |
|---|---|
| [core/platform_config.h](core/platform_config.h) | Macros de alvo (`Uno`/`ESP32`/`Pico`), `__has_include`, `#error`, `_Pragma`, `#undef`, `#`, `##`, variádica, `extern "C"` e `extern` |
| [core/timer_api.hpp](core/timer_api.hpp) | Temporizador periódico portátil `ctrl::PlatformTimer` (`10 ms`, seguro no *rollover* de 32 bits) |
| [core/controller_core.hpp](core/controller_core.hpp) / [controller_core.cpp](core/controller_core.cpp) | `PortableController`, funções `extern "C"` (`ctrl_adc_to_permille`, `ctrl_scale_duty_raw`) e auxiliar `static` |
| [cpp-027-portable-controller.cpp](cpp-027-portable-controller.cpp) | Ponto de entrada MCU-agnostic com HAL |
| [cpp-027-arduino-portable-controller.cpp](cpp-027-arduino-portable-controller.cpp) | Ponto de entrada Arduino (AVR/ESP32/RP2040) usado em `check_uno.py` |
| [sketch/CPP_027.ino](sketch/CPP_027.ino) · [10_platform_hal.ino](sketch/10_platform_hal.ino) · [20_diagnostics.ino](sketch/20_diagnostics.ino) | Sketch Arduino multi-aba (concatenação de abas `.ino`, geração automática de protótipos e partilha de `g_ctrl_tick_count`) |

## Escalas, capacidade de PWM e pinos por alvo

Todos os alvos executam a **mesma sequência lógica** em milésimos (`0..1000‰`, banda morta `< 50‰`, rampa de `100‰` por *tick* de `10 ms`, desaceleração até `0` antes de inverter sentido e corte imediato por falha ou ADC fora de escala), adaptando as escalas físicas, frequência e capacidade de canais:

| Alvo | Macro | ADC / Ref | PWM / Freq | Canais PWM máx. | Pinos (`ADC` / `EN` / `REV` / `DIR` / `PWM` / `FLT`) |
|---|---|---|---|---|---|
| **Arduino Uno** | `CTRL_TARGET_UNO` / `ARDUINO_ARCH_AVR` | `10` bits (`0..1023`) / `5,0 V` | `8` bits (`0..255`, `50%` = `128`) / `490 Hz` | `6` | `A0` / `D2` / `D3` / `D8` / `D9` / `D10` |
| **ESP32** | `CTRL_TARGET_ESP32` / `ARDUINO_ARCH_ESP32` | `12` bits (`0..4095`) / `3,3 V` | `10` bits (`0..1023`, `50%` = `512`) / `5 kHz` | `16` | `34` / `27` / `32` / `26` / `25` / `14` |
| **RP2040 Pico** | `CTRL_TARGET_PICO` / `ARDUINO_ARCH_RP2040` | `12` bits (`0..4095`) / `3,3 V` | `12` bits (`0..4095`, `50%` = `2048`) / `20 kHz` | `16` | `26` / `14` / `13` / `16` / `15` / `17` |

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
python3 -B docs/scripts/cpp/oracles/check_cpp027_targets.py
```

- O [oráculo de host](../oracles/cpp-027.cc) compila e executa os três perfis (`CTRL_TARGET_UNO=1`, `CTRL_TARGET_ESP32=1`, `CTRL_TARGET_PICO=1`), validando a sequência lógica idêntica, escalas de `50%` (`128` / `512` / `2048`) e `100%` (`255` / `1023` / `4095`), rejeição de canal PWM `>= 6` no Uno versus aceitação até `15` em ESP32/Pico, inversão segura após rampa a zero, falha imediata, *rollover* de 32 bits e macros `#`/`##`/variádicas/`extern "C"`.
- O [executor Uno](../oracles/check_uno.py) e o [verificador multi-aba](../oracles/check_cpp027_targets.py) validam em `simavr` o sketch único e o sketch multi-aba para Uno (`OCR1A = 128`, atraso de inversão em `PB0`, corte imediato em `PB2`), compilam o sketch multi-aba para `esp32:esp32:esp32` e verificam o `#error` em alvos inválidos/conflituantes. *(Nota: o core nativo `RP2040` não está instalado localmente, pelo que o perfil Pico é validado no oráculo de host com `-DCTRL_TARGET_PICO=1`.)*

A validação via ASL e o round-trip no dendriForge ficam pendentes.
