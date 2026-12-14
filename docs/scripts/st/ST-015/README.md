# ST-015 · Estação pneumática multissequência

Dois cilindros pneumáticos de duplo efeito (Cilindro A e Cilindro B) acionados
por eletroválvulas 5/2 biestáveis executam quatro receitas selecionáveis em
repouso com intertravamento de bobinas por cilindro, temporização de fim de
curso, retenção de estado em `VAR_GLOBAL RETAIN`, tratamento de emergência e
conflito de sensores, e evolução paralela (`AND`) na variante simultânea.

## Ficheiros

| Vista | Fonte editável |
|---|---|
| ST | [Descodificação de receita](st/decode-recipe.decl.st.inc) · [Alvos por passo](st/step-targets-met.decl.st.inc) · [Último passo](st/is-last-step.decl.st.inc) · [Ordem de bobinas](st/coil-demand.decl.st.inc) · [`OB_MAIN`](st/pneumatic.decl.st.inc) · [Fonte composta](st/pneumatic.st) |
| LD | [Rede Ladder](ld/pneumatic.ladder) com 32 linhas, `VAR_GLOBAL RETAIN`, funções `STRUCTURED_POU` e bobinas intertravadas `ValveAExt`/`ValveARet` e `ValveBExt`/`ValveBRet` |
| FBD | [PLCopen XML 2.01](fbd/pneumatic.xml) com blocos interligados, portas de intertravamento e 12 funções `FUNCTION` embutidas |
| SFC | [Carta SFC](sfc/pneumatic.sfc) com 18 etapas, divergência `AND` `FROM Idle TO (DualAExt, DualBExt)` e convergência `FROM (DualAExt, DualBExt) TO DualARet` |
| CFC | [Diagrama editável em draw.io](cfc/pneumatic.drawio) com realimentação tracejada das variáveis de estado e portas explícitas de intertravamento |
| GRAFCET | [Especificação editável em draw.io](grafcet/pneumatic.drawio) com divergência/convergência `AND` declarativa e evolução até à situação estável |
| Sonda | [Sonda isolada `TYPE` + `CASE`](st/probe_enum.st) para enumerações tipadas em `dendri-validate` e `dendri-vm` |

## Receitas nomeadas e correspondência com CPP-015 e MPY-015

O seletor é memorizado no arranque em `ActiveRecipe` (`VAR_GLOBAL RETAIN`) e
mantém-se até ao fim do ciclo. Porque os índices diferem entre os bancos de
origem, a correspondência faz-se pelo nome da receita e pela ordem das bobinas:

| Código | Receita ST | Ordem de movimentos | Correspondência nos bancos anteriores |
|---|---|---|---|
| `0` | `RECIPE_CROSS` | `A+ -> B+ -> A- -> B-` | [CPP-015](../../cpp/CPP-015/README.md) modo `0` · [MPY-015](../../micropython/MPY-015/README.md) `CROSS` (`0`) |
| `1` | `RECIPE_SEQUENTIAL` | `A+ -> A- -> B+ -> B-` | [CPP-015](../../cpp/CPP-015/README.md) modo `3` |
| `2` | `RECIPE_DUAL_CLAMP` | `(A+ B+) -> A- -> B-` | [CPP-015](../../cpp/CPP-015/README.md) modo `1` · [MPY-015](../../micropython/MPY-015/README.md) `DUAL_CLAMP` (`2`) |
| `3` | `RECIPE_CLAMP_PRESS` | `A+ -> B+ -> B- -> A-` | [MPY-015](../../micropython/MPY-015/README.md) `CLAMP_PRESS` (`1`) |

## Contrato de varrimento

| Símbolo | Tipo / Classe | Contrato |
|---|---|---|
| `SensorA0`, `SensorA1`, `SensorB0`, `SensorB1` | `BOOL` | Fins de curso de recuo/avanço de A e B (`Home`: `A0=B0=TRUE`, `A1=B1=FALSE`) |
| `StartPb`, `ResetPb` | `BOOL` | Botoneiras NA (atuam por flanco ascendente) |
| `StopPb`, `EmergencyOk` | `BOOL` | Contactos NF (`TRUE` em operação normal) |
| `RecipeSelect` | `DINT` | Receita pedida (`0..3`; fora da gama gera falha `4` ao arrancar em `Home`) |
| `Now`, `MoveTimeout` | `TIME` | Relógio monotónico e limite por passo (`T#3000ms` por defeito) |
| `ActiveRecipe`, `RetainedCycles`, `LastFault` | `DINT` (`VAR_GLOBAL RETAIN`) | Receita ativa, contador de ciclos completos e última falha registada |
| `Phase`, `Fault` | `DINT` | Fase (`0=Idle`, `1..4=Passos`, `5=Falha`) e falha ativa (`1=Emergência`, `2=Conflito`, `3=Timeout`, `4=Receita`) |
| `ValveAExt`, `ValveARet`, `ValveBExt`, `ValveBRet` | `BOOL` | Bobinas com exclusão mútua garantida (`AND NOT oposta`) em todos os varrimentos |
| `RunLight`, `FaultLight`, `TimeoutLight` | `BOOL` | Sinalização de ciclo ativo, falha retida e falha por *timeout* |

