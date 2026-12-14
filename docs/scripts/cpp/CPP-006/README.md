# CPP-006 · Display de sete segmentos multiplexado

Controlador de display de 4 dígitos de 7 segmentos com multiplexagem a cada
`4 ms` (`62,5 Hz` por quadro completo), apagamento anti-*ghosting*, polaridade
configurável por macro e aviso visual de `200 ms` para dígito inválido.

| Ficheiro | Perfil |
|---|---|
| [cpp-006-multiplexed-7seg.cpp](cpp-006-multiplexed-7seg.cpp) | MCU-agnostic, com HAL para GPIO e relógio |
| [cpp-006-arduino-multiplexed-7seg.cpp](cpp-006-arduino-multiplexed-7seg.cpp) | Arduino Uno, com tabelas de pinos e `millis` |

## Configuração, pinos e polaridade

| Sinal | Pinos (host / Uno) | Notas |
|---|---|---|
| Segmentos `A..G, DP` | `D2..D9` | Tabela `SEGMENT_PINS[8]` |
| Selecção de dígitos `0..3` | `D10..D13` | Tabela `DIGIT_PINS[4]` |
| LED de aviso (dígito `> 9`) | `14U` / `A0` | Pulso não bloqueante de `200 ms` |
| `DISPLAY_COMMON_ANODE` | `0` (cátodo comum) / `1` (ânodo comum) | Seleccionado em compilação |

## Cobertura léxica

Máscaras de bits e deslocamentos (`<<`, `>>`), operadores bit a bit (`&`, `|`,
`^`, `~`), constantes `constexpr`, `static_assert`, tabelas de pinos e matriz de
demonstração `DEMO_FRAMES[3][4]` (`0123`, `4567`, `89-0` a cada `1000 ms`).

## Verificação

Execute na raiz do repositório.

```sh
python3 docs/scripts/cpp/oracles/run.py
python3 docs/scripts/cpp/oracles/check_uno.py --arduino-libraries "$HOME/.arduino15/libraries"
```

A variante Arduino requer `-std=gnu++14` no Uno por causa dos separadores de
dígitos em literais binários. O [oráculo de host](../oracles/cpp-006.cc) verifica
os dez dígitos com e sem ponto decimal, apagamento entre trocas, dígito e
posição inválidos e ambos os perfis de polaridade. O
[executor Uno](../oracles/check_uno.py) confirma a ordem `D10..D13` nos dois
perfis e o pulso de aviso em `A0` aos `2000 ms` em `simavr`.

A importação para ASL no dendriForge falha no parser C++ com `ERR_TOML_SYNTAX`
na lista de inicialização de `SEGMENT_PINS`. [Resultados da importação](../resultados-4.2.md)
