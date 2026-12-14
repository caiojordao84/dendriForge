# ST-006 · Marcador Andon de sete segmentos

O controlador gere um mostrador multiplexado de quatro dígitos de sete segmentos
(`0..9999`), com cadência de varrimento não bloqueante (`T#4ms`), piscar do
ponto decimal de *heartbeat* (`T#500ms`), inversão configurável para cátodo
ou ânodo comum e garantia estrita *anti-ghosting* (*one-hot* em `DigitSelectMask`).

## Ficheiros

| Vista | Fonte editável |
|---|---|
| ST | [`VAR` e cabeçalho](st/seven-seg.decl.st.inc) · [Implementação](st/seven-seg.body.st.inc) · [Fonte composta](st/seven-seg.st) · [Sonda de arrays](st/probe_array_bounds_init.st) |
| LD | [Rede Ladder](ld/seven-seg.ladder) com 4 linhas de temporização, seleção de dígito e máscaras e `STRUCTURED_POU` para as funções puras |
| FBD | [PLCopen XML 2.01](fbd/seven-seg.xml) com funções ST embutidas para máscaras bit-a-bit, extração de dígitos e temporização |
| SFC | [Carta SFC](sfc/seven-seg.sfc) com etapas `Blank` e `Digit0..Digit3`, ação `P1:` de entrada e transição a cada `T#4ms` |
| CFC | [Diagrama editável em draw.io](cfc/seven-seg.drawio) com realimentação explícita para `ActiveDigit`, `LastScan`, `HeartbeatOn` e `LastHeartbeat` |
| GRAFCET | [Especificação editável em draw.io](grafcet/seven-seg.drawio) equivalente em etapas `Blank` e `Digit0..Digit3` |

## Contrato de varrimento e invariantes

| Símbolo | Tipo | Contrato |
|---|---|---|
| `DisplayEnable` | `BOOL` | Ativa a multiplexagem; quando `FALSE`, apaga `DigitSelectMask` (`16#00`) e põe `SegmentMask` em estado seguro |
| `CommonAnode` | `BOOL` | `FALSE` = cátodo comum (ativo a `1`); `TRUE` = ânodo comum (inverte os 8 bits com `BIT_NOT`/`BIT_AND`) |
| `DisplayValue` | `DINT` | Valor numérico inteiro; saturado em `[0..9999]` para exibição |
| `DpDigit` | `DINT` | Índice do dígito com ponto decimal fixo (`0..3`, ou `-1` para desligado) |
| `Now` | `TIME` | Relógio virtual do controlador |
| `ActiveDigit`, `CurrentGlyph` | `DINT` | Dígito atualmente selecionado (`0..3`) e respetivo algarismo (`0..9`) |
| `SegmentMask`, `DigitSelectMask` | `BYTE` | Máscara `dp g f e d c b a` e seletor *one-hot* `16#01`, `16#02`, `16#04`, `16#08` (nunca dois dígitos ativos em simultâneo) |
| `HeartbeatOn`, `OutOfRange` | `BOOL` | Estado do *heartbeat* de `500 ms` (aplicado ao dígito `3` por `BIT_XOR`) e sinalização de `DisplayValue` fora de `[0..9999]` |

- **Continuidade:** espelha as máscaras `0..9`, polaridade cátodo/ânodo comum, *clamping* e proteção *anti-ghosting* de [CPP-006](../../cpp/CPP-006/README.md) e [MPY-006](../../micropython/MPY-006/README.md).

## Verificação

Execute na raiz do repositório. O ficheiro [trace.csv](trace.csv) contém 41
varrimentos em seis cenários que cobrem os dez algarismos (`0..9`), ambos os
perfis de polaridade, *heartbeat* de `500 ms` e saturação fora de escala.

```sh
python3 docs/scripts/st/oracles/run_006.py --compose
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
cargo +1.100.0 test --offline --locked -p dendri-sync --test st_bank_contracts st_006_seven_seg
python3 docs/scripts/st/oracles/run_006.py
```

### Fronteiras registadas para a 4.2/4.3

- **Limites não-zero e inicialização literal de `ARRAY`**: isolados em
  [probe_array_bounds_init.st](st/probe_array_bounds_init.st). O RuSTy 1.0.8
  aceita `ARRAY[1..10] OF BYTE := [...]`, mas o DendriForge exige limites com
  base zero (`ERR_ARRAY_BOUNDS_CONST`) e rejeita `:= [...]` (`ERR_TOML_SYNTAX`).
  Por isso, o núcleo usa `ARRAY[0..9] OF BYTE` e `ARRAY[0..3] OF DINT`
  preenchidos no arranque via `TableInit`.
- **Operadores bit-a-bit no RuSTy**: o DendriForge usa funções `BIT_AND`,
  `BIT_OR`, `BIT_XOR` e `BIT_NOT` na sintaxe ST (e infixas em LD/SFC), pelo que
  `run_006.py` liga as respetivas definições IEC `AND`/`OR`/`XOR`/`NOT` na
  compilação nativa com `plc`. Na emissão `LD -> ST`, o emissor gera forma
  infixa (`BIT_OR`, `BIT_XOR`, `BIT_AND`, `BIT_NOT`, `SHL`), aceite pelo
  frontend e pela `BoardVm` do DendriForge, mas rejeitada pelo parser do
  RuSTy.
