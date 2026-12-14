# CPP-020 · Nó de sensores com configuração reutilizável

Nó de aquisição multicanal baseado em templates genéricos de classe e função,
instanciação aninhada (`>>`), *alias templates* e operadores literais
definidos pelo utilizador para configurar canais de temperatura (`int32_t`),
pressão (`int16_t`) e tensão (`uint16_t`) com a mesma lógica de filtragem,
histerese e detecção de falha.

| Ficheiro | Perfil |
|---|---|
| [cpp-020-template-sensor-node.cpp](cpp-020-template-sensor-node.cpp) | MCU-agnostic, com HAL para ADC, GPIO e relógio |
| [cpp-020-arduino-template-sensor-node.cpp](cpp-020-arduino-template-sensor-node.cpp) | Arduino Uno, com `analogRead(A0..A2)`, `digitalWrite(D8..D11)` e `millis` |

## Cobertura C++

- **Templates de classe e instanciação aninhada:** `RingFilter<T, WindowSize>`,
  `AlarmThresholds<T>`, `SensorChannel<SampleT, FilterT>`, alias template
  `FilteredChannel<T, N>` e `SensorNode<Ch0, Ch1, Ch2>` com fechamento `>>`
  em `SensorNode<SensorChannel<int32_t, RingFilter<int32_t, 4>>, ...>`.
- **Templates de função:** `clamp_value<T>`, `is_in_range<T>`,
  `scale_linear<OutT, InT>` e `feed_batch<ChannelT, N>` com dedução do tipo e
  tamanho do array.
- **Quatro classes de literais definidos pelo utilizador (`units::literals`):**
  - Inteiro: `_mV`, `_ms`
  - Ponto flutuante: `_C`, `_kPa`
  - Carácter: `_ch` (`'A'_ch` → `0`, `'B'_ch` → `1`, `'C'_ch` → `2`)
  - String: `_tag` (hash FNV-1a 32 bits em `constexpr`)

## Canais e pinos

Cada canal é amostrado a cada `20_ms` (`RingFilter` com janela de `4`
amostras) e sinaliza `SensorFault` após `3` leituras consecutivas fora da
gama válida (`raw > 1000` contagens).

| Canal | Tag / Pinos (host / Uno) | Tipo | Limiar baixo / alto / histerese | Saída de alarme |
|---|---|---|---|---|
| `'A'_ch` | `"TEMP"_tag` / `0` / `A0` | `int32_t` (0,1 °C) | `10.0_C` / `35.0_C` / `2.0_C` | `0` / `D8` (`PB0`) |
| `'B'_ch` | `"PRES"_tag` / `1` / `A1` | `int16_t` (0,1 kPa) | `40.0_kPa` / `140.0_kPa` / `5.0_kPa` | `1` / `D9` (`PB1`) |
| `'C'_ch` | `"VOLT"_tag` / `2` / `A2` | `uint16_t` (mV) | `2000_mV` / `4500_mV` / `150_mV` | `2` / `D10` (`PB2`) |
| Falha | Qualquer canal em `SensorFault` | `bool` | `3` amostras fora de escala | `3` / `D11` (`PB3`) |

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

O [oráculo de host](../oracles/cpp-020.cc) verifica em `static_assert` as
quatro classes de literais, testa `clamp_value`, `is_in_range`, `scale_linear`,
`feed_batch`, compara exactamente as mesmas amostras e transições de alarme
entre `SensorChannel<int32_t, ...>`, `SensorChannel<int16_t, ...>` e
`FilteredChannel<float, 4>`, e valida a execução periódica com *rollover* de
32 bits. O [executor Uno](../oracles/check_uno.py) compila a variante Arduino
em `gnu++11` padrão e verifica em `simavr` os alarmes, a histerese e a falha
por canal em `A0`–`A2` e `D8`–`D11`.

A validação via ASL e o round-trip no dendriForge ficam pendentes.
