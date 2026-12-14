# ST-010 · Gestor de receitas em memória paginada

O `board_id` é `recipe_pages`. A memória lógica tem duas páginas de quatro bytes (`Store : ARRAY[0..7] OF BYTE`). `PageIndex` escolhe 0 ou 1 e `ByteIndex` escolhe 0–3. Um índice inválido não altera a memória. Cada escrita marca a página como suja. `FlushBtn` emite uma página suja por varrimento, por ordem ascendente quando não há repetição pendente. Uma página em repetição tem prioridade sobre novas escritas. Se `WriteFail` estiver ativo, o comando devolve erro e mantém a página suja; no varrimento seguinte a mesma página é repetida automaticamente, mesmo com `FlushBtn = FALSE`. `ClearBtn` tem prioridade sobre o flush, zera a página selecionada e emite o comando de limpeza.

| Comando `CmdIssued` | Significado | Dados |
|---|---|---|
| `0` | NOP | `Tx0..Tx3 = 0` |
| `1` | WRITE_PAGE | Quatro bytes da página escolhida |
| `2` | RECOVER_RETRY | Mesma página e bytes após falha |
| `3` | CLEAR_PAGE | Página zerada; `Tx0..Tx3 = 0` |

O tipo `PageHeader : STRUCT` conserva `ActivePage`, `PendingDirty` e `LastVal`. O `FUNCTION_BLOCK PageManager` declara entradas, saídas e `VAR_TEMP`; a chamada ST de `OB_MAIN` usa as ligações `CmdOut => CmdIssued`, `PageOut => FlushedPage`, `Byte0..Byte3 => Tx0..Tx3`, `Busy => FlushBusy`, `WriteErr => FlushErr` e `MaskOut => DirtyMask`. A VM atual apenas amostra as entradas de um FB de utilizador, sem executar o corpo. Por isso, `AdvanceRecipe` executa a atualização nas variáveis globais depois da chamada; `Processed` evita a segunda atualização em RuSTy, que executa o FB. Este limite foi confirmado por validação e 41 varrimentos em `BoardVm` e RuSTy. O estado persistente reside em `VAR_GLOBAL`.

## I/O lógico

| Entrada em `VAR_GLOBAL` | Tipo | Saída em `VAR_GLOBAL` | Tipo |
|---|---|---|---|
| `WriteBtn` | `BOOL` | `CmdIssued` | `DINT` |
| `PageIndex` | `DINT` | `FlushedPage` | `DINT` |
| `ByteIndex` | `DINT` | `Tx0` | `BYTE` |
| `WriteValue` | `BYTE` | `Tx1` | `BYTE` |
| `FlushBtn` | `BOOL` | `Tx2` | `BYTE` |
| `WriteFail` | `BOOL` | `Tx3` | `BYTE` |
| `ClearBtn` | `BOOL` | `FlushBusy` | `BOOL` |
| | | `FlushErr` | `BOOL` |
| | | `DirtyMask` | `BYTE` |

O `DirtyMask` usa bit 0 para a página 0 e bit 1 para a página 1. O traço de 41 varrimentos cobre inatividade, escrita e flush simples, ordem das páginas, falha e repetição, sobrescrita e limpeza/índices inválidos. As colunas são `scenario,scan,write_btn,page_index,byte_index,write_value,flush_btn,write_fail,clear_btn,cmd_issued,flushed_page,tx0,tx1,tx2,tx3,flush_busy,flush_err,dirty_mask,store_hex,header_active,header_last,header_pending`.

## Vistas e verificação

| Vista | Artefacto | Verificação |
|---|---|---|
| ST | [recipe-pages.st](st/recipe-pages.st), [declarações](st/recipe-pages.decl.st.inc), [corpo](st/recipe-pages.body.st.inc) | Roundtrip, validação ASL, `BoardVm` e RuSTy |
| LD | [recipe-pages.ladder](ld/recipe-pages.ladder) | Redes nativas com caixa FB (`EN`/`ENO`) e chamada de função, roundtrip e `BoardVm` |
| FBD | [recipe-pages.xml](fbd/recipe-pages.xml) | PLCopen TC6, portas da instância e modelo |
| SFC | [recipe-pages.sfc](sfc/recipe-pages.sfc) | Carta nativa, roundtrip e `BoardVm` |
| CFC | [recipe-pages.drawio](cfc/recipe-pages.drawio) | Instância editável, ordem e modelo |
| GRAFCET | [recipe-pages.drawio](grafcet/recipe-pages.drawio) | Situação estável e ação por varrimento |

O parser SFC aceita a invocação do FB e leitura de campos, mas rejeita `=>` dentro da ação `N:`. A [sonda isolada](st/probe_sfc_output_binding.txt) guarda esse texto e o oráculo verifica o erro num ficheiro temporário `.sfc`. A vista SFC usa a mesma `AdvanceRecipe` sem um `IF` direto na ação. A vista LD usa `NETWORK OB_MAIN` com caixa `FB PageManager` (portas `EN`/`ENO` para a projeção `LD → ST`) e `CALL AdvanceRecipe (...) => CmdIssued`; o núcleo ST conserva as ligações `=>` na invocação do FB para a sondagem lexical e a compilação RuSTy.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_010.py --compose
PYTHONDONTWRITEBYTECODE=1 python3 docs/scripts/st/oracles/run_010.py --tc6-schema /tmp/dendri-st-001-beremiz/plcopen/tc6_xml_v201.xsd
```

A interface de armazenamento é simulada; a comparação com [CPP-010](../../cpp/CPP-010/README.md) e [MPY-010](../../micropython/MPY-010/README.md) conserva comandos, ordem e bytes escritos.
