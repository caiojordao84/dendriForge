# MPY-024 · Carro robô com ultrassons, servo e PWM

Controlador de navegação autónoma com sensor ultrassónico HC-SR04 (`machine.time_pulse_us`), varrimento lateral por servo (`50 Hz`) e tração diferencial em ponte H com escala PWM de 16 bits (`duty_u16`), tratamento de perda de eco e manobras de recuo/rotação.

| Ficheiro | Perfil |
|---|---|
| [robot_car_core.py](robot_car_core.py) | MCU-agnostic. Conversão inteira de eco (`58 µs/cm`), escala PWM para `duty_u16`, ângulos de servo (`500..2500 µs`), lógica de navegação e manobras de recuperação |
| [mpy-024-pico-ultrasonic-car.py](mpy-024-pico-ultrasonic-car.py) | Raspberry Pi Pico (`RP2040`). Captação com `time_pulse_us`, servo `50 Hz` e ponte H com comutação segura (*break-before-make*) por `setup()` e `loop()` |

## Mapeamento Pico, conversão inteira e navegação

| Sinal | Pino Pico | Parâmetro |
|---|---|---|
| Ultrassons `TRIG` / `ECHO` | `GP2` / `GP3` | Pulso `10 µs`, *timeout* `25_000 µs`, intervalo `MIN_PING_MS = 65 ms` |
| Ponte H esquerda (`IN1`/`IN2`/`PWM`) | `GP4` / `GP5` / `GP6` | `1000 Hz`, escala `0..65535` |
| Ponte H direita (`IN3`/`IN4`/`PWM`) | `GP7` / `GP8` / `GP9` | `1000 Hz`, escala `0..65535` |
| Servo (`50 Hz`, `500..2500 µs`) | `GP15` | Centro `90°` (`4915`), Esquerda `150°`, Direita `30°` |

- **Conversão inteira e *timeout*:** `echo_us_to_cm()` trata códigos negativos de *timeout* do `machine.time_pulse_us()` (`-2`/`-1`), `0` e leituras acima de `400 cm` (`23_200 µs`) como `DIST_INVALID_CM`, dividindo ecos válidos por `58` em aritmética inteira (`//`).
- **Decisão e segurança sem eco:** arranca parado; sem eco válido mantém paragem segura (ou reduz a `35 %` se perder eco pontualmente após leitura válida em marcha) e inicia varrimento ao fim de `MAX_MISSED_READS = 3`. Em obstáculo `< 25 cm`, varre `150°` e `30°` (`SERVO_SETTLE_MS = 250 ms`): roda `400 ms` a `60 %` para o lado mais livre, recua `300 ms` a `50 %` se ambos os lados estiverem `< 30 cm`, ou pára se ambos os ecos falharem.

## Verificação

```sh
python3 docs/scripts/micropython/oracles/mpy-024.py
python3 docs/scripts/micropython/oracles/run_lexical.py --mpy-cross /caminho/para/mpy-cross
```

O [oráculo de host](../oracles/mpy-024.py) confirma aritmética inteira sem `float`/`/` em `robot_car_core.py`, valida todas as conversões de pulso/ângulo/`duty_u16`, simula perda de eco no arranque e em marcha, espaçamento mínimo de `65 ms` entre disparos, desvio lateral, recuo em beco sem saída, ausência de condução simultânea na ponte H a cada evento GPIO e *rollover* de 30 bits. Para o protocolo geral, consulte o [procedimento do banco](../README.md#execução-dos-casos).

A validação via ASL no dendriForge fica pendente.
