# ST-008 · Painel matricial de baía de carga

O controlador gera as tramas SPI `[TxAddr, TxMask]` (`16#01..16#08`) para uma
matriz LED 8×8 de baía de carga (`T#2ms` por linha, `16 ms` por quadro a
`62,5 Hz`), com *buffer* de quadro `ARRAY[0..7] OF BYTE`, atualização sem
rasgos a meio do quadro (*latching* apenas na linha `0`), empacotamento em
`WORD` (`BYTE_TO_WORD` / `WORD_TO_BYTE`), compressão de *nibbles* (`PackRow`)
e rotação circular de 8 bits (`RotLeft8` / `RotRight8` por `SHL`/`SHR`/`BIT_OR`).

## Ficheiros

| Vista | Fonte editável |
|---|---|
| ST | [`VAR` e cabeçalho](st/led-matrix.decl.st.inc) · [Implementação](st/led-matrix.body.st.inc) · [Fonte composta](st/led-matrix.st) · [Sonda ROL/ROR](st/probe_rol_ror.st) |
| LD | [Rede Ladder](ld/led-matrix.ladder) com 7 linhas de validação, emissão SPI e cursores e `STRUCTURED_POU` para as funções puras |
| FBD | [PLCopen XML 2.01](fbd/led-matrix.xml) com funções ST embutidas para glifos, empacotamento e controlo de cadência |
| SFC | [Carta SFC](sfc/led-matrix.sfc) com etapas `Idle`, `EmitEven`, `EmitOdd` e `Hold` e ações `P1:` de atualização do `FrameBuf` |
| CFC | [Diagrama editável em draw.io](cfc/led-matrix.drawio) com realimentação tracejada para `ActiveDigit`, `NextRow`, `LastRowTime` e `SpiWord` |
| GRAFCET | [Especificação editável em draw.io](grafcet/led-matrix.drawio) equivalente em etapas `Idle`, `EmitEven`, `EmitOdd` e `Hold` |

## Contrato de varrimento e protocolo SPI

| Símbolo | Tipo | Contrato |
|---|---|---|
| `Enable` | `BOOL` | Ativa o varrimento SPI; em `FALSE` limpa contadores, cursores e saída |
| `RequestedDigit` | `DINT` | Dígito pedido (`0..9`); valores fora da gama ativam `InvalidDigit` e preservam o anterior |
| `RotateMode` | `DINT` | `0` = normal, `1` = rotação à esquerda (`RotLeft8`), `2` = rotação à direita (`RotRight8`) |
| `Now` | `TIME` | Relógio virtual em microssegundos (`T#2ms` entre linhas) |
| `SpiValid` | `BOOL` | Pulso de 1 varrimento na subida de `Enable` ou a cada `>= T#2ms` |
| `ActiveDigit`, `RowIndex`, `FrameCount` | `DINT` | Dígito ativo no quadro corrente, linha (`0..7`) e quadros completos |
| `TxAddr`, `TxMask` | `BYTE` | Endereço MAX7219 (`16#01..16#08`) e máscara da linha extraídos de `SpiWord` |
| `SpiWord` | `WORD` | Palavra de 16 bits `(TxAddr << 8) \| TxMask` construída com `BYTE_TO_WORD` e `SHL` |
| `InvalidDigit` | `BOOL` | `TRUE` quando `RequestedDigit < 0` ou `RequestedDigit > 9` |

- **Continuidade:** preserva os glifos 8×8 de [CPP-008](../../cpp/CPP-008/README.md) e [MPY-008](../../micropython/MPY-008/README.md) (`9` linha `0` = `16#3C`), o envio sequencial de linhas e a rejeição de dígitos inválidos.

## Verificação

Execute na raiz do repositório. O ficheiro [trace.csv](trace.csv) contém 51
varrimentos em seis cenários (`disabled_idle`, `frame_digit_9_cadence`,
`no_midframe_tearing`, `all_digits_row_samples`, `rotate_left_and_right` e
`invalid_digit_rejected`).

```sh
python3 docs/scripts/st/oracles/run_008.py --compose
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
cargo +1.100.0 test --offline --locked -p dendri-sync --test st_bank_contracts st_008_led_matrix
python3 docs/scripts/st/oracles/run_008.py
```

### Fronteiras registadas para a 4.2/4.3

- **Rotação `ROL` e `ROR`**: isoladas em [probe_rol_ror.st](st/probe_rol_ror.st).
  O RuSTy 1.0.8 aceita `ROL`/`ROR` via `bit_shift_functions.st`, mas o
  validador do DendriForge devolve `ERR_UNRESOLVED_FUNCTION`. O núcleo usa
  `RotLeft8` e `RotRight8` compostos por `SHL`, `SHR`, `BIT_AND` e `BIT_OR`.
- **Operadores bit-a-bit no RuSTy e `LD -> ST`**: tal como no `ST-006`,
  `run_008.py` fornece `BIT_AND`/`BIT_OR` para `plc` na vista ST; `LD -> ST`
  é validado por `dendri roundtrip` e pela `BoardVm`.
