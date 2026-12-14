# CPP-011 · Rega por sensor capacitivo

Controlador de irrigação com sensor capacitivo de umidade do solo, leitura
ADC, calibração pontual e histerese. Liga a bomba ao cruzar o limiar seco,
desliga no limiar húmido e bloqueia a bomba se o sensor estiver avariado.

| Ficheiro | Perfil |
|---|---|
| [cpp-011-capacitive-irrigation.cpp](cpp-011-capacitive-irrigation.cpp) | MCU-agnostic, com HAL para ADC e bomba |
| [cpp-011-arduino-capacitive-irrigation.cpp](cpp-011-arduino-capacitive-irrigation.cpp) | Arduino Uno, com `analogRead` e `digitalWrite` |

## Cobertura léxica

| Recurso | Uso no código |
|---|---|
| **`const`** | Parâmetros de função não modificáveis (`uint16_t raw`, `uint32_t now_ms`) |
| **`constexpr`** | Todos os limiares, constantes de calibração e tempos (`DRY_THRESHOLD`, `CAL_DRY_COUNTS`, `READ_PERIOD_MS`, etc.) |
| **Referências** | `IrrigationState& st` passado por referência para `update_irrigation` |
| **Calibração ADC** | `calibrate_moisture()` mapeia contagens brutas para percentagem via dois pontos (seco/húmido) |
| **Histerese** | Limiar seco (liga bomba) e limiar húmido (desliga bomba) impedem oscilação |

## Comportamento

- **Solo seco** (humidade < 50 %): bomba liga.
- **Solo húmido** (humidade >= 80 %): bomba desliga.
- **Sensor avariado** (contagens < 10 ou > 1010): bomba desliga, conta falhas consecutivas.
- **Tempo máximo de bomba**: lockout de segurança após `PUMP_MAX_ON_MS`.
- **Tempo mínimo de bomba**: impede desligar demasiado cedo após ligar.

## Compilar e testar

Execute na raiz do repositório.

```sh
g++ -std=c++17 -pedantic-errors -Wall -Wextra -o /tmp/cpp-011 docs/scripts/cpp/oracles/cpp-011.cc
/tmp/cpp-011
mkdir -p /tmp/cpp-011-sketch && : > /tmp/cpp-011-sketch/cpp-011-sketch.ino && cp docs/scripts/cpp/CPP-011/cpp-011-arduino-*.cpp /tmp/cpp-011-sketch/
arduino-cli compile -b arduino:avr:uno /tmp/cpp-011-sketch
```

O oráculo de host verifica calibração, deteção de falha do sensor, histerese
(seco/húmido), gate de período de leitura, tempo máximo e mínimo de bomba.

[Oráculo de host](../oracles/cpp-011.cc)

## Estado

Compilação nativa e para Uno passam. Validação via ASL e round-trip no
dendriForge ficam pendentes.
