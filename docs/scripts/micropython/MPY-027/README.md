# MPY-027 · Portabilidade entre ESP32, Pico e Uno (HAL)

Controlador com seleção automática por `sys.platform` ou perfil explícito.
O Pico e o ESP32 têm adaptadores de placa em MicroPython. O perfil Uno
representa as escalas AVR na simulação de bancada. O sketch para o Uno
físico está no [CPP-027](../../cpp/CPP-027/README.md).

| Ficheiro | Papel |
|---|---|
| [platform_hal.py](platform_hal.py) | Perfis `TargetProfile` para `"uno"`, `"esp32"` e `"pico"` via `sys.platform` ou configuração |
| [timer_core.py](timer_core.py) | Temporização de `10 ms` com relógio modular e sinalização de `Timer` |
| [controller_core.py](controller_core.py) | Núcleo `PortableController`, banda morta `< 50‰`, rampa `100‰/tick`, inversão segura por zero e escalas inteiras |
| [mpy-027-portable-controller.py](mpy-027-portable-controller.py) | Adaptador de placa (`ADC`, `Pin`, `PWM`, `Timer`) comum aos 3 perfis |

## Escalas, capacidade de PWM e pinos por alvo

Os três perfis executaram a **mesma sequência lógica** na simulação, com
escala de `0..1000‰`, rampa, inversão e falha. O adaptador zera o PWM
antes de comutar a direção e desliga o temporizador e o PWM em `deinit()`.
O ESP32 usa `Timer(0)` e o Pico usa o temporizador virtual `Timer(-1)`.
O relógio modular espaça as atualizações em pelo menos 10 ms, mesmo se
uma notificação do temporizador chegar mais cedo.
[Temporizadores do ESP32](https://docs.micropython.org/en/v1.29.0/esp32/quickref.html#timers) · [Temporizadores MicroPython](https://docs.micropython.org/en/v1.29.0/library/machine.Timer.html)

| Alvo | `sys.platform` | ADC / `Vref` | PWM / Freq | Canais máx. | Pinos (`ADC` / `EN` / `REV` / `DIR` / `PWM` / `FLT`) |
|---|---|---|---|---|---|
| **Uno** | `avr` | `10` bits (`0..1023`) / `5,0 V` | `8` bits (`0..255`, `50% = 128`) / `490 Hz` | `6` | `0` / `2` / `3` / `8` / `9` / `10` |
| **ESP32** | `esp32` | `12` bits (`0..4095`, `adc.read()`) / `3,3 V` | `10` bits (`0..1023`, `50% = 512`) / `5 kHz` | `16` | `34` / `27` / `32` / `26` / `25` / `14` |
| **Pico (`RP2040`)** | `rp2` | `12` bits (`read_u16() >> 4`) / `3,3 V` | `12` bits (`0..4095`, `50% = 2048`) / `20 kHz` | `16` | `26` / `14` / `13` / `16` / `15` / `17` |

## Verificação

```sh
python3 docs/scripts/micropython/oracles/mpy-027.py
python3 docs/scripts/micropython/oracles/run_lexical.py --mpy-cross /caminho/para/mpy-cross
python3 docs/scripts/micropython/oracles/run_native.py --micropython /caminho/para/micropython --case MPY-027
```

O [oráculo de host](../oracles/mpy-027.py) valida seleção por `sys.platform`, rejeição de canal PWM `>= 6` no Uno versus aceitação até `15` em ESP32/Pico, escalas físicas de `50%` (`128`/`512`/`2048`) e `100%` (`255`/`1023`/`4095`), sequência lógica idêntica entre os três alvos sobre `machine.Timer` e *rollover* de 30 bits, além de ausência de `float`/`/` no núcleo. Para o protocolo geral, consulte [Execução dos casos](../README.md#execução-dos-casos).

As três configurações correram no port Unix 1.29.0 com ADC, PWM e
temporizadores simulados. A importação ASL devolveu `ERR_TOML_SYNTAX`
ao encontrar `Ident("is")` onde o parser esperava `)`.
