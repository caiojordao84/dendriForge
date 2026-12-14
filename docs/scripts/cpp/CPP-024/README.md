# CPP-024 · Carro robô com ultrassons, servo e ponte H

Controlador de navegação autónoma com sensor ultrassónico (HC-SR04), varrimento
lateral por servo motor (`50 Hz`) e tracção diferencial em ponte H com
escalonamento de PWM, detecção de perda de eco e manobras de recuperação.

| Ficheiro | Perfil |
|---|---|
| [cpp-024-ultrasonic-servo-robot-car.cpp](cpp-024-ultrasonic-servo-robot-car.cpp) | MCU-agnostic, com HAL para `pulse_in_us`, servo e PWM |
| [cpp-024-arduino-ultrasonic-servo-robot-car.cpp](cpp-024-arduino-ultrasonic-servo-robot-car.cpp) | Arduino Uno (`Servo.h` + `pulseIn`) e perfil ESP32 (`3.x`) |

## Mapeamento de pinos e parâmetros

| Função | Host portátil | Arduino Uno | ESP32 Dev Module |
|---|---|---|---|
| Ultrassons `TRIG` / `ECHO` | `2` / `3` | `D2` / `D3` | `18` / `19` |
| Servo (`500..2500 µs`) | Canal `0` | `D9` | `23` |
| Ponte H esquerda (`IN1`/`IN2`/`PWM`) | `4` / `5` / ch `1` | `D4` / `D5` / `D6` | `25` / `26` / `33` |
| Ponte H direita (`IN3`/`IN4`/`PWM`) | `6` / `7` / ch `2` | `D7` / `D8` / `D11` | `27` / `32` / `13` |

- **Ultrassons:** intervalo mínimo entre disparos `MIN_PING_MS = 65 ms`, *timeout*
  `US_ECHO_TIMEOUT_US = 25'000 µs`, conversão por `58 µs/cm` (alcance máximo `400 cm`).
- **Decisão:** obstáculo `< 25 cm` ou `MAX_MISSED_READS = 3` falhas consecutivas
  iniciam varrimento esquerda (`150°`) e direita (`30°`) com `SERVO_SETTLE_MS = 250 ms`.
  Manobra de rotação dura `TURN_DURATION_MS = 400 ms` a `60 %`; cruzeiro usa `75 %`
  (ou `35 %` cauteloso apenas após leitura válida com perda pontual).

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

No Uno exige `-std=gnu++14` e a biblioteca `Servo`. O
[oráculo de host](../oracles/cpp-024.cc) valida escala do servo, arranque sem
eco, perda após leitura válida, recuperação e obstáculo a `20 cm`. O
[executor Uno](../oracles/check_uno.py) verifica em `simavr` o espaçamento
mínimo entre disparos (`> 60 ms`), motores parados sem eco e avanço a `75 %`
(`OCR0A = OCR2A = 191`) com eco válido.

A importação para ASL no dendriForge falha no parser C++ com `ERR_TOML_SYNTAX`
na lista de inicialização de `g_bot`. [Resultados da importação](../resultados-4.2.md)
