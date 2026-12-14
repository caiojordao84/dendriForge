# ST-003 · Calibração analógica de transmissor e variador

O controlador implementa a calibração linear de dois pontos para um transmissor
industrial *live-zero* (`0.5..3.0 V` sobre referência `3.3 V`), com saturação
por `LIMIT`, conversão explícita entre `DINT`, `LREAL` e `REAL`, arredondamento
*half-up* portátil entre compiladores e redução do ciclo útil para razão
irredutível (`RatioNum / RatioDen`) via algoritmo de Euclides.

## Ficheiros

| Vista | Fonte editável |
|---|---|
| ST | [`VAR` e cabeçalho](st/analog-scale.decl.st.inc) · [Implementação](st/analog-scale.body.st.inc) · [Fonte composta](st/analog-scale.st) · [Sonda de dialeto](st/probe_float_dialects.st) |
| LD | [Rede Ladder](ld/analog-scale.ladder) com 4 linhas de chamada estrutural e `STRUCTURED_POU` para as funções puras |
| FBD | [PLCopen XML 2.01](fbd/analog-scale.xml) com funções ST embutidas e ligações explícitas até `RatioNum`/`RatioDen` |
| SFC | [Carta SFC](sfc/analog-scale.sfc) com etapas `Disabled`, `ActiveOk`, `UnderFault` e `OverFault` |
| CFC | [Diagrama editável em draw.io](cfc/analog-scale.drawio) com ordem de execução explícita |
| GRAFCET | [Especificação editável em draw.io](grafcet/analog-scale.drawio) com recetividades mutuamente exclusivas |

## Perfis de hardware e contrato de varrimento

| Perfil (`Profile`) | Alvo de referência | Fundo de escala ADC (`AdcMax`) | Saída máxima (`OutMax`) |
|---|---|---|---|
| `0` | Pico (16 bits) | `6.5535E4` (`65535`) | `65535` |
| `1` (ou inválido) | ESP32 (12 bits) | `4.095e3` (`4095`) | `65535` |
| `2` | Arduino Uno (10 bits → 8 bits) | `1.023e3` (`1023`) | `255` |

| Símbolo | Tipo | Contrato |
|---|---|---|
| `Enable` | `BOOL` | Ativa o escalonamento; quando `FALSE`, força `DutyOut := 0`, `VoltageMv := 0` e `RatioNum/RatioDen := 0/1` |
| `Profile` | `DINT` | Seleciona a resolução do ADC e da saída (`0`, `1`, `2`; outros assumem perfil `1`) |
| `RawAdc` | `DINT` | Contagem bruta do conversor analógico-digital |
| `OutputEnabled` | `BOOL` | Espelha `Enable` após o cálculo |
| `UnderRange`, `OverRange` | `BOOL` | Sinalizam tensão calculada `< 0.5e0 V` ou `> 3.0e0 V` |
| `VoltageMv` | `DINT` | Tensão estimada em mV, arredondada *half-up* e limitada em `[0..5000]` |
| `OutMax`, `DutyOut` | `DINT` | Fundo de escala e ciclo útil arredondado após `LIMIT` em `[0.0..1.0E+0]` |
| `RatioNum`, `RatioDen` | `DINT` | Fração irredutível `DutyOut / OutMax` (`0 / 1` quando `DutyOut = 0`) |

- **Continuidade:** reproduz os perfis, pontos *live-zero*, *clamping* fora de escala e frações irredutíveis de [CPP-003](../../cpp/CPP-003/README.md) e [MPY-003](../../micropython/MPY-003/README.md).

## Verificação

Execute na raiz do repositório. O ficheiro [trace.csv](trace.csv) contém 35
varrimentos em seis cenários (`disabled_safe_zero`, `pico_16bit_sweep`,
`esp32_12bit_sweep`, `uno_10bit_to_8bit`, `reduced_rationals_exact` e
`profile_switch_and_disable`).

```sh
python3 docs/scripts/st/oracles/run_003.py --compose
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
cargo +1.100.0 test --offline --locked -p dendri-sync --test st_bank_contracts st_003_analog_scale
python3 docs/scripts/st/oracles/run_003.py
```

### Fronteiras registadas para a 4.2/4.3

- **Literais sem zero inicial/final (`.5`, `1.`)**: isolados em
  [probe_float_dialects.st](st/probe_float_dialects.st). O lexer do DendriForge
  separa `.5` em `Dot` (`ERR_TOML_SYNTAX`) e o RuSTy 1.0.8 rejeita `1.` com
  `E007`. O núcleo usa mantissa completa (`0.5e0`, `5.0e-1`, `1.0E+0`).
- **Tipagem de literais em `LIMIT`**: `LIMIT(REAL#0.0, Norm, REAL#1.0)` falha no
  validador do DendriForge (`ERR_TYPE_MISMATCH`: `LREAL` vs `REAL`) porque o
  literal real tipado é inferido como `LREAL` nessa chamada; por isso o núcleo
  declara constantes `NormLo : REAL := 0.0` e `NormHi : REAL := 1.0E+0`.
- **Semântica de `REAL_TO_DINT`**: a `BoardVm` trunca em direção a zero
  enquanto o RuSTy arredonda *half-away-from-zero*. A função `RoundHalfUp`
  garante paridade exata bit-a-bit entre ambos os motores.
- **Palavra de paragem `OF` no frontend Ladder**: no scanner de expressões
  Ladder (`scan_expr_slice`), a palavra de paragem `OF` pode colidir com
  identificadores terminados em `of` (como `Prof`) antes de `CASE ... OF`; o
  núcleo usa `BoardKind` para portabilidade estrutural em LD.
