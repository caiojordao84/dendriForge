# CPP-005 · Debounce de botão e contagem de cliques

Filtro de *debounce* determinístico por subtração sem sinal em `uint32_t`,
contagem de cliques por borda estável e indicador LED não bloqueante com fila
de eventos pendentes.

| Ficheiro | Perfil |
|---|---|
| [cpp-005-button-debounce-clicks.cpp](cpp-005-button-debounce-clicks.cpp) | MCU-agnostic, com HAL para GPIO e relógio |
| [cpp-005-arduino-button-debounce-clicks.cpp](cpp-005-arduino-button-debounce-clicks.cpp) | Arduino Uno, com `INPUT_PULLUP`, `digitalRead` e `millis` |

## Parâmetros e pinos

- **Botão:** `PIN_BUTTON = 5U` (`D5`, ligado ao GND com `INPUT_PULLUP` no Uno;
  pressionado em `LOW`).
- **Indicador LED:** `PIN_LED_EVENT = 13U` (`LED_BUILTIN` / `D13` no Uno).
- **Tempos:** `DEBOUNCE_MS = 50 ms`; cada evento confirmado mantém o LED ligado
  por `LED_ON_MS = 100 ms` seguido de intervalo `LED_GAP_MS = 50 ms`, com fila
  limitada a `MAX_PENDING_EVENTS = 16`.

## Cobertura léxica

Incremento e decremento pré-fixado e pós-fixado (`++btn.click_count`,
`btn.bounce_rejects++`, `g_next_event_id++`, `btn.led_phases--`), referências
de *lvalue* (`ButtonState&`, `uint32_t& out_event_id`) e aritmética sem sinal
segura contra *rollover* de 32 bits.

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

O [oráculo de host](../oracles/cpp-005.cc) verifica rejeição de ressalto atravessando
o *wrap* de 32 bits, um único evento por pressão estável e fila de eventos. O
[executor Uno](../oracles/check_uno.py) injecta ressaltos em `D5` e valida o
pulso único de `~100 ms` em `D13` no `simavr`.

A importação para ASL no dendriForge falha no parser C++ com `ERR_TOML_SYNTAX`
na lista de inicialização de `g_btn`. [Resultados da importação](../resultados-4.2.md)
