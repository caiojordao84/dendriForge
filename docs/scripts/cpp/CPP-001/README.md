# CPP-001 · Blink configurável

Controlador de LED com dois perfis de compilação seleccionados por directivas de
pré-processador e temporização mínima por fase medida a partir da transição
efectiva.

| Ficheiro | Perfil |
|---|---|
| [cpp-001-configurable-blink.cpp](cpp-001-configurable-blink.cpp) | MCU-agnostic, com HAL para GPIO e relógio |
| [cpp-001-arduino-blink.cpp](cpp-001-arduino-blink.cpp) | Arduino Uno, com `pinMode`, `digitalWrite` e `millis` |

## Perfis de compilação (`BLINK_ACTIVE_PROFILE`)

| Perfil | Macro | Pino (host / Uno) | Polaridade | Tempos (ligado / desligado) |
|---|---|---|---|---|
| `1` (padrão) | `BLINK_PROFILE_STANDARD` | `13U` / `LED_BUILTIN` (`D13`) | Activo em `HIGH` | 500 ms / 500 ms |
| `2` | `BLINK_PROFILE_INVERTED` | `2U` / `2U` (`D2`) | Activo em `LOW` | 200 ms / 800 ms |
| Qualquer outro | `#error` | — | — | Rejeitado em compilação |

## Cobertura léxica

Comentários de linha e de bloco, continuação de linha (`\`) em macros com
argumentos, `#include`, `#define`, `#ifndef`, `#if`/`#elif`/`#else`/`#endif`,
`#pragma message`, `#error`, além de `setup()` e `loop()` não bloqueantes.

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

O [oráculo de host](../oracles/cpp-001.cc) valida os perfis `1` e `2`, atrasos
de varrimento e *rollover* de 32 bits em `uptime_ms()`. O
[executor Uno](../oracles/check_uno.py) compila os perfis `1` e `2`, confirma a
rejeição negativa de `BLINK_ACTIVE_PROFILE=3` no `#error` e mede os instantes
de transição em `simavr`.

A importação para ASL no dendriForge falha no parser C++ com `ERR_TOML_SYNTAX`
na lista de inicialização de `g_blink`. [Resultados da importação](../resultados-4.2.md)
