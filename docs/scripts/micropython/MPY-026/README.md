# MPY-026 · Nó assíncrono de telemetria e rega (`uasyncio`)

Nó MicroPython assíncrono com tarefas concorrentes em `uasyncio` (`poll_task` e `watchdog_task`), adaptador de sensor ambiental externo I²C compatível com SHT3x (CRC-8 `0x31`), entidades observáveis com *callbacks* deduplicados, histerese de humidade e geada, *debounce* de falhas e *watchdog* de hardware (`machine.WDT`).

| Ficheiro | Perfil |
|---|---|
| [sht3x_driver.py](sht3x_driver.py) | MCU-agnostic. Driver SHT3x (`0x44`) com cálculo CRC-8 (`0x31`), descodificação inteira em décimos (`°C`/`%`) e abstração de transporte I²C |
| [async_irrigation_core.py](async_irrigation_core.py) | MCU-agnostic. `AsyncIrrigationNode`, `Entity`, `CallbackRegistry`, tarefas `async`/`await` e segurança contínua de `30 s` sobre anel de 30 bits |
| [mpy-026-pico-async-irrigation.py](mpy-026-pico-async-irrigation.py) | Raspberry Pi Pico (`RP2040`). `I2C0` (`0x44`), ADC do solo (`GP26`), bóia `PULL_UP` (`GP14`), eletroválvula/LED (`GP15`/`GP16`) e `WDT(timeout=8000)` |

## Pinagem Pico e regras de segurança

| Sinal | Pino Pico | Regra |
|---|---|---|
| Sensor SHT3x (`0x44`, `400 kHz`) | `GP4` (`SDA`) / `GP5` (`SCL`) | Dois bytes CRC-8 (`0x31`); geada ativa `<= 4.0 °C` (`40`), limpa `>= 6.0 °C` (`60`) |
| Humidade do solo (`12-bit`) | `GP26` (`ADC0`) | Gama `[100..4000]` (`3200 = 0%`, `1200 = 100%`); liga `< 30%`, desliga `>= 55%` |
| Bóia do reservatório | `GP14` (`PULL_UP`) | `LOW` = OK, `HIGH` = reservatório vazio (`ALARM_TANK_LOW`) |
| Eletroválvula / Alarme / `WDT` | `GP15` / `GP16` / `WDT` | A primeira amostra inválida fecha a válvula. Duas falhas consecutivas sinalizam `SENSOR_FAULT` |

O perfil espera 15 ms entre o comando SHT3x `0x2400` e a leitura, com o
sensor alimentado a 3,3 V. No modo assíncrono, a espera cede o controlo
às outras tarefas. O limite de abertura contínua é de 30 s. O watchdog de
hardware de 8 s recebe alimentação enquanto a amostragem progride. Se o
último ciclo concluído tiver pelo menos 2 s, a tarefa de supervisão fecha
a válvula e suspende a alimentação do watchdog. [Ficha técnica Sensirion, tabelas de temporização](https://storage.googleapis.com/com-sensirion-headless-stage/documents/213E6A3B/63A5A569/Datasheet_SHT3x_DIS.pdf#page=7)

## Execução no Pico

Copie os módulos auxiliares e o perfil Pico como `fixture.py`. Para
executar a aquisição e a supervisão em tarefas concorrentes, use em
`main.py`:

```python
import asyncio
import fixture

fixture.setup()
asyncio.run(fixture.run_async())
```

O lançador comum com `fixture.loop()` também permite fazer varrimentos
síncronos, com a espera de conversão dentro do ciclo em que lê o sensor.

## Verificação

```sh
python3 docs/scripts/micropython/oracles/mpy-026.py
python3 docs/scripts/micropython/oracles/run_lexical.py --mpy-cross /caminho/para/mpy-cross
python3 docs/scripts/micropython/oracles/run_native.py --micropython /caminho/para/micropython --case MPY-026
```

O [oráculo de host](../oracles/mpy-026.py) valida `async def`/`await`, CRC-8 SHT3x, calibração do solo, histerese de humidade e temperatura, corte por reservatório vazio, *debounce* de falha (`bad CRC` + `I2C NACK`), bloqueio de comando manual sob alarme, *timeout* contínuo de `30 s` através do *rollover* de 30 bits, alimentação periódica do `WDT` e equivalência exata do traço de *callbacks* em execuções independentes. Para o protocolo geral, consulte [Execução dos casos](../README.md#execução-dos-casos).

O teste no port Unix 1.29.0 usa o `asyncio` do MicroPython e I/O simulado.
Cobre o tempo de conversão, a supervisão de uma amostragem parada e o
fecho da válvula quando a tarefa de polling falha. A importação ASL
devolveu `ERR_TOML_SYNTAX` ao encontrar `Star` num parâmetro.
