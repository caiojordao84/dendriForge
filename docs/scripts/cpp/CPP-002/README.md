# CPP-002 · Telemetria de encoder em quadratura

Controlador de encoder em quadratura com contagem com saturação em 16 bits
com sinal e publicação periódica de tramas binárias de 8 bytes por UART.

| Ficheiro | Perfil |
|---|---|
| [cpp-002-encoder-telemetry.cpp](cpp-002-encoder-telemetry.cpp) | MCU-agnostic, com HAL para deltas, envio sem bloqueio e relógio |
| [cpp-002-arduino-encoder-telemetry.cpp](cpp-002-arduino-encoder-telemetry.cpp) | Arduino Uno, com interrupção externa em `D2` (`RISING`), `D3`, `ATOMIC_BLOCK` e `Serial` |

## Cobertura léxica

Inteiros de largura fixa (`int8_t` a `uint64_t`), quatro bases (decimal,
hexadecimal `0xAAU`, binária `0b0000'0001U`, octal `07'55U`), separadores de
dígitos C++14 (`115'200UL`, `-32'768L`), sufixos (`U`, `L`, `UL`, `LL`, `ULL`) e
literais de fronteira (`-128`, `INT32_MAX`, `UINT64_MAX`).

## Protocolo e comportamento

- **Captura e publicação desacopladas:** `apply_pulse_delta()` acumula em
  `[-32768, 32767]` e actualiza `total_pulses` saturado em `UINT64_MAX`. A
  publicação envia tramas a cada `PUBLISH_INTERVAL_MS` (`5 ms`) a `115200` baud.
- **Trama de 8 bytes:** `[0xAA, flags, pos[31..24], pos[23..16], pos[15..8], pos[7..0], last_delta, xor_checksum]`.
- **Pinos no Uno:** `ENC_PIN_A = D2` (interrupção `RISING`), `ENC_PIN_B = D3`,
  ambos com `INPUT_PULLUP`.

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

A variante Arduino requer `-std=gnu++14` no Uno por causa dos separadores de
dígitos. O [oráculo de host](../oracles/cpp-002.cc) valida repouso, saturação em
`+32767` e `−32768`, conversão de `−128`, saturação de `total_pulses` e
*checksum* byte a byte. O [executor Uno](../oracles/check_uno.py) injecta 400
bordas em 40 ms e confirma a posição final `+400` em `simavr`.

A importação para ASL no dendriForge falha no parser C++ com `ERR_TOML_SYNTAX`
na lista de inicialização de `g_enc`. [Resultados da importação](../resultados-4.2.md)
