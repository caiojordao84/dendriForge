# CPP-026 · Nó ESPHome de rega e telemetria

Nó ESPHome estruturado como componente C++ (`PollingComponent`), adaptadores de entrada/saída, gestão de *callbacks* (`CallbackManager`), classes polimórficas com `override`/`final` e integração com biblioteca externa de sensor ambiental I²C (`ext_sensor::EnvSensorDriver` com CRC-8 SHT3x).

| Ficheiro / Módulo | Papel |
|---|---|
| [components/env_sensor_lib.hpp](components/env_sensor_lib.hpp) | Biblioteca externa desacoplada via `ext_sensor::ITransport` com validação CRC-8 (`0x31`) e conversão de temperatura/humidade |
| [components/esphome_adapter.hpp](components/esphome_adapter.hpp) | Camada adaptadora compatível com a API ESPHome (`PollingComponent`, `Sensor`, `BinarySensor`, `Switch`, `CallbackManager`), alternável via `-DUSE_ESPHOME` |
| [components/irrigation_component.hpp](components/irrigation_component.hpp) / [irrigation_component.cpp](components/irrigation_component.cpp) | `IrrigationTelemetryNode final`, `EnvSensorAdapter final`, `ValveSwitch final` e interfaces `ISensorPort`, `IActuatorPort`, `IClockPort` |
| [cpp-026-esphome-irrigation.cpp](cpp-026-esphome-irrigation.cpp) | Ponto de entrada portátil (MCU-agnostic) com HAL determinístico |
| [cpp-026-esp32-esphome-irrigation.cpp](cpp-026-esp32-esphome-irrigation.cpp) | Alvo ESP32 (`Wire` I²C em `0x44`, ADC1 em `GPIO34`, `GPIO27`/`GPIO25`/`GPIO26`, telemetria JSON por `Serial`) |
| [esphome_node.yaml](esphome_node.yaml) | Manifesto de referência ESPHome ligando o componente e as entidades |

## Cobertura C++ e arquitetura

- **Componente e ciclo ESPHome:** `IrrigationTelemetryNode final : public esphome::PollingComponent` com intervalo configurável (`1000 ms`), `setup() override` e `update() override`.
- **Adaptadores e biblioteca externa:** `HalI2cTransport` / `Esp32I2cTransport` (`ext_sensor::ITransport`), `EnvSensorAdapter final : public ISensorPort` combinando leitura I²C SHT3x (`EnvSensorDriver`), ADC capacitivo do solo e bóia do reservatório.
- **Callbacks e observabilidade:** registo e disparo deduplicado de entidades (`Sensor`, `BinarySensor`, `ValveSwitch`) e alarme consolidado (`CallbackManager<void(AlarmCode, bool)>`).
- **Intertravamentos e histerese:** abertura da válvula abaixo de `30%`, retenção na banda `[30%, 55%)`, fecho em `>= 55%`, bloqueio térmico por geada (`<= 4,0 °C` liga / `>= 6,0 °C` limpa), corte imediato com reservatório vazio, *debounce* de falha de sensor (`2` erros consecutivos de CRC-8, NACK I²C ou ADC fora de `[100, 4000]`) e *watchdog* contínuo de `30 s` seguro perante *rollover* de `32` bits.

## Pinagem ESP32

| Sinal | Pino ESP32 | Interpretação |
|---|---|---|
| Sensor SHT3x (I²C `0x44`) | `GPIO21` (`SDA`) / `GPIO22` (`SCL`) | Quadro de 6 bytes com dois CRC-8 (`0x31`) |
| Humidade do solo (ADC) | `GPIO34` (`ADC1`) | Gama válida `100..4000` (`3200` = seco `0%`, `1200` = húmido `100%`) |
| Bóia de nível mínimo | `GPIO27` (`INPUT_PULLUP`) | `LOW` = nível OK, `HIGH` = reservatório baixo |
| Eletroválvula | `GPIO25` | Saída digital (`HIGH` = aberta) |
| LED de alarme | `GPIO26` | Saída digital (`HIGH` = qualquer alarme ativo) |

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 -B docs/scripts/cpp/oracles/check_cpp026_esp32.py
```

O [oráculo de host](../oracles/cpp-026.cc) verifica a histerese de humidade e temperatura, rejeição de comando manual durante alarmes, corrupção de CRC-8 e falha I²C da biblioteca externa, leituras ADC fora de gama, *watchdog* de `30 s` através do *rollover* de `uint32_t` e equivalência exata do traço de *callbacks* em duas instâncias independentes. O [verificador ESP32](../oracles/check_cpp026_esp32.py) compila todos os módulos para `esp32:esp32:esp32` com `Wire.h`.

A validação via ASL e o round-trip no dendriForge ficam pendentes.
