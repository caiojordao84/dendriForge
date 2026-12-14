# ST-009 · Terminal de operador e impressora de etiquetas

O núcleo `label-printer` formata uma linha de 16 bytes e emite um pacote para o terminal do operador (`Dest = 0`) ou para a impressora (`Dest = 1`). O `board_id` é `label_printer`. O prefixo do texto é `CH` + canal com largura mínima 2 + `:`. O pacote é `O:` ou `P:`, seguido do texto ajustado, seguido de CR/LF (`$R$N`, bytes `0D 0A`). `Send = FALSE` limpa todas as saídas. Valores de destino diferentes de 1 selecionam o terminal; valores de alinhamento diferentes de 1 e 2 selecionam a esquerda.

| Alinhamento | Regra |
|---|---|
| `0` esquerda | Sem espaços antes do texto |
| `1` centro | `floor((16 - bytes_do_texto) / 2)` espaços antes |
| `2` direita | `16 - bytes_do_texto` espaços antes |

A truncagem percorre caracteres Unicode inteiros e só acrescenta um carácter quando o seu UTF-8 cabe nos 16 bytes. `STR_LEN` e `STR_CHAR_AT` da VM percorrem caracteres Unicode; `STR_ORD` devolve o ponto de código. `Utf8Bytes` converte cada ponto de código em 1–4 bytes. O cabeçalho e o CR/LF contam em `ByteLen`. `FirstByte` é `4F`/`50` e `LastByte` é `0A` quando há envio; o `payload_hex` do traço verifica todos os bytes, incluindo `0D`.

## I/O lógico

| Entrada em `VAR_GLOBAL` | Tipo | Saída em `VAR_GLOBAL` | Tipo |
|---|---|---|---|
| `Send` | `BOOL` | `Sent` | `BOOL` |
| `Dest` | `DINT` | `OutDest` | `DINT` |
| `Align` | `DINT` | `Truncated` | `BOOL` |
| `LabelText` | `STRING[32]` | `Payload` | `STRING[32]` |
| `ChannelVal` | `DINT` | `ByteLen` | `DINT` |
| | | `FirstByte` | `BYTE` |
| | | `LastByte` | `BYTE` |

`trace.csv` contém 36 varrimentos, em seis cenários: inatividade, destinos, três alinhamentos, formatação do canal, fronteira de 16 bytes e UTF-8 multibyte. Cada cenário reinicia o estado. As colunas são `scenario,scan,send,dest,align,label_text,channel_val,sent,out_dest,truncated,payload_hex,byte_len,first_byte,last_byte`.

## Vistas e verificação

| Vista | Artefacto | Verificação |
|---|---|---|
| ST | [label-printer.st](st/label-printer.st), [declarações](st/label-printer.decl.st.inc), [corpo](st/label-printer.body.st.inc) | Roundtrip, validação ASL, `BoardVm` e compilação RuSTy com auxiliares de string |
| LD | [label-printer.ladder](ld/label-printer.ladder) | Redes nativas, roundtrip e `BoardVm` |
| FBD | [label-printer.xml](fbd/label-printer.xml) | PLCopen TC6, portas e execução do modelo |
| SFC | [label-printer.sfc](sfc/label-printer.sfc) | Carta nativa, roundtrip e `BoardVm` |
| CFC | [label-printer.drawio](cfc/label-printer.drawio) | Topologia editável, ordem e modelo |
| GRAFCET | [label-printer.drawio](grafcet/label-printer.drawio) | Situação estável e ação por varrimento |

A [sonda WSTRING](st/probe_wstring.st) regista uma fronteira de parser: o tipo continua rejeitado com `ERR_UNKNOWN_TYPE`; o núcleo UTF-8 em `STRING` permanece executável. O oráculo usa definições ST compatíveis com RuSTy para as cinco funções `std.iec.string`; o auxiliar nativo de `STR_ORD` descodifica o ponto de código completo, incluindo caracteres de quatro bytes. O `USING std.iec.string;` só é removido da cópia temporária compilada por RuSTy.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_009.py --compose
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_009.py --tc6-schema /tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd
```

A comparação anterior é de formatação e truncagem, agora com destino de impressão simulado em vez do barramento físico. [CPP-009](../../cpp/CPP-009/README.md) · [MPY-009](../../micropython/MPY-009/README.md).
