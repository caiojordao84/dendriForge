# CPP-022 · Motor de inferência TinyML quantizada

Rede neuronal densa compacta (2 camadas, `8 -> 6 ReLU -> 4`) para manutenção preditiva acústica de motor AC, executada integralmente em aritmética inteira com sinal sem vírgula flutuante nem alocação dinâmica.

| Ficheiro | Perfil |
|---|---|
| [cpp-022-tinyml-inference.cpp](cpp-022-tinyml-inference.cpp) | MCU-agnostic, com HAL para GPIO e leitura de vectores `FeatureVector` |
| [cpp-022-arduino-tinyml-inference.cpp](cpp-022-arduino-tinyml-inference.cpp) | Arduino Uno (`-std=gnu++17`), recebe 8 bytes via `Serial` (`9600 bps`) e responde com 6 bytes + LEDs em `D8`–`D10` |

## Cobertura C++

- **`sizeof` e `alignof`:** orçamento de memória estática verificado em `ModelWeights` (`112` bytes: `w1 = 48`, `b1 = 24`, `w2 = 24`, `b2 = 16`) e alinhamento mínimo de 4 bytes em `FeatureVector`, `ModelWeights` e `InferenceResult`.
- **`static_assert`:** valida dimensões das tabelas (`sizeof(w1) == 48`, `sizeof(w2) == 24`, `sizeof(int8_t) == 1`), alinhamento mínimo (`alignof >= 4`) e limites de deslocamento (`SCALE_SHIFT_1`, `SCALE_SHIFT_2` em `[1, 15]`).
- **Atributos C++17:** `alignas(4)` nas estruturas e buffers, `[[nodiscard]]` em `requantize_round`, `clamp_relu_i8`, `clamp_i8`, `is_anomaly_class`, `classify_motor` e `run_inference`, e `[[maybe_unused]]` em constantes de orçamento e telemetria estática.
- **Tabelas estáticas `constexpr` e regra de arredondamento:** pesos, bias e os 4 *Golden Vectors* em Flash/ROM; acumulação em `int32_t` com promoção explícita (`static_cast<int32_t>`) e re-escalamento simétrico *Round-Half-Away-From-Zero* em `requantize_round()` (`SCALE_SHIFT_1 = 7`, `SCALE_SHIFT_2 = 7`).

## Pinos e protocolo Série (Arduino Uno)

| Sinal | Pino host / Uno | Registo AVR | Função |
|---|---|---|---|
| `CLASS_BIT0` | `8` / `D8` | `PB0` | Bit 0 da classe (`0..3`) |
| `CLASS_BIT1` | `9` / `D9` | `PB1` | Bit 1 da classe (`0..3`) |
| `ALERT_LED` | `10` / `D10` | `PB2` | Ativo em `Anomaly_1` (`1`) ou `Anomaly_2` (`2`) |
| `UART RX/TX` | `Serial` | `USART0` (`9600 8N1`) | Entrada: 8 bytes (`int8_t[8]`); saída: 6 bytes `[class_id, alert, y0, y1, y2, y3]` |

## *Golden Vectors*

| Vector | Classe esperada (`MotorClass`) | Alerta | *Logits* esperados `y[4]` |
|---|---|---|---|
| `GV_NORMAL` | `Normal` (`0`) | `false` | `{101, -10, -53, -46}` |
| `GV_ANOMALY_1` | `Anomaly_1` (`1`) | `true` | `{-31, 99, -15, -68}` |
| `GV_ANOMALY_2` | `Anomaly_2` (`2`) | `true` | `{-99, -12, 127, -67}` |
| `GV_NOISE` | `Noise` (`3`) | `false` | `{-8, -12, -11, 42}` |

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

O [oráculo de host](../oracles/cpp-022.cc) cobre os 11 cenários do enunciado: orçamento `sizeof`/`alignof` em `static_assert` e *runtime*, arredondamento positivo/negativo em `63`/`64` e `-63`/`-64`, ReLU e saturação da Camada 1 (`[0, 127]`), saturação simétrica da Camada 2 (`[-128, 127]`), os 4 *Golden Vectors* bit-a-bit (em `constexpr` e via `setup()`/`loop()` + GPIO), extremos `-128` e `127` sem *overflow*, e desempate determinístico em `classify_motor()`. O [executor Uno](../oracles/check_uno.py) compila a variante Arduino em `-std=gnu++17` e valida em `simavr` os 36 bytes de resposta UART e as transições em `PB0`–`PB2`.

A validação via ASL e o round-trip no dendriForge ficam pendentes.