- **Arranque e paragem:** `StartPb` só inicia ciclo em repouso (`Home`), com `StopPb = TRUE` e `EmergencyOk = TRUE`. Manter `StartPb = TRUE` após concluir ou regressar a `Home` não dispara novo ciclo. `StopPb = FALSE` durante o ciclo regressa a `Idle` sem falha e desliga as bobinas.
- **Temporização por passo:** confirmação aos `3000 ms` ainda é aceite (`<= MoveTimeout`); ultrapassar `MoveTimeout`, ou atingir `MoveTimeout` sem alvos confirmados, entra em falha `3` (`TimeoutLight = TRUE`).
- **Prioridade de falhas:** `NOT EmergencyOk` (`1`) prevalece sobre conflito de fins de curso (`2`, ex. `SensorA0 AND SensorA1`), e ambos prevalecem sobre `ResetPb` e paragem normal. Em falha, `LastFault` conserva o código após `ResetPb` limpar `Fault` para `0`.
- **Evolução paralela `AND` (`RECIPE_DUAL_CLAMP`):** em SFC e GRAFCET, `StartDual` ativa em simultâneo `DualAExt` e `DualBExt`. Se A atingir `A1` antes de B atingir `B1`, ambas as etapas permanecem ativas com `ValveAExt = TRUE` e `ValveBExt = TRUE` até a convergência `JoinDual` confirmar os dois cilindros.

## Verificação

Execute na raiz do repositório. O ficheiro [trace.csv](trace.csv) tem 42 varrimentos
em sete cenários cobrindo as quatro receitas, barreira paralela `AND`, ignorar seletor
a meio do ciclo, `Stop`, *timeout* limite aos `3000 ms` vs. `3001 ms`, prioridade de
emergência sobre conflito de sensores, receita inválida e recuperação com `ResetPb`.

```sh
python3 docs/scripts/st/oracles/run_015.py --compose
cargo +1.100.0 build --offline --locked -p dendri-cli --bin dendri
cargo +1.100.0 test --offline --locked -p dendri-sync --test st_bank_contracts st_015_pneumatic
python3 docs/scripts/st/oracles/run_015.py
```

O teste Rust valida `ST`, `LD`, `LD -> ST` e `SFC` (incluindo `StorageScope::Retain`
nos três campos retentivos e execução `AND` na `BoardVm`) após reabertura em ASL TOML
0.0.1. O [oráculo Python](../oracles/run_015.py) verifica invariantes de intertravamento,
`roundtrip` e RuSTy na sonda [probe_enum.st](st/probe_enum.st), compilação nativa RuSTy
do núcleo e execução direta de FBD, CFC e GRAFCET contra os 42 varrimentos.

### Fronteiras registadas para a 4.2/4.3

- **Variantes `TYPE ... (ENUM)` na validação e VM:** os frontends `ST`, `Ladder` e
  `SFC` aceitam declarações `TypeDecl::Enum` (`roundtrip OK`, `foreign=0`), e o RuSTy
  1.0.8 aceita `CASE` sobre variantes tipadas, mas `dendri-validate` ainda devolve
  `ERR_UNDECLARED_SYMBOL` para variantes de enumeração e a `dendri-vm` não tem tabela
  de símbolos para variantes. Por isso, o núcleo executável usa `DINT` + `VAR CONSTANT`
  com `CASE`, enquanto [probe_enum.st](st/probe_enum.st) e o teste ignorado
  `st_015_pneumatic_enum_probe_validates_on_asl` fixam a lacuna para a Fase 4.3.
- **Sintaxe de enumeração tipada entre frontends:** `ST` aceita `Nome : DINT (...)`,
  `Ladder` exige `TYPE ENUM Nome : DINT (... = ...) END_ENUM END_TYPE` e `SFC` exige o
  sufixo `Nome : (...) : DINT;` após `) `.
